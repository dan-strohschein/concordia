//! Animation (1.4, M5 5.5): sampled clips (and their property tracks, since 1.17) →
//! `.clip.ron`, graphs → `.animgraph.ron` (their `builtin:animation/<n>` references resolved to
//! the clips' sub-assets), rigs → `.rig.ron` bound to their model's skin. Each written file is an asset with a deterministic id.

use std::collections::{BTreeMap, BTreeSet};

use concordia_anim::{
    BoneTrack, Clip, InitialPose, KeyedBone, PartKeys, PosedBone, describe_clip as describe,
    write_clip,
};
use concordia_assets::{AnimNode, AssetRef, write_animgraph};
use concordia_core::id::AssetId;
use concordia_rig::{validate as validate_rig, write_rig};

use super::anim_props::property_tracks;
use super::assets::Assets;
use super::ctx::{Ctx, entry, source};
use super::names::unique_slugs;
use super::{CoverageOutcome, PlannedAsset, PlannedContent, PlannedFile};
use crate::model::{
    ANIMATION_REF_KIND, IxAnimGraph, IxAnimation, IxBoneSamples, IxDocument, IxKeyedBone,
    IxPartKeys, IxRig, IxSampledClip,
};
use crate::report::{ReportCategory, Severity, SourceRef};

/// The folder animation files go in, under the import's destination.
const FOLDER: &str = "anim";

/// A lowered clip: its engine reference and whether it loops.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ClipRef {
    /// The clip sub-asset.
    pub asset: AssetRef,
    /// Loops.
    pub looping: bool,
}

/// What players on entities name: each lowered clip and written graph, by interchange id.
#[derive(Debug, Default)]
pub(crate) struct AnimRefs {
    /// Clips.
    pub clips: BTreeMap<String, ClipRef>,
    /// Graphs (`.animgraph.ron` assets).
    pub graphs: BTreeMap<String, AssetRef>,
    /// Clips and graphs (by id) that key node properties (M21 21.20): they play without a
    /// skeleton.
    pub keys_properties: BTreeSet<String>,
    /// Each posed skeleton's saved pose, by skeleton id (M21 21.98).
    pub initial_poses: BTreeMap<String, InitialPose>,
}

/// The files for the document's clips, graphs and rigs, and what players can name.
pub(crate) fn lower_anim(
    doc: &IxDocument,
    assets: &Assets<'_>,
    ctx: &mut Ctx<'_>,
) -> (Vec<PlannedFile>, AnimRefs) {
    let mut files = Vec::new();
    let clips = clips(doc, assets, ctx, &mut files);
    let graphs = graphs(doc, &clips, ctx, &mut files);
    rigs(doc, assets, ctx, &mut files);
    let looping: BTreeMap<&str, bool> = doc
        .animations
        .iter()
        .map(|a| (a.id.as_str(), a.looping))
        .collect();
    let clips = clips
        .into_iter()
        .map(|(id, asset)| {
            let looping = looping.get(id.as_str()).copied().unwrap_or(false);
            (id, ClipRef { asset, looping })
        })
        .collect();
    let keys_properties = keys_properties(doc);
    (
        files,
        AnimRefs {
            clips,
            graphs,
            keys_properties,
            initial_poses: initial_poses(doc),
        },
    )
}

/// Each skeleton's saved pose as an `InitialPose` of the bones away from their rest (M21 21.98,
/// ADR-0533); skeletons at rest, or whose pose or rests don't match their bones, have none.
fn initial_poses(doc: &IxDocument) -> BTreeMap<String, InitialPose> {
    doc.skeletons
        .iter()
        .filter(|s| s.pose.len() == s.bones.len() && s.rests.len() == s.bones.len())
        .filter_map(|s| {
            let bones: Vec<PosedBone> = s
                .bones
                .iter()
                .zip(&s.pose)
                .zip(&s.rests)
                .filter(|((_, pose), rest)| **pose != rest.transform)
                .filter_map(|((bone, pose), _)| {
                    Some(PosedBone {
                        bone: bone.clone(),
                        transform: super::entity::transform(pose)?,
                    })
                })
                .collect();
            (!bones.is_empty()).then(|| (s.id.as_str().to_owned(), InitialPose { bones }))
        })
        .collect()
}

