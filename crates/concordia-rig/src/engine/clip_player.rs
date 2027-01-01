//! Live control playback (12.10b, R18): `RigClipPlayer` plays a `.clip.ron`'s control channels
//! into its entity's `RigInstance.controls` in `FrameEnd`, after `anim.sample` and before
//! `rig.solve`, so a control clip layers over whatever the animation graph posed. Anim's graph
//! format and evaluator are untouched.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use concordia_anim::{
    CHUNK, CLIP_EXTENSION, Clip, ClipCurves, ClipDiagnostic, SAMPLE, advance, describe_clip,
    read_clip,
};
use concordia_api::Engine;
use concordia_assets::Skinned;
use concordia_reflect::Reflect;
use concordia_terra::{Phase, Schedule, SystemCtx, View, World, processor};
use serde::{Deserialize, Serialize};

use crate::engine::clip_controls::ClipControls;
use crate::engine::instance::RigInstance;
use crate::engine::library::RigLibrary;
use crate::engine::play::PlayRigs;
use crate::engine::processors::SOLVE;
use crate::format::Value;

/// `rig.clip`: advances clip players and writes their controls (`FrameEnd`).
pub const CLIP: &str = "rig.clip";

/// Plays a control clip (`.clip.ron`) on this entity's `RigInstance`: each tick it advances, and
/// the controls the clip keys take its values before the rig solves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Animation")]
#[serde(deny_unknown_fields)]
pub struct RigClipPlayer {
    /// The clip: a project-relative `.clip.ron` path, read when play starts.
    pub clip: String,
    /// Playback position in seconds.
    #[serde(default)]
    pub time: f32,
    /// Playback rate (1 = as authored, negative plays backward).
    #[serde(default = "one")]
    pub speed: f32,
    /// Wraps at the end; otherwise holds the last frame.
    #[serde(default = "yes")]
    pub looping: bool,
    /// How much the clip's values replace the controls' initial values (0: not at all).
    #[serde(default = "one")]
    #[reflect(range(min = 0.0, max = 1.0))]
    pub weight: f32,
}

fn one() -> f32 {
    1.0
}

fn yes() -> bool {
    true
}

impl RigClipPlayer {
    /// Plays `clip` from 0 at normal speed and full weight, looping.
    pub fn new(clip: impl Into<String>) -> Self {
        Self {
            clip: clip.into(),
            time: 0.0,
            speed: one(),
            looping: yes(),
            weight: one(),
        }
    }
}

/// One control clip, ready to play.
#[derive(Debug, Clone, PartialEq)]
pub struct RigClip {
    curves: ClipCurves,
    controls: ClipControls,
}

impl RigClip {
    /// `clip`'s curves, or its problems.
    pub fn new(clip: &Clip) -> Result<Self, Vec<ClipDiagnostic>> {
        let curves = ClipCurves::new(clip)?;
        let controls = ClipControls::new(curves.channels());
        Ok(Self { curves, controls })
    }

    /// Its curves.
    pub fn curves(&self) -> &ClipCurves {
        &self.curves
    }

    /// The keyed controls' values `seconds` into the clip, blended by `weight` from `initial`
    /// (the rig's animatable controls and their initial values).
    pub fn controls_at(
        &self,
        seconds: f32,
        initial: &BTreeMap<String, Value>,
        weight: f32,
    ) -> Vec<(String, Value)> {
        self.controls
            .values(|c| self.curves.sample(c, seconds), initial, weight)
    }
}

/// The control clips a play world's players use, by path (fixed while it plays).
#[derive(Debug, Clone, Default)]
pub struct RigClips {
    clips: BTreeMap<String, Arc<RigClip>>,
}

impl RigClips {
    /// No clips.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds `clip` as `path`, or returns its problems.
    pub fn insert(
        &mut self,
        path: impl Into<String>,
        clip: &Clip,
    ) -> Result<(), Vec<ClipDiagnostic>> {
        self.clips
            .insert(path.into(), Arc::new(RigClip::new(clip)?));
        Ok(())
    }

