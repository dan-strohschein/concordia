//! `rig.bake` (12.11): a clip baked through a rig into a new `.clip.ron`, as one undoable
//! document edit: to bone tracks (freezing the rig), or to control curves (the backward solve).

use std::num::NonZeroU32;
use std::sync::Arc;

use concordia_anim::{
    CLIP_EXTENSION, CLIP_VERSION, Clip, describe_clip, load_skeleton, read_clip, write_clip,
};
use concordia_api::{ApiError, CallCtx, Engine, Method};
use concordia_assets::{AssetDb, AssetKind, AssetRef, ClipData};
use concordia_command::Actor;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::{invalid, rig_state};
use crate::bake::{
    BakeError, DEFAULT_TOLERANCE, bake_bones, bake_controls, clip_poses, sampled_clip,
};
use crate::engine::library::BoundRig;
use crate::format::Rig;
use crate::unit::UnitRegistry;

/// The frame rate an imported clip without one is sampled at.
const IMPORTED_RATE: u32 = 30;

/// What `rig.bake` produces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum BakeTo {
    /// Bone tracks sampled at every frame through the rig (no rig needed to play them).
    Bones,
    /// Control curves the rig's backward event recovers at every frame, reduced to keys.
    Controls,
}

/// Bake a clip through a rig into a new `.clip.ron`, as one undoable transaction by your actor.
/// `to: Bones` samples the rig at every frame into bone tracks (freezing a control clip, or a rig
/// layer over a clip's bone tracks); the result plays with no rig. `to: Controls` solves the
/// rig backward at every frame of a skeleton clip (a `.clip.ron` of bone tracks, or an imported
/// clip such as "asset:<id>#clip/walk") into control curves, keeping only the keys a cubic curve
/// needs within `tolerance`. Rigs are evaluated with the character at the origin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RigBake;

/// `rig.bake` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct RigBakeParams {
    /// The source: a project-relative `.clip.ron`, or an imported clip ("asset:<id>#clip/<name>").
    pub clip: String,
    /// Bones or Controls.
    pub to: BakeTo,
    /// The project-relative `.clip.ron` to write (created or replaced).
    pub path: String,
    /// The rig ("asset:<id>" of a `.rig.ron`); default: the source clip's rig.
    #[serde(default)]
    pub rig: Option<AssetRef>,
    /// `to: Controls`: how far a curve may stray from the solved values (metres, degrees or plain
    /// units; default 0.0001).
    #[serde(default)]
    pub tolerance: Option<f32>,
    /// Who is editing (default: the session's actor).
    #[serde(default)]
    pub actor: Option<Actor>,
}

/// `rig.bake` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RigBakeResult {
    /// The file's text changed (one undo step).
    pub written: bool,
    /// Frames per second.
    pub rate: u32,
    /// Length in frames.
    pub frames: u32,
    /// Bone tracks written (`to: Bones`).
    pub bones: u32,
    /// Control channels written (`to: Controls`).
    pub channels: u32,
    /// Keys written over every channel (`to: Controls`).
    pub keys: u32,
}

impl Method for RigBake {
    const NAME: &'static str = "rig.bake";
    const MUTATES: bool = true;
    type Params = RigBakeParams;
    type Result = RigBakeResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: RigBakeParams,
    ) -> Result<RigBakeResult, ApiError> {
        let state = rig_state(engine)?;
        let source = Source::read(engine, &p.clip)?;
        let rig_ref = p.rig.clone().or_else(|| source.rig()).ok_or_else(|| {
            invalid("the source clip names no rig; pass `rig`")
                .at("/rig")
                .suggest(["pass the rig's \"asset:<id>\"".to_owned()])
        })?;
        let bound = bind(engine, state.units(), &rig_ref)?;
        let clip = source.into_clip(&bound)?;
        let baked = match p.to {
            BakeTo::Bones => bake_bones(&bound, &clip).map_err(bake_error)?,
            BakeTo::Controls => to_controls(&bound, &clip, rig_ref, p.tolerance)?,
        };
        let text = write_clip(&baked).map_err(|e| invalid(describe_clip(&e)))?;
        let written = engine.write_text(ctx, "rig.bake", &p.path, CLIP_EXTENSION, &text)?;
        Ok(RigBakeResult {
            written,
            rate: baked.rate,
            frames: baked.frames,
            bones: count(baked.bones.len()),
            channels: count(baked.curves.len()),
            keys: count(baked.curves.values().map(Vec::len).sum()),
        })
    }
}