/// The ids of sampled clips with property tracks, and of graphs naming one.
fn keys_properties(doc: &IxDocument) -> BTreeSet<String> {
    let mut ids: BTreeSet<String> = doc
        .animations
        .iter()
        .filter(|a| a.sampled.as_ref().is_some_and(|s| !s.properties.is_empty()))
        .map(|a| a.id.to_string())
        .collect();
    let graphs: Vec<String> = doc
        .anim_graphs
        .iter()
        .filter(|g| g.animations.iter().any(|c| ids.contains(c.as_str())))
        .map(|g| g.id.to_string())
        .collect();
    ids.extend(graphs);
    ids
}

/// Each clip's engine reference, by interchange id; sampled clips are written.
fn clips(
    doc: &IxDocument,
    assets: &Assets<'_>,
    ctx: &mut Ctx<'_>,
    files: &mut Vec<PlannedFile>,
) -> BTreeMap<String, AssetRef> {
    let slugs = stems(doc.animations.iter().map(|a| a.name.as_str()));
    let mut refs = BTreeMap::new();
    for (a, stem) in doc.animations.iter().zip(slugs) {
        let at = source("", a.id.as_str(), "");
        let found = match (&a.source, &a.sampled) {
            (Some(model), _) => model_clip(a, model, assets, &at, ctx),
            (None, Some(sampled)) => clip_file(a, sampled, &stem, &at, ctx, files),
            (None, None) => {
                report(
                    ctx,
                    Severity::Dropped,
                    at.clone(),
                    "animation",
                    format!("clip {} has neither a model nor samples", a.name),
                );
                None
            }
        };
        ctx.cover(
            at,
            if found.is_some() {
                CoverageOutcome::Mapped
            } else {
                CoverageOutcome::Reported
            },
        );
        if let Some(r) = found {
            refs.insert(a.id.to_string(), r);
        }
    }
    refs
}

/// A model's clip by sub-path (the model is copied as an asset).
fn model_clip(
    a: &IxAnimation,
    model: &crate::model::IxMeshRef,
    assets: &Assets<'_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Option<AssetRef> {
    let Some(id) = assets.plain(ctx, model.asset.as_str()) else {
        report(
            ctx,
            Severity::Dropped,
            at.clone(),
            "animation",
            format!(
                "clip {}'s model {} is not in the document",
                a.name, model.asset
            ),
        );
        return None;
    };
    Some(AssetRef::Asset {
        id,
        sub: Some(model.sub_path.clone()),
    })
}

/// One bone's samples (or key values) in the clip's single precision.
fn bone_track(s: &IxBoneSamples) -> BoneTrack {
    BoneTrack {
        translation: s.translation.iter().map(|v| v.map(|c| c as f32)).collect(),
        rotation: s.rotation.iter().map(|v| v.map(|c| c as f32)).collect(),
        scale: s.scale.iter().map(|v| v.map(|c| c as f32)).collect(),
    }
}

/// One bone at its source keys (since 1.60).
fn keyed_bone(k: &IxKeyedBone) -> KeyedBone {
    let part = |p: &IxPartKeys| PartKeys {
        times: p.times.iter().map(|t| *t as f32).collect(),
        step: p.step,
    };
    KeyedBone {
        values: bone_track(&k.values),
        translation: part(&k.translation),
        rotation: part(&k.rotation),
        scale: part(&k.scale),
    }
}

/// The clip's own length when it isn't its whole frames (`frames / rate`) but lies in its last
/// frame; otherwise none (the frames are the length).
fn exact_length(duration_s: f64, sampled: &IxSampledClip) -> Option<f32> {
    let (rate, frames) = (f64::from(sampled.rate), f64::from(sampled.frames));
    let whole = frames / rate;
    let in_last = duration_s > (frames - 1.0) / rate && duration_s <= whole;
    (rate > 0.0 && in_last && (duration_s - whole).abs() > 1e-5).then_some(duration_s as f32)
}

