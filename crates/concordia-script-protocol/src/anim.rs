//! Animation components and signals shared by `concordia-anim` and the guest SDK (M21 21.39,
//! ADR-0454), so scripts read and write the engine's own types (ADR-0452 point 1): clip players
//! (Godot's `AnimationPlayer`), graph players (an AnimInstance's variables, Godot's
//! `AnimationTree` parameters and state machine playback), a named clip library, montages
//! played over the pose (`Montage_Play`), bone attachments (`AttachToComponent` with a socket,
//! Godot's `BoneAttachment3D`) and what the engine raises when playback ends.

use std::collections::BTreeMap;

use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::reference::AssetRef;

/// The slot a montage plays in when none is named (Unreal's `DefaultSlot`).
pub const DEFAULT_SLOT: &str = "DefaultSlot";

/// The longest montage blend, in seconds.
pub const MAX_BLEND: f32 = 60.0;

fn one() -> f32 {
    1.0
}

fn yes() -> bool {
    true
}

fn default_slot() -> String {
    DEFAULT_SLOT.to_owned()
}

/// Plays `clip` on this entity's skeleton (its `Skinned` skin), writing its `Pose` each tick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Animation")]
#[serde(deny_unknown_fields)]
pub struct AnimPlayer {
    /// The clip (`asset:<id>#clip/<name>`).
    #[reflect(replicated)]
    pub clip: AssetRef,
    /// Playback position in seconds.
    #[serde(default)]
    #[reflect(replicated)]
    pub time: f32,
    /// Playback rate (1 = as authored, negative plays backward).
    #[serde(default = "one")]
    #[reflect(replicated)]
    pub speed: f32,
    /// Wraps at the end; otherwise holds the last pose.
    #[serde(default = "yes")]
    #[reflect(replicated)]
    pub looping: bool,
    /// Clips played in turn after this one ends (Godot's `queue`; a looping clip never ends).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub queue: Vec<QueuedClip>,
    /// Set by the engine when a clip that doesn't loop reaches its end with nothing queued
    /// (Godot's `is_playing` false); cleared by a new clip.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[reflect(replicated)]
    pub ended: bool,
}

impl AnimPlayer {
    /// Plays `clip` from 0 at normal speed, looping.
    pub fn new(clip: AssetRef) -> Self {
        Self {
            clip,
            time: 0.0,
            speed: one(),
            looping: yes(),
            queue: Vec::new(),
            ended: false,
        }
    }

    /// Plays `clip` once from 0 (Godot's `play` of a clip that doesn't loop).
    pub fn once(clip: AssetRef) -> Self {
        Self {
            looping: false,
            ..Self::new(clip)
        }
    }

    /// Plays `clip` after this one (and anything queued before it) ends.
    #[must_use]
    pub fn then(mut self, clip: AssetRef, looping: bool) -> Self {
        self.queue.push(QueuedClip { clip, looping });
        self
    }
}

/// A clip waiting in an [`AnimPlayer`]'s queue.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct QueuedClip {
    /// The clip.
    pub clip: AssetRef,
    /// Whether it loops once it plays.
    #[serde(default)]
    pub looping: bool,
}

