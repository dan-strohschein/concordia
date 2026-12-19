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
use super::material::lower_materials;
use super::meshes;
use super::names::unique_slugs;
use super::terrain::{expand, materials as terrain_materials};
use super::ui::{report_ui_scaling, ui_root};
use super::world::{audio, data, post, ui};
use super::{
    CoverageOutcome, EntityCounts, ImportPlan, LowerOptions, PlanSummary, PlannedContent,
    PlannedFile,
};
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
    meshes::expand(&mut doc, &mut assets, &mut ctx);
    let doc = &doc;
    let mut materials = lower_materials(doc, &mut assets, &mut ctx);
    let terrain_files =
        terrain_materials(&terrains.pending, &mut assets, &mut materials.ids, &mut ctx);
    let (theme_files, themes) = ui::themes(doc, &assets, &mut ctx);
    let (anim_files, anim) = lower_anim(doc, &assets, &mut ctx);
    let refs = Refs {
        anim: &anim,
        ui_root: doc
            .ui
            .as_ref()
            .and_then(|s| ui_root(s).ok())
            .unwrap_or_default(),
        assets: &assets,
        materials: &materials.ids,
        material_params: &materials.declared,
        physics_materials: doc
            .physics
            .materials
            .iter()
            .map(|m| (m.id.as_str(), m))
            .collect(),
        source_materials: doc.materials.iter().map(|m| (m.id.as_str(), m)).collect(),
        themes: &themes,
        autoloads: super::script::bound_autoloads(&doc.scripts, &ctx),
        effects: &doc.effects,
    };
    let flattener = Flattener::new(&doc.prefabs);
    let mut summary = PlanSummary::default();
    let mut entity_counts = EntityCounts::new();
    let mut files = materials.files;
    files.extend(terrain_files);
    summary.materials = files.len() as u32;
    files.extend(terrains.files);
    let counts = (&mut summary, &mut entity_counts);
    files.extend(prefabs(doc, &flattener, &refs, &mut ctx, counts)?);
    let counts = (&mut summary, &mut entity_counts);
    files.extend(scenes(doc, &flattener, &refs, &mut ctx, counts)?);
    files.extend(super::world::vfx::effect_files(
        &doc.effects,
        &refs,
        &mut ctx,
    ));
    files.extend(anim_files);
    files.extend(theme_files);
    files.extend(audio::buses(&doc.audio_buses, &mut ctx));
    files.extend(data::data_docs(&doc.data, &mut ctx));
    files.extend(super::baked::baked_files(&doc.baked_textures, &mut ctx));
    files.append(&mut ctx.generated);
    let registered = assets.registered(&ctx);
    let copies = assets.files(&ctx);
    summary.assets = copies.len() as u32;
    files.extend(copies);
    files.extend(input_map(doc, &mut ctx)?);
    files.extend(super::manifest::manifest_keys(doc, &mut ctx));
    report_ui_scaling(doc, &mut ctx);
    unlowered(doc, &mut ctx);
    finish(doc, ctx, files, &registered, (summary, entity_counts))
}

fn prefabs(
    doc: &IxDocument,
    flattener: &Flattener<'_>,
    refs: &Refs<'_, '_>,
    ctx: &mut Ctx<'_>,
    (summary, counts): (&mut PlanSummary, &mut EntityCounts),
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
        counts.insert(path.clone(), entities.len() as u32);
        let text = write_prefab(&PrefabDoc {
            format: FORMAT_VERSION,
            id,
            name: p.name.clone(),
            root,
            entities,
        })
        .map_err(|e| IxError::Write(format!("{path}: {e}")))?;
        out.push(text_file(path, text, Some(p.id.as_str())));
    }
    Ok(out)
}

fn scenes(
    doc: &IxDocument,
    flattener: &Flattener<'_>,
    refs: &Refs<'_, '_>,
    ctx: &mut Ctx<'_>,
    (summary, counts): (&mut PlanSummary, &mut EntityCounts),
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
        counts.insert(path.clone(), entities.len() as u32);
        let text = write_scene(&SceneDoc {
            format: FORMAT_VERSION,
            id,
            name: s.name.clone(),
            entities,
        })
        .map_err(|e| IxError::Write(format!("{path}: {e}")))?;
        out.push(text_file(path, text, Some(s.id.as_str())));
    }
    Ok(out)
}

/// Skeletons are lowered with the skinned meshes and animators naming them (M21 21.5); one
/// nothing names is reported.
fn skeletons(doc: &IxDocument, ctx: &mut Ctx<'_>) {
    let named: std::collections::BTreeSet<&str> = doc
        .scenes
        .iter()
        .flat_map(|s| &s.nodes)
        .chain(
            doc.prefabs
                .iter()
                .flat_map(|p| p.nodes.iter().chain(&p.added_nodes)),
        )
        .flat_map(|n| &n.components)
        .filter_map(|c| match c {
            crate::model::IxComponent::SkinnedMesh { skeleton, .. } => skeleton.as_ref(),
            crate::model::IxComponent::Animator(a) => a.skeleton.as_ref(),
            _ => None,
        })
        .map(|s| s.as_str())
        .collect();
    for s in &doc.skeletons {
        let at = source("", s.id.as_str(), "");
        if named.contains(s.id.as_str()) {
            ctx.cover(at, CoverageOutcome::Mapped);
            continue;
        }
        ctx.report(entry(
            Severity::Info,
            ReportCategory::Animation,
            at.clone(),
            "skeleton",
            format!(
                "no skinned mesh or animator names skeleton {}; nothing needs it",
                s.name
            ),
        ));
        ctx.cover(at, CoverageOutcome::Reported);
    }
}