/// A sampled clip written as `<dest>/anim/<stem>.clip.ron` (sub-asset `clip/<stem>`).
fn clip_file(
    a: &IxAnimation,
    sampled: &IxSampledClip,
    stem: &str,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
    files: &mut Vec<PlannedFile>,
) -> Option<AssetRef> {
    let clip = Clip {
        looping: a.looping,
        rig: None,
        curves: BTreeMap::new(),
        bones: sampled
            .bones
            .iter()
            .map(|(bone, s)| (bone.clone(), bone_track(s)))
            .collect(),
        keyed: sampled
            .keyed
            .iter()
            .map(|(bone, k)| (bone.clone(), keyed_bone(k)))
            .collect(),
        length: exact_length(a.duration_s, sampled),
        events: BTreeMap::new(),
        properties: property_tracks(&sampled.properties, &a.name, at, ctx),
        ..Clip::new(sampled.rate, sampled.frames)
    };
    let text = match write_clip(&clip) {
        Ok(t) => t,
        Err(problems) => {
            report(
                ctx,
                Severity::Blocked,
                at.clone(),
                "animation",
                format!(
                    "clip {} is not a valid .clip.ron: {}",
                    a.name,
                    describe(&problems)
                ),
            );
            return None;
        }
    };
    if let Some(same) = same_clip(&text, files) {
        return Some(same);
    }
    let id = written(ctx, a.id.as_str(), &format!("{stem}.clip.ron"), text, files)?;
    Some(AssetRef::Asset {
        id,
        sub: Some(format!("clip/{stem}")),
    })
}

/// The clip already written with `text` (M21 21.5b: equal clips, as scenes sharing a rig have,
/// share one file; a second equal file's `clip/<stem>` didn't resolve).
fn same_clip(text: &str, files: &[PlannedFile]) -> Option<AssetRef> {
    let f = files.iter().find(|f| {
        f.path.ends_with(".clip.ron") && matches!(&f.content, PlannedContent::Text(t) if t == text)
    })?;
    let stem = f.path.rsplit('/').next()?.strip_suffix(".clip.ron")?;
    Some(AssetRef::Asset {
        id: f.asset.as_ref()?.id,
        sub: Some(format!("clip/{stem}")),
    })
}

/// Writes each graph; the written ones' assets, by interchange id.
fn graphs(
    doc: &IxDocument,
    clips: &BTreeMap<String, AssetRef>,
    ctx: &mut Ctx<'_>,
    files: &mut Vec<PlannedFile>,
) -> BTreeMap<String, AssetRef> {
    let mut refs = BTreeMap::new();
    let slugs = stems(doc.anim_graphs.iter().map(|g| g.name.as_str()));
    for (g, stem) in doc.anim_graphs.iter().zip(slugs) {
        let at = source("", g.id.as_str(), "");
        let text =
            resolved(g, clips).and_then(|graph| write_animgraph(&graph).map_err(|e| e.to_string()));
        let outcome = match text {
            Ok(text) => match written(
                ctx,
                g.id.as_str(),
                &format!("{stem}.animgraph.ron"),
                text,
                files,
            ) {
                Some(id) => {
                    refs.insert(g.id.to_string(), AssetRef::Asset { id, sub: None });
                    CoverageOutcome::Mapped
                }
                None => CoverageOutcome::Reported,
            },
            Err(why) => {
                report(
                    ctx,
                    Severity::Blocked,
                    at.clone(),
                    "anim_graph",
                    format!("graph {} is not written: {why}", g.name),
                );
                CoverageOutcome::Reported
            }
        };
        ctx.cover(at, outcome);
    }
    refs
}

