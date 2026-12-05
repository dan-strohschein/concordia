//! The whole document: assets, materials, prefabs and scenes in turn, then the report and
//! provenance files.

use concordia_core::id::{PrefabId, SceneId};
use concordia_scene::{FORMAT_VERSION, PrefabDoc, SceneDoc, write_prefab, write_scene};

use super::anim::lower_anim;
use super::assets::Assets;
use super::ctx::{Ctx, entry, source};
use super::entity::{Refs, Target, entities, entity_id};
use super::flatten::Flattener;
use super::hoist::hoist_bodies;
use super::input::input_map;
use super::instances;
use super::material::lower_materials;
use super::names::unique_slugs;
use super::terrain::{expand, materials as terrain_materials};
use super::ui::{report_ui_scaling, ui_root};
use super::world::{audio, data, post, ui};
use super::{CoverageOutcome, ImportPlan, LowerOptions, PlanSummary, PlannedContent, PlannedFile};
use crate::error::IxError;
use crate::model::{IxDocument, IxSource};
use crate::provenance::ImportProvenance;
use crate::report::{ReportCategory, Severity};
use crate::version::CURRENT_VERSION;

/// Lowers a normalized document.
pub(crate) fn lower_document(
    mut doc: IxDocument,
    opts: &LowerOptions,
) -> Result<ImportPlan, IxError> {
    let mut ctx = Ctx::new(opts);
    for e in &doc.report.entries {
        ctx.report(e.clone());
    }
    let source = doc.clone();
    let mut assets = Assets::new(&source, &mut ctx);
    let terrains = expand(&mut doc, &mut assets, &mut ctx);
    instances::expand(&mut doc, &mut ctx);
    let doc = &doc;
    let mut materials = lower_materials(doc, &mut assets, &mut ctx);
    let terrain_files =
        terrain_materials(&terrains.pending, &mut assets, &mut materials.ids, &mut ctx);
    let (theme_files, themes) = ui::themes(doc, &mut ctx);
    let refs = Refs {
        ui_root: doc
            .ui
            .as_ref()
            .and_then(|s| ui_root(s).ok())
            .unwrap_or_default(),
        assets: &assets,
        materials: &materials.ids,
        physics_materials: doc
            .physics
            .materials
            .iter()
            .map(|m| (m.id.as_str(), m))
            .collect(),
        themes: &themes,
        autoloads: super::script::bound_autoloads(&doc.scripts, &ctx),
    };
    let flattener = Flattener::new(&doc.prefabs);
    let mut summary = PlanSummary::default();
    let mut files = materials.files;
    files.extend(terrain_files);
    summary.materials = files.len() as u32;
    files.extend(terrains.files);
    files.extend(prefabs(doc, &flattener, &refs, &mut ctx, &mut summary)?);
    files.extend(scenes(doc, &flattener, &refs, &mut ctx, &mut summary)?);
    files.extend(lower_anim(doc, &assets, &mut ctx));
    files.extend(theme_files);
    files.extend(audio::buses(&doc.audio_buses, &mut ctx));
    files.extend(data::data_docs(&doc.data, &mut ctx));
    files.append(&mut ctx.generated);
    let copies = assets.files(&ctx);
    summary.assets = copies.len() as u32;
    files.extend(copies);
    files.extend(input_map(doc, &mut ctx)?);
    report_ui_scaling(doc, &mut ctx);
    unlowered(doc, &mut ctx);
    finish(doc, ctx, files, summary)
}