/// Plays an animation graph on this entity's skeleton (its `Skinned` skin), writing its `Pose`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Animation")]
#[serde(deny_unknown_fields)]
pub struct AnimGraphPlayer {
    /// The graph (`asset:<id>` of an `.animgraph.ron`).
    #[reflect(replicated)]
    pub graph: AssetRef,
    /// Float parameters (missing ones use the graph's defaults).
    #[serde(default)]
    #[reflect(replicated)]
    pub floats: BTreeMap<String, f32>,
    /// Int parameters.
    #[serde(default)]
    #[reflect(replicated)]
    pub ints: BTreeMap<String, i32>,
    /// Bool parameters.
    #[serde(default)]
    #[reflect(replicated)]
    pub bools: BTreeMap<String, bool>,
    /// Triggers fired for the next evaluation (cleared after it).
    #[serde(default)]
    pub triggers: Vec<String>,
    /// Travel requests: state machine node → target state (cleared after the next evaluation).
    #[serde(default)]
    pub travel: BTreeMap<String, String>,
    /// Start requests: state machine node → state entered at once, from its start, with no
    /// cross-fade (Godot's `start`; cleared after the next evaluation, applied before travel).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub start: BTreeMap<String, String>,
    /// Written by the engine: each state machine node's current state after the last
    /// evaluation (Godot's `get_current_node`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[reflect(replicated)]
    pub states: BTreeMap<String, String>,
    /// Custom timelines by clip node name, set at run time (M21 21.105; Godot's
    /// `AnimationNodeAnimation.use_custom_timeline`, Unreal's sequence player start position and
    /// a montage section's length): each replaces its node's clip window and loop flag.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[reflect(replicated)]
    pub timelines: BTreeMap<String, ClipTimeline>,
}

/// A clip node's custom timeline: it plays `length` seconds of its clip from `start`, looping
/// within that window or holding its last pose (Godot's `start_offset`, `timeline_length` and
/// `loop_mode` with `stretch_time_scale` off).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ClipTimeline {
    /// Seconds into the clip where the window begins (at least 0).
    pub start: f32,
    /// The window's length in seconds (above 0); clip time past the clip's end wraps when the
    /// window loops and holds the clip's last pose otherwise.
    pub length: f32,
    /// Wraps at the window's end; otherwise holds the window's last pose and ends.
    #[serde(default)]
    pub looping: bool,
}

impl ClipTimeline {
    /// The window from `start` lasting `length` seconds, checked.
    pub fn new(start: f32, length: f32, looping: bool) -> Result<Self, String> {
        let timeline = Self {
            start,
            length,
            looping,
        };
        timeline.check().map(|()| timeline)
    }

    /// An error unless `start` is finite and at least 0 and `length` finite and above 0.
    pub fn check(&self) -> Result<(), String> {
        if !(self.start.is_finite() && self.start >= 0.0) {
            return Err(format!(
                "a clip timeline's start must be finite and at least 0, got {}",
                self.start
            ));
        }
        match self.length.is_finite() && self.length > 0.0 {
            true => Ok(()),
            false => Err(format!(
                "a clip timeline's length must be finite and above 0, got {}",
                self.length
            )),
        }
    }
}

/// The bool parameter the engine writes with one-shot `node`'s live state: true while its shot
/// plays, fade-out included (Godot's read-only `parameters/<node>/active`; Unreal's
/// `Montage_IsActive`).
pub fn one_shot_active(node: &str) -> String {
    format!("{node}-active")
}

impl AnimGraphPlayer {
    /// Plays `graph` with its default parameters.
    pub fn new(graph: AssetRef) -> Self {
        Self {
            graph,
            floats: BTreeMap::new(),
            ints: BTreeMap::new(),
            bools: BTreeMap::new(),
            triggers: Vec::new(),
            travel: BTreeMap::new(),
            start: BTreeMap::new(),
            states: BTreeMap::new(),
            timelines: BTreeMap::new(),
        }
    }

    /// Whether one-shot `node`'s shot played at the last evaluation, fade-out included (Godot's
    /// `parameters/<node>/active`; Unreal's `Montage_IsActive`).
    pub fn one_shot_playing(&self, node: &str) -> bool {
        self.bools
            .get(&one_shot_active(node))
            .copied()
            .unwrap_or(false)
    }

    /// The state machine `machine`'s current state after the last evaluation.
    pub fn current_state(&self, machine: &str) -> Option<&str> {
        self.states.get(machine).map(String::as_str)
    }
}