/// `g`'s graph with every `builtin:animation/<n>` reference replaced by the clip's asset.
fn resolved(
    g: &IxAnimGraph,
    clips: &BTreeMap<String, AssetRef>,
) -> Result<concordia_assets::AnimGraph, String> {
    let resolve = |r: &mut AssetRef| -> Result<(), String> {
        let AssetRef::Builtin { kind, name } = &*r else {
            return Ok(());
        };
        if kind != ANIMATION_REF_KIND {
            return Ok(());
        }
        let index: usize = name
            .parse()
            .map_err(|_| format!("{r} names no clip index"))?;
        let id = g
            .animations
            .get(index)
            .ok_or_else(|| format!("{r}: the graph lists {} clips", g.animations.len()))?;
        *r = clips
            .get(id.as_str())
            .cloned()
            .ok_or_else(|| format!("clip {id} was not imported"))?;
        Ok(())
    };
    let mut graph = g.graph.clone();
    for node in graph.nodes.values_mut() {
        match node {
            AnimNode::Clip { clip, .. } => resolve(clip)?,
            AnimNode::OneShot {
                reference: Some(r), ..
            } => resolve(r)?,
            _ => {}
        }
    }
    Ok(graph)
}

fn rigs(doc: &IxDocument, assets: &Assets<'_>, ctx: &mut Ctx<'_>, files: &mut Vec<PlannedFile>) {
    let slugs = stems(doc.rigs.iter().map(|r| r.name.as_str()));
    for (r, stem) in doc.rigs.iter().zip(slugs) {
        let at = source("", r.id.as_str(), "");
        let outcome = match rig_text(r, assets, ctx) {
            Ok(text) => {
                match written(ctx, r.id.as_str(), &format!("{stem}.rig.ron"), text, files) {
                    Some(_) => CoverageOutcome::Mapped,
                    None => CoverageOutcome::Reported,
                }
            }
            Err(why) => {
                report(
                    ctx,
                    Severity::Blocked,
                    at.clone(),
                    "rig",
                    format!("rig {} is not written: {why}", r.name),
                );
                CoverageOutcome::Reported
            }
        };
        ctx.cover(at, outcome);
    }
}

/// The rig bound to its skin, as canonical text.
fn rig_text(r: &IxRig, assets: &Assets<'_>, ctx: &Ctx<'_>) -> Result<String, String> {
    let model = assets
        .plain(ctx, r.skin.asset.as_str())
        .ok_or_else(|| format!("its model {} is not in the document", r.skin.asset))?;
    let mut rig = r.rig.clone();
    rig.skeleton = AssetRef::Asset {
        id: model,
        sub: Some(r.skin.sub_path.clone()),
    };
    let problems = validate_rig(&rig);
    if !problems.is_empty() {
        let lines: Vec<String> = problems
            .iter()
            .map(|p| format!("{}: {}", p.path, p.message))
            .collect();
        return Err(lines.join("; "));
    }
    write_rig(&rig).map_err(|e| e.to_string())
}

/// Plans `<dest>/anim/<file>` as the asset of interchange item `item`; its id, or none if the
/// id can't be made (reported).
fn written(
    ctx: &mut Ctx<'_>,
    item: &str,
    file: &str,
    text: String,
    files: &mut Vec<PlannedFile>,
) -> Option<AssetId> {
    match ctx.id::<AssetId>("asset", item) {
        Ok(id) => {
            files.push(PlannedFile {
                path: format!("{}/{FOLDER}/{file}", ctx.opts.dest),
                content: PlannedContent::Text(text),
                asset: Some(PlannedAsset { id, settings: None }),
                origin: Some(item.to_owned()),
            });
            Some(id)
        }
        Err(e) => {
            report(
                ctx,
                Severity::Blocked,
                source("", item, ""),
                "id",
                e.to_string(),
            );
            None
        }
    }
}

/// File stems: unique slugs without dots (a stem names the clip sub-asset).
fn stems<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    unique_slugs(names)
        .into_iter()
        .map(|s| s.replace('.', "-"))
        .collect()
}

fn report(ctx: &mut Ctx<'_>, severity: Severity, at: SourceRef, feature: &str, message: String) {
    ctx.report(entry(
        severity,
        ReportCategory::Animation,
        at,
        feature,
        message,
    ));
}