/// The clip to bake from.
enum Source {
    /// A `.clip.ron`.
    Text(Box<Clip>),
    /// An imported skeleton clip.
    Imported(ClipData),
}

impl Source {
    /// The `.clip.ron` at `clip`, or the imported clip an `asset:` reference names.
    fn read(engine: &mut Engine, clip: &str) -> Result<Self, ApiError> {
        if let Ok(reference) = clip.parse::<AssetRef>() {
            let db = engine
                .state_mut::<AssetDb>()
                .ok_or_else(|| invalid("there is no [assets] module to load the clip from"))?;
            let data: ClipData = db
                .load(&reference, AssetKind::Clip)
                .map_err(|e| invalid(e.to_string()).at("/clip"))?;
            return Ok(Self::Imported(data));
        }
        let text = engine.read_text(clip, CLIP_EXTENSION)?.ok_or_else(|| {
            invalid(format!("{clip} doesn't exist"))
                .at("/clip")
                .suggest([
                    "pass a project-relative .clip.ron, or \"asset:<id>#clip/<name>\"".to_owned(),
                ])
        })?;
        read_clip(&text)
            .map(|c| Self::Text(Box::new(c)))
            .map_err(|e| invalid(describe_clip(&e)).at("/clip"))
    }

    /// The rig a text clip names.
    fn rig(&self) -> Option<AssetRef> {
        match self {
            Self::Text(clip) => clip.rig.clone(),
            Self::Imported(_) => None,
        }
    }

    /// As a text clip; an imported one sampled at its own rate on `bound`'s skeleton.
    fn into_clip(self, bound: &BoundRig) -> Result<Clip, ApiError> {
        match self {
            Self::Text(clip) => Ok(*clip),
            Self::Imported(data) => {
                let rate = data
                    .frame_rate
                    .map(|r| r.round())
                    .filter(|r| r.is_finite() && *r >= 1.0 && *r <= u32::MAX as f32)
                    .map_or(IMPORTED_RATE, |r| r as u32);
                let rate = NonZeroU32::new(rate).unwrap_or(NonZeroU32::MIN);
                sampled_clip(bound.skeleton(), &data, rate)
                    .map_err(|e| bake_error(BakeError::Clip(e.to_string())))
            }
        }
    }
}

/// The imported rig `rig`, compiled against its skeleton with `units`.
fn bind(engine: &mut Engine, units: &UnitRegistry, rig: &AssetRef) -> Result<BoundRig, ApiError> {
    let (registry, db) = engine.registry_and_state_mut::<AssetDb>();
    let db = db.ok_or_else(|| invalid("there is no [assets] module to load the rig from"))?;
    let loaded: Rig = db
        .load(rig, AssetKind::Rig)
        .map_err(|e| invalid(e.to_string()).at("/rig"))?;
    let skeleton = load_skeleton(db, registry, &loaded.skeleton)
        .map_err(|e| invalid(format!("the rig's skeleton: {e}")).at("/rig"))?;
    BoundRig::compile(&loaded, Arc::new(skeleton), units)
        .map_err(|e| invalid(format!("the rig doesn't bind: {e}")).at("/rig"))
}

/// `clip`'s bone tracks solved backward through `bound` into a control clip of `rig`.
fn to_controls(
    bound: &BoundRig,
    clip: &Clip,
    rig: AssetRef,
    tolerance: Option<f32>,
) -> Result<Clip, ApiError> {
    if !clip.curves.is_empty() {
        return Err(
            invalid("the source clip keys controls; bake it to bones first")
                .at("/clip")
                .suggest(["rig.bake with to: Bones, then bake that clip to controls".to_owned()]),
        );
    }
    let poses = clip_poses(bound.skeleton(), clip).map_err(bake_error)?;
    let tolerance = tolerance.unwrap_or(DEFAULT_TOLERANCE);
    let curves = bake_controls(bound, &poses, tolerance).map_err(|e| match e {
        BakeError::Tolerance(_) => bake_error(e).at("/tolerance"),
        other => bake_error(other),
    })?;
    Ok(Clip {
        version: CLIP_VERSION,
        rate: clip.rate,
        frames: clip.frames,
        looping: clip.looping,
        rig: Some(rig),
        curves,
        bones: Default::default(),
        events: clip.events.clone(),
        notifies: clip.notifies.clone(),
        preview_mesh: clip.preview_mesh.clone(),
        source: clip.source.clone(),
        layers: Default::default(),
        properties: clip.properties.clone(),
        keyed: Default::default(),
        length: clip.length,
    })
}

fn bake_error(e: BakeError) -> ApiError {
    invalid(e.to_string())
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}