/// The clips this entity may play by name (Godot's `AnimationMixer` libraries; the sequences an
/// Unreal AnimInstance references): loaded with the play world and bound to the entity's skin,
/// so a script can play, queue or montage any of them.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Animation", default)]
#[serde(deny_unknown_fields)]
pub struct ClipLibrary {
    /// Clips by name (`"attack"`, or a library's `"combat/attack"`).
    pub clips: BTreeMap<String, AssetRef>,
    /// Clip lengths in seconds by name, filled in play from the loaded clips (M21 21.68).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub lengths: BTreeMap<String, f32>,
}

impl ClipLibrary {
    /// The clip named `name`.
    pub fn get(&self, name: &str) -> Option<&AssetRef> {
        self.clips.get(name)
    }

    /// The length in seconds of the clip named `name`, once play loaded it (Godot's
    /// `get_animation(name).length`; Unreal's `UAnimSequenceBase::GetPlayLength`).
    pub fn length(&self, name: &str) -> Option<f32> {
        self.lengths.get(name).copied()
    }

    /// The name of `clip` (Godot's `current_animation` from the playing clip).
    pub fn name_of(&self, clip: &AssetRef) -> Option<&str> {
        self.clips
            .iter()
            .find(|(_, c)| *c == clip)
            .map(|(n, _)| n.as_str())
    }
}

/// A clip played once over the entity's pose, blended in and out (Unreal's Anim Montage in a
/// slot, `Montage_Play`; Godot's one-shot over an `AnimationTree`). The engine advances it,
/// writes its `weight` and removes it when it has blended out, raising [`MontageEnded`].
/// Inserting another montage replaces it. It covers the whole body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Animation")]
#[serde(deny_unknown_fields)]
pub struct AnimMontage {
    /// The clip.
    pub clip: AssetRef,
    /// The slot it plays in (informational; every slot is the whole body).
    #[serde(default = "default_slot")]
    pub slot: String,
    /// Playback position in seconds (`Montage_GetPosition`).
    #[serde(default)]
    pub time: f32,
    /// Play rate (`InPlayRate`; 0 holds, negative is refused).
    #[serde(default = "one")]
    pub rate: f32,
    /// Seconds to blend in.
    #[serde(default)]
    pub blend_in: f32,
    /// Seconds to blend out, ending at the clip's end.
    #[serde(default)]
    pub blend_out: f32,
    /// Wraps instead of ending (it then ends only when stopped).
    #[serde(default)]
    pub looping: bool,
    /// A stop request: blend out over this many seconds from now (`Montage_Stop`).
    #[serde(default)]
    pub stop: Option<f32>,
    /// Seconds since the stop request (written by the engine).
    #[serde(default)]
    pub stopping: f32,
    /// Seconds played since it started (written by the engine; drives the blend-in).
    #[serde(default)]
    pub elapsed: f32,
    /// Its current share of the pose, 0 to 1 (written by the engine).
    #[serde(default)]
    pub weight: f32,
}

impl AnimMontage {
    /// Plays `clip` once in the default slot at rate 1 with no blends.
    pub fn new(clip: AssetRef) -> Self {
        Self {
            clip,
            slot: default_slot(),
            time: 0.0,
            rate: one(),
            blend_in: 0.0,
            blend_out: 0.0,
            looping: false,
            stop: None,
            stopping: 0.0,
            elapsed: 0.0,
            weight: 0.0,
        }
    }

    /// Blends in over `blend_in` and out over `blend_out` seconds.
    #[must_use]
    pub fn blends(mut self, blend_in: f32, blend_out: f32) -> Self {
        self.blend_in = blend_in;
        self.blend_out = blend_out;
        self
    }

    /// Plays at `rate`.
    #[must_use]
    pub fn rate(mut self, rate: f32) -> Self {
        self.rate = rate;
        self
    }

    /// Plays in `slot`.
    #[must_use]
    pub fn slot(mut self, slot: impl Into<String>) -> Self {
        self.slot = slot.into();
        self
    }