    /// The clip at `path`.
    pub fn get(&self, path: &str) -> Option<&Arc<RigClip>> {
        self.clips.get(path)
    }

    /// Reads every clip `world`'s players name from the project; failures are logged, and those
    /// players hold.
    pub fn load(engine: &Engine, world: &World) -> Self {
        let mut clips = Self::new();
        for path in player_clips(world) {
            let loaded = engine
                .read_text(&path, CLIP_EXTENSION)
                .map_err(|e| e.message)
                .and_then(|text| text.ok_or_else(|| "the file doesn't exist".to_owned()))
                .and_then(|text| read_clip(&text).map_err(|p| describe_clip(&p)))
                .and_then(|clip| {
                    clips
                        .insert(path.clone(), &clip)
                        .map_err(|p| describe_clip(&p))
                });
            if let Err(problem) = loaded {
                tracing::warn!(target: "concordia::rig", path, problem, "control clip skipped; its players hold");
            }
        }
        clips
    }
}

/// Every clip path a `RigClipPlayer` in `world` names, sorted.
fn player_clips(world: &World) -> BTreeSet<String> {
    world
        .sorted_with::<RigClipPlayer>()
        .into_iter()
        .filter_map(|id| world.get::<RigClipPlayer>(id).map(|p| p.clip.clone()))
        .collect()
}

/// Adds `rig.clip` to `FrameEnd`, after `anim.sample` and before `rig.solve` (add the rig
/// processors first), over a fixed library.
pub fn add_clip_processor(schedule: &mut Schedule, rigs: Arc<RigLibrary>, clips: Arc<RigClips>) {
    add_reloadable_clip_processor(schedule, Arc::new(PlayRigs::new(rigs, 0)), clips);
}

/// [`add_clip_processor`] over the play world's reloadable rigs (12.9), read every tick.
pub fn add_reloadable_clip_processor(
    schedule: &mut Schedule,
    rigs: Arc<PlayRigs>,
    clips: Arc<RigClips>,
) {
    schedule.add_processor(
        processor(CLIP, Phase::FrameEnd)
            .writes::<RigClipPlayer>()
            .writes::<RigInstance>()
            .reads::<Skinned>()
            .lod()
            .after(SAMPLE)
            .before(SOLVE)
            .run(move |view: &mut View<'_>, ctx: &SystemCtx<'_>| {
                play_all(&rigs.current(), &clips, view, ctx)
            }),
    );
}

/// Advances every due player by its elapsed scaled time and writes its controls, in parallel.
fn play_all(rigs: &RigLibrary, clips: &RigClips, view: &mut View<'_>, ctx: &SystemCtx<'_>) {
    if let Ok(query) = view.query::<(&mut RigClipPlayer, &mut RigInstance, &Skinned)>() {
        query.par_for_each_due(ctx.jobs, CHUNK, |_, due, (player, instance, skinned)| {
            play_one(rigs, clips, due.dt, player, instance, skinned);
        });
    }
}

/// One player: an unknown clip holds; an unloaded rig or zero weight leaves the controls alone.
fn play_one(
    rigs: &RigLibrary,
    clips: &RigClips,
    dt: f32,
    player: &mut RigClipPlayer,
    instance: &mut RigInstance,
    skinned: &Skinned,
) {
    let Some(clip) = clips.get(&player.clip) else {
        return;
    };
    let duration = clip.curves.duration();
    player.time = advance(player.time, dt * player.speed, duration, player.looping);
    if player.weight.is_nan() || player.weight <= 0.0 {
        return;
    }
    let Some(bound) = rigs.get(&instance.rig, &skinned.skin) else {
        return;
    };
    for (name, value) in clip.controls_at(player.time, bound.animatable_controls(), player.weight) {
        instance.controls.insert(name, value);
    }
}