/// Document parts interchange v1 carries but does not lower yet: each is reported.
fn unlowered(doc: &IxDocument, ctx: &mut Ctx<'_>) {
    skeletons(doc, ctx);
    // A unit bound to a registered component is attached where it is used (`lower::script`).
    let bound: std::collections::BTreeSet<String> = ctx
        .opts
        .scripts
        .iter()
        .filter(|(_, a)| a.builder.is_some())
        .map(|(unit, _)| unit.clone())
        .collect();
    let progress = ctx.opts.progress.clone();
    let mut later = |category, object: &str, feature: &str, step: &str| {
        let at = source("", object, "");
        let carried = format!("{feature} {object} is carried by the interchange");
        let (severity, message) = match progress.get(object).and_then(|p| p.outcome()) {
            Some((severity, why)) if feature == "script" => (severity, format!("{carried}; {why}")),
            _ => (
                Severity::NeedsAgent,
                format!("{carried} but lowered by {step}"),
            ),
        };
        ctx.report(entry(severity, category, at.clone(), feature, message));
        ctx.cover(at, CoverageOutcome::Reported);
    };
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

/// Project physics settings `concordia.toml` doesn't get (layer pairs do: `manifest`).
fn physics_settings(doc: &IxDocument, ctx: &mut Ctx<'_>) {
    let p = &doc.physics;
    let set = [
        ("gravity", p.gravity.is_some()),
        ("layer_names", !p.layer_names.is_empty()),
        ("fixed_timestep", p.fixed_timestep.is_some()),
    ];
    for (field, present) in set {
        if present {
            ctx.report(entry(
                Severity::NeedsAgent,
                ReportCategory::Physics,
                source("", "physics", field),
                field,
                format!(
                    "project physics setting {field} is not written by interchange v1; set it in \
                     the project"
                ),
            ));
        }
    }
}

fn text_file(path: String, text: String, origin: Option<&str>) -> PlannedFile {
    PlannedFile {
        path,
        content: PlannedContent::Text(text),
        asset: None,
        origin: origin.map(str::to_owned),
    }
}

/// `files` with one file per output path: exact copies are kept once, and files from different
/// sources that map to one path are all left out with a `Blocked` entry naming them.
fn unique_outputs(mut files: Vec<PlannedFile>, ctx: &mut Ctx<'_>) -> Vec<PlannedFile> {
    files.sort_by(|a, b| a.path.cmp(&b.path));
    files.dedup();
    let mut out: Vec<PlannedFile> = Vec::with_capacity(files.len());
    let mut iter = files.into_iter().peekable();
    while let Some(first) = iter.next() {
        let mut same = vec![first];
        while let Some(next) = iter.next_if(|f| f.path == same[0].path) {
            same.push(next);
        }
        match same.len() {
            1 => out.extend(same),
            _ => {
                ctx.report(collision(&same));
            }
        }
    }
    out
}

/// The `Blocked` entry for files from different sources that map to one output path.
fn collision(files: &[PlannedFile]) -> crate::report::ReportEntry {
    let names: Vec<&str> = files
        .iter()
        .map(|f| f.origin.as_deref().unwrap_or("a generated file"))
        .collect();
    let path = &files[0].path;
    entry(
        Severity::Blocked,
        ReportCategory::Document,
        source("", path, ""),
        "output_path",
        format!(
            "{} map to {path}; none of them is written (rename or exclude one of the sources)",
            names.join(" and ")
        ),
    )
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
    mut ctx: Ctx<'_>,
    files: Vec<PlannedFile>,
    registered: &[(&crate::model::IxAsset, String)],
    (mut summary, entity_counts): (PlanSummary, EntityCounts),
) -> Result<ImportPlan, IxError> {
    let mut files = unique_outputs(files, &mut ctx);
    summary.forget_missing(&files);
    summary.count_entities(&files, &entity_counts);
    let dest = ctx.opts.dest.clone();
    files.extend(super::registry::registry_file(
        doc, registered, &files, &dest,
    )?);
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
        None,
    ));
    files.push(text_file(
        format!("{dest}/import-provenance.ron"),
        provenance.to_ron()?,
        None,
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

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, text: &str, origin: Option<&str>) -> PlannedFile {
        text_file(path.into(), text.into(), origin)
    }

    #[test]
    fn exact_copies_are_kept_once_without_an_entry() {
        let opts = LowerOptions::new("imported/x", "/src", "test").unwrap();
        let mut ctx = Ctx::new(&opts);
        let a = file("imported/x/a.ron", "same", Some("one"));
        let b = file("imported/x/b.ron", "b", None);
        let out = unique_outputs(vec![a.clone(), b, a], &mut ctx);
        assert_eq!(out.len(), 2);
        assert!(ctx.report.entries.is_empty());
    }

    #[test]
    fn colliding_files_are_all_left_out_and_named() {
        let opts = LowerOptions::new("imported/x", "/src", "test").unwrap();
        let mut ctx = Ctx::new(&opts);
        let files = vec![
            file("imported/x/a.ron", "1", Some("godot:res://a.tscn")),
            file("imported/x/a.ron", "2", None),
            file("imported/x/a.ron", "3", Some("godot:res://sub/a.tscn")),
        ];
        assert!(unique_outputs(files, &mut ctx).is_empty());
        let [entry] = ctx.report.entries.as_slice() else {
            panic!("{:?}", ctx.report.entries)
        };
        assert_eq!(entry.severity, Severity::Blocked);
        for name in [
            "godot:res://a.tscn",
            "a generated file",
            "godot:res://sub/a.tscn",
        ] {
            assert!(entry.message.contains(name), "{}", entry.message);
        }
    }
}