    /// Checks the rate, blends, position and stop request: finite, not negative, blends at most
    /// [`MAX_BLEND`].
    pub fn check(&self) -> Result<(), String> {
        check_montage_number("rate", self.rate)?;
        check_montage_number("time", self.time)?;
        check_blend("blend_in", self.blend_in)?;
        check_blend("blend_out", self.blend_out)?;
        self.stop.map_or(Ok(()), |s| check_blend("stop", s))
    }

    /// Its share of the pose after `elapsed` seconds at position `time` of a clip of `duration`:
    /// the blend-in ramp, the blend-out toward the end (unless looping) and a stop's blend-out,
    /// the smallest of the three.
    pub fn blend_weight(&self, duration: f32) -> f32 {
        let ramp = |done: f32, length: f32| match length > 0.0 {
            true => (done / length).clamp(0.0, 1.0),
            false => 1.0,
        };
        let blend_in = ramp(self.elapsed, self.blend_in);
        let blend_out = match self.looping {
            true => 1.0,
            false => ramp(duration - self.time, self.blend_out),
        };
        let stopped = match self.stop {
            Some(length) if length > 0.0 => 1.0 - ramp(self.stopping, length),
            Some(_) => 0.0,
            None => 1.0,
        };
        blend_in.min(blend_out).min(stopped)
    }
}

/// Checks a montage number: finite and not negative.
fn check_montage_number(name: &str, v: f32) -> Result<(), String> {
    match v.is_finite() && v >= 0.0 {
        true => Ok(()),
        false => Err(format!(
            "montage {name} must be finite and not negative, got {v}"
        )),
    }
}

/// Checks a montage blend in seconds: finite, not negative, at most [`MAX_BLEND`].
pub fn check_blend(name: &str, seconds: f32) -> Result<(), String> {
    check_montage_number(name, seconds)?;
    match seconds <= MAX_BLEND {
        true => Ok(()),
        false => Err(format!(
            "montage {name} is {seconds} s; blends are at most {MAX_BLEND} s"
        )),
    }
}

/// An entity's offset from the bone it follows (an Unreal socket's relative transform).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(default)]
#[serde(deny_unknown_fields)]
pub struct BoneOffset {
    /// Translation in the bone's space, metres.
    pub translation: Vec3,
    /// Rotation in the bone's space.
    pub rotation: Quat,
    /// Scale.
    pub scale: Vec3,
}

impl Default for BoneOffset {
    fn default() -> Self {
        Self {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }
}

impl BoneOffset {
    /// Whether every part is finite and the rotation non-zero.
    pub fn is_valid(&self) -> bool {
        self.translation.is_finite()
            && self.scale.is_finite()
            && self.rotation.is_finite()
            && self.rotation.length_squared() > 0.0
    }
}

/// Follows bone `bone` of a posed character: its `Transform` becomes the bone's transform (times
/// `offset`) every tick. The character is `target` (Godot's external skeleton, Unreal's parent
/// component), else this entity's `Parent`; with a `target` that isn't the parent, the transform
/// is expressed in the parent's space.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Animation")]
#[serde(deny_unknown_fields)]
pub struct BoneAttachment {
    /// The bone's name (a joint of the character's skeleton).
    pub bone: String,
    /// The offset from the bone.
    #[serde(default, skip_serializing_if = "is_identity")]
    pub offset: BoneOffset,
    /// The posed character, when it isn't the parent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<EntityId>,
}

fn is_identity(offset: &BoneOffset) -> bool {
    *offset == BoneOffset::default()
}

impl BoneAttachment {
    /// Follows `bone` of the parent with no offset.
    pub fn new(bone: impl Into<String>) -> Self {
        Self {
            bone: bone.into(),
            offset: BoneOffset::default(),
            target: None,
        }
    }