fn prefabs(
    doc: &IxDocument,
    flattener: &Flattener<'_>,
    refs: &Refs<'_, '_>,
    ctx: &mut Ctx<'_>,
    summary: &mut PlanSummary,
) -> Result<Vec<PlannedFile>, IxError> {
    let names = unique_slugs(doc.prefabs.iter().map(|p| p.name.as_str()));
    let mut out = Vec::new();
    for (p, name) in doc.prefabs.iter().zip(names) {
        let path = format!("{}/prefabs/{name}.prefab.ron", ctx.opts.dest);
        let mut nodes = flattener.prefab(p.id.as_str(), ctx);
        hoist_bodies(p.id.as_str(), &mut nodes, ctx);
        let target = Target {
            container: p.id.as_str(),
            output: &path,
            id_kind: "entity",
            autoloads: false,
        };
        let root = nodes
            .iter()
            .find(|n| n.parent.is_none())
            .and_then(|n| entity_id(&target, &n.id, ctx));
        let (Some(root), Ok(id)) = (root, ctx.id::<PrefabId>("prefab", p.id.as_str())) else {
            ctx.report(entry(
                Severity::Dropped,
                ReportCategory::Prefab,
                source(p.id.as_str(), "", ""),
                "empty",
                "the prefab has no root node; no prefab file is written",
            ));
            continue;
        };
        let entities = entities(&nodes, &target, refs, ctx);
        summary.prefabs += 1;
        summary.entities += entities.len() as u32;
        let text = write_prefab(&PrefabDoc {
            format: FORMAT_VERSION,
            id,
            name: p.name.clone(),
            root,
            entities,
        })
        .map_err(|e| IxError::Write(format!("{path}: {e}")))?;
        out.push(text_file(path, text));
    }
    Ok(out)
}

fn scenes(
    doc: &IxDocument,
    flattener: &Flattener<'_>,
    refs: &Refs<'_, '_>,
    ctx: &mut Ctx<'_>,
    summary: &mut PlanSummary,
) -> Result<Vec<PlannedFile>, IxError> {
    let names = unique_slugs(doc.scenes.iter().map(|s| s.name.as_str()));
    let mut out = Vec::new();
    for (s, name) in doc.scenes.iter().zip(names) {
        let path = format!("{}/scenes/{name}.scene.ron", ctx.opts.dest);
        let Ok(id) = ctx.id::<SceneId>("scene", s.id.as_str()) else {
            continue;
        };
        let mut nodes = flattener.scene(s.id.as_str(), &s.nodes, ctx);
        hoist_bodies(s.id.as_str(), &mut nodes, ctx);
        post::scene_post(s.id.as_str(), &mut nodes, ctx);
        let target = Target {
            container: s.id.as_str(),
            output: &path,
            id_kind: "entity",
            autoloads: true,
        };
        let entities = entities(&nodes, &target, refs, ctx);
        summary.scenes += 1;
        summary.entities += entities.len() as u32;
        let text = write_scene(&SceneDoc {
            format: FORMAT_VERSION,
            id,
            name: s.name.clone(),
            entities,
        })
        .map_err(|e| IxError::Write(format!("{path}: {e}")))?;
        out.push(text_file(path, text));
    }
    Ok(out)
}

/// Document parts interchange v1 carries but does not lower yet: each is reported.
fn unlowered(doc: &IxDocument, ctx: &mut Ctx<'_>) {
    // A unit bound to a registered component is attached where it is used (`lower::script`).
    let bound: std::collections::BTreeSet<String> = ctx
        .opts
        .scripts
        .iter()
        .filter(|(_, a)| a.builder.is_some())
        .map(|(unit, _)| unit.clone())
        .collect();
    let mut later = |category, object: &str, feature: &str, step: &str| {
        let at = source("", object, "");
        ctx.report(entry(
            Severity::NeedsAgent,
            category,
            at.clone(),
            feature,
            format!("{feature} {object} is carried by the interchange but lowered by {step}"),
        ));
        ctx.cover(at, CoverageOutcome::Reported);
    };
    for s in &doc.skeletons {
        later(
            ReportCategory::Animation,
            s.id.as_str(),
            "skeleton",
            "the playable sample (M5 5.8)",
        );
    }
    for c in &doc.anim_controllers {
        later(
            ReportCategory::Animation,
            c.id.as_str(),
            "anim_controller",
            "Unity import (M17); graphs travel as anim_graphs",
        );
    }
    for s in doc
        .scripts
        .iter()
        .filter(|s| !bound.contains(s.unit_id.as_str()))
    {
        later(
            ReportCategory::Script,
            &s.unit_id,
            "script",
            "translate (M5 5.7)",
        );
    }
    for t in &doc.traces {
        later(
            ReportCategory::Trace,
            t.id.as_str(),
            "trace",
            "translate (M5 5.7)",
        );
    }
    physics_settings(doc, ctx);
}