    /// Checks the bone name and the offset.
    pub fn check(&self) -> Result<(), String> {
        if self.bone.trim().is_empty() {
            return Err("a bone attachment needs a bone name".into());
        }
        match self.offset.is_valid() {
            true => Ok(()),
            false => Err(format!(
                "bone attachment offset {:?} must be finite with a non-zero rotation",
                self.offset
            )),
        }
    }
}

/// Raised on a skinned entity when its playback crosses a clip event; delivered next tick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(signal, category = "Animation")]
#[serde(deny_unknown_fields)]
pub struct AnimEvent {
    /// The event's name.
    pub name: String,
    /// The clip it belongs to.
    pub clip: AssetRef,
    /// The graph's clip node that played it (none for an `AnimPlayer`).
    pub node: Option<String>,
    /// The event's time in the clip, in seconds.
    pub time: f32,
    /// The clip's share of the pose when it fired (1 for an `AnimPlayer`).
    pub weight: f32,
}

/// Raised on an entity when its `AnimPlayer`'s clip that doesn't loop reaches its end (Godot's
/// `animation_finished`); delivered next tick. A queued clip starts at once.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(signal, category = "Animation")]
#[serde(deny_unknown_fields)]
pub struct AnimFinished {
    /// The clip that ended.
    pub clip: AssetRef,
}

/// Raised on an entity when its montage has blended out and was removed (Unreal's
/// `OnMontageEnded`); delivered next tick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(signal, category = "Animation")]
#[serde(deny_unknown_fields)]
pub struct MontageEnded {
    /// The montage's clip.
    pub clip: AssetRef,
    /// Its slot.
    pub slot: String,
    /// It was stopped before its end (`bInterrupted`).
    pub interrupted: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip() -> AssetRef {
        "builtin:clip/test".parse().unwrap()
    }

    #[test]
    fn montage_weight_ramps_in_out_and_on_stop() {
        let mut m = AnimMontage::new(clip()).blends(0.2, 0.4);
        assert_eq!(m.blend_weight(2.0), 0.0);
        m.elapsed = 0.1;
        m.time = 0.1;
        assert!((m.blend_weight(2.0) - 0.5).abs() < 1e-6);
        m.elapsed = 1.0;
        m.time = 1.8;
        assert!((m.blend_weight(2.0) - 0.5).abs() < 1e-6);
        m.time = 1.0;
        m.stop = Some(0.5);
        m.stopping = 0.25;
        assert!((m.blend_weight(2.0) - 0.5).abs() < 1e-6);
        m.stop = Some(0.0);
        assert_eq!(m.blend_weight(2.0), 0.0);
    }

    #[test]
    fn montage_check_refuses_bad_numbers() {
        assert!(AnimMontage::new(clip()).check().is_ok());
        assert!(AnimMontage::new(clip()).rate(-1.0).check().is_err());
        assert!(
            AnimMontage::new(clip())
                .blends(f32::NAN, 0.0)
                .check()
                .is_err()
        );
        assert!(AnimMontage::new(clip()).blends(0.0, 61.0).check().is_err());
    }

    #[test]
    fn attachment_check_needs_a_bone_and_a_sane_offset() {
        assert!(BoneAttachment::new("hand.R").check().is_ok());
        assert!(BoneAttachment::new(" ").check().is_err());
        let mut a = BoneAttachment::new("hand.R");
        a.offset.rotation = Quat::from_xyzw(0.0, 0.0, 0.0, 0.0);
        assert!(a.check().is_err());
    }

    #[test]
    fn clip_library_names_clips() {
        let lib = ClipLibrary {
            clips: [("attack".to_owned(), clip())].into(),
            lengths: [("attack".to_owned(), 0.5)].into(),
        };
        assert_eq!(lib.get("attack"), Some(&clip()));
        assert_eq!(
            (lib.length("attack"), lib.length("nope")),
            (Some(0.5), None)
        );
        assert_eq!(lib.name_of(&clip()), Some("attack"));
    }
}