fn physics_settings(doc: &IxDocument, ctx: &mut Ctx<'_>) {
    let p = &doc.physics;
    let set = [
        ("gravity", p.gravity.is_some()),
        ("layer_names", !p.layer_names.is_empty()),
        ("layer_pairs", !p.layer_pairs.is_empty()),
        ("fixed_timestep", p.fixed_timestep.is_some()),
    ];
    for (field, present) in set {
        if present {
            let message = match field {
                "layer_pairs" => format!(
                    "Godot's collision masks become engine layer pairs; set `[physics] layer_pairs = {}` in concordia.toml",
                    pairs_toml(&p.layer_pairs)
                ),
                _ => format!(
                    "project physics setting {field} is not written by interchange v1; set it in the project"
                ),
            };
            ctx.report(entry(
                Severity::NeedsAgent,
                ReportCategory::Physics,
                source("", "physics", field),
                field,
                message,
            ));
        }
    }
}

/// Layer pairs as a TOML array (`[[0, 1], [1, 3]]`).
fn pairs_toml(pairs: &[[u32; 2]]) -> String {
    let inner: Vec<String> = pairs.iter().map(|[a, b]| format!("[{a}, {b}]")).collect();
    format!("[{}]", inner.join(", "))
}

fn text_file(path: String, text: String) -> PlannedFile {
    PlannedFile {
        path,
        content: PlannedContent::Text(text),
        asset: None,
    }
}

/// A short description of the source, for the report and provenance.
pub(crate) fn source_label(source: &IxSource) -> String {
    match source {
        IxSource::Godot { engine_version } => format!("Godot {engine_version}"),
        IxSource::Unreal { engine_version } => format!("Unreal {engine_version}"),
        IxSource::Unity {
            editor_version,
            pipeline,
        } => format!("Unity {editor_version} ({pipeline})"),
        IxSource::Other { name } => name.clone(),
    }
}

/// Adds the report and provenance files and sorts everything.
fn finish(
    doc: &IxDocument,
    ctx: Ctx<'_>,
    mut files: Vec<PlannedFile>,
    mut summary: PlanSummary,
) -> Result<ImportPlan, IxError> {
    let dest = ctx.opts.dest.clone();
    let label = source_label(&doc.source);
    let mut report = ctx.report;
    report.schema_version = CURRENT_VERSION.to_owned();
    report.importer = ctx.opts.importer.clone();
    report.source = label.clone();
    report.finish();
    let mut records = ctx.records;
    records.sort_by(|a, b| (&a.output, &a.source).cmp(&(&b.output, &b.source)));
    let provenance = ImportProvenance {
        schema_version: CURRENT_VERSION.to_owned(),
        source: label,
        records,
    };
    files.push(text_file(
        format!("{dest}/import-report.ron"),
        report.to_ron()?,
    ));
    files.push(text_file(
        format!("{dest}/import-provenance.ron"),
        provenance.to_ron()?,
    ));
    files.sort_by(|a, b| a.path.cmp(&b.path));
    summary.files = files.len() as u32;
    let mut coverage = ctx.coverage;
    coverage.sort();
    let mut inventory = doc.inventory.clone();
    inventory.sort();
    Ok(ImportPlan {
        dest,
        files,
        report,
        provenance,
        coverage,
        summary,
        inventory,
    })
}
