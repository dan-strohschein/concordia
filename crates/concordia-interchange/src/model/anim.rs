//! Skeletons, clips, animation graphs and rigs (M5 5.5).

use std::collections::BTreeMap;

use concordia_assets::{AnimGraph, EulerOrder};
use concordia_reflect::Reflect;
use concordia_rig::format::Rig;
use serde::{Deserialize, Serialize};

use super::coords::IxTrs;
use super::document::IxMeshRef;
use super::light::IxLightUnit;
use crate::id::IxId;

/// A skeleton.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxSkeleton {
    /// Source-stable id.
    pub id: IxId,
    /// Display name.
    pub name: String,
    /// The skin it comes from, if it lives in a model.
    #[serde(default)]
    pub source: Option<IxMeshRef>,
    /// Bone names, parents first.
    #[serde(default)]
    pub bones: Vec<String>,
    /// Each bone's parent and rest, in `bones` order (empty: not given; since 1.12).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rests: Vec<IxBoneRest>,
    /// Each bone's saved pose relative to its parent, in `bones` order, shown until a player
    /// drives the bones (empty: at rest; since 1.66).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pose: Vec<IxTrs>,
}

/// A bone's parent and rest transform relative to it (since 1.12).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxBoneRest {
    /// The parent's index in `bones` (none: a root).
    #[serde(default)]
    pub parent: Option<u32>,
    /// The rest transform.
    pub transform: IxTrs,
}

/// One joint of a skin held as data: the bone it follows and its inverse bind (since 1.12).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxSkinBind {
    /// The bone's name in the skeleton.
    pub bone: String,
    /// Mesh space → bone space at bind time, column-major (none: the bone's rest, inverted).
    #[serde(default)]
    pub inverse_bind: Option<[f64; 16]>,
}

/// An animation clip.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxAnimation {
    /// Source-stable id.
    pub id: IxId,
    /// Display name.
    pub name: String,
    /// The clip inside a model or clip asset.
    #[serde(default)]
    pub source: Option<IxMeshRef>,
    /// Length in seconds.
    #[serde(default)]
    pub duration_s: f64,
    /// Loops.
    #[serde(default)]
    pub looping: bool,
    /// Sampled bone tracks of a clip that lives outside a model, written as `.clip.ron` (since 1.4).
    #[serde(default)]
    pub sampled: Option<IxSampledClip>,
}

/// Bone tracks sampled at a fixed rate (each track `frames + 1` samples, or empty).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxSampledClip {
    /// Samples per second (≥ 1).
    pub rate: u32,
    /// Length in frames (`frames / rate` seconds).
    pub frames: u32,
    /// Tracks by bone name.
    #[serde(default)]
    pub bones: BTreeMap<String, IxBoneSamples>,
    /// Keyed properties of nodes under the animator's root (since 1.17).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub properties: Vec<IxPropertyTrack>,
    /// Bones at their source keys, not sampled (since 1.60); a bone is here or in `bones`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub keyed: BTreeMap<String, IxKeyedBone>,
}

/// One bone at its source keys: a value per key of each part, and each part's times (since 1.60).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct IxKeyedBone {
    /// The key values, part by part (an empty part is left at rest).
    pub values: IxBoneSamples,
    /// The translation keys' times.
    pub translation: IxPartKeys,
    /// The rotation keys' times.
    pub rotation: IxPartKeys,
    /// The scale keys' times.
    pub scale: IxPartKeys,
}

/// One bone part's key times in seconds (strictly increasing) and whether it steps (since 1.60).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct IxPartKeys {
    /// Key times in seconds.
    pub times: Vec<f64>,
    /// Holds each key until the next; otherwise linear (slerp for rotations).
    pub step: bool,
}

/// Keys on one property of a node, by time (since 1.17).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxPropertyTrack {
    /// The node, by names from the animator's root node (`/`-separated, `..` up; empty: the
    /// root).
    #[serde(default)]
    pub node: String,
    /// What it keys.
    pub property: IxAnimProperty,
    /// The one element of a vector property it keys (0 is x), if not all of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element: Option<u8>,
    /// How values between keys are found.
    pub interpolation: IxTrackInterpolation,
    /// The numbers are angles interpolated the short way round.
    #[serde(default)]
    pub angle: bool,
    /// Keys at strictly increasing times (they may lie outside the clip, to shape a loop).
    pub keys: Vec<IxPropertyKey>,
}

/// A node property a track keys, in interchange units.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum IxAnimProperty {
    /// The local position (metres; 3 numbers).
    Translation,
    /// The local rotation (a quaternion `x, y, z, w`).
    Rotation,
    /// The local scale (3 numbers).
    Scale,
    /// The local rotation as Euler angles in degrees (3 numbers) applied in `order`.
    EulerRotation(EulerOrder),
    /// Whether the node and its subtree are drawn (bool).
    Visible,
    /// A light's intensity in `unit` (1 number).
    LightIntensity {
        /// The light's type.
        light: IxLightType,
        /// The intensity's unit.
        unit: IxLightUnit,
    },
    /// A light's linear colour (3 numbers).
    LightColor {
        /// The light's type.
        light: IxLightType,
    },
    /// Whether a particle system emits (bool).
    Emitting,
    /// One of the node's per-instance material parameters (`MaterialParams`; `width` numbers,
    /// linear; since 1.20).
    MaterialParameter {
        /// The parameter's name (the material's `instance.*` node).
        name: String,
        /// Its width: 1 (float) to 4 (colour).
        width: u8,
    },
}

/// A light's type, for a track on one of its properties.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum IxLightType {
    /// A sun.
    Directional,
    /// A point light.
    Point,
    /// A spot light.
    Spot,
}

/// How a property track's values between keys are found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum IxTrackInterpolation {
    /// Hold each key's value until the next.
    Nearest,
    /// Straight lines (slerp for quaternions).
    Linear,
    /// Cubic Hermite with each key's `tangents`.
    Cubic,
}

/// One key of a property track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxPropertyKey {
    /// Seconds from the clip's start.
    pub time: f64,
    /// The value.
    pub value: IxPropertyValue,
    /// Each number's slope at the key, per second (cubic tracks; empty: smooth automatic).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tangents: Vec<f64>,
}

/// A property key's value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum IxPropertyValue {
    /// Numbers (a scalar is one).
    Numbers(Vec<f64>),
    /// A bool.
    Bool(bool),
}

/// One bone's sampled local transform; an empty list leaves that part at rest.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct IxBoneSamples {
    /// Translations, one per frame.
    pub translation: Vec<[f64; 3]>,
    /// Rotations (`x, y, z, w`), one per frame.
    pub rotation: Vec<[f64; 4]>,
    /// Scales, one per frame.
    pub scale: Vec<[f64; 3]>,
}

/// The `kind` of the built-in references an [`IxAnimGraph`] uses for its clips.
pub const ANIMATION_REF_KIND: &str = "animation";

/// An animation graph in the engine's `.animgraph.ron` model (since 1.4); its clip references are
/// `builtin:animation/<n>`, the n-th of `animations`, resolved when lowered.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxAnimGraph {
    /// Source-stable id.
    pub id: IxId,
    /// Display name (the written file's stem).
    pub name: String,
    /// The graph.
    pub graph: AnimGraph,
    /// The clips its references name, by index.
    #[serde(default)]
    pub animations: Vec<IxId>,
}

/// A procedural rig in the engine's `.rig.ron` model (since 1.4), bound to a model's skin.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxRig {
    /// Source-stable id.
    pub id: IxId,
    /// Display name (the written file's stem).
    pub name: String,
    /// The skin it binds to (a model's `skin/<n>`); replaces the rig's `skeleton` when lowered.
    pub skin: IxMeshRef,
    /// The rig.
    pub rig: Rig,
}

/// A node's animation player or controller.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxAnimatorRef {
    /// The controller.
    #[serde(default)]
    pub controller: Option<IxId>,
    /// The skeleton it drives (the `IxSkeleton` skinned meshes name).
    #[serde(default)]
    pub skeleton: Option<IxId>,
    /// The clip it plays from the start, without a controller (since 1.12).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clip: Option<IxId>,
    /// Playback rate (since 1.12).
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub speed: f64,
    /// The clips scripts can play by name (Godot's player libraries; since 1.33).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub clips: BTreeMap<String, IxId>,
}

fn one() -> f64 {
    1.0
}

fn is_one(v: &f64) -> bool {
    *v == 1.0
}

impl IxAnimatorRef {
    /// Drives `skeleton` with `controller`, at normal speed and with no clip of its own.
    pub fn new(controller: Option<IxId>, skeleton: Option<IxId>) -> Self {
        Self {
            controller,
            skeleton,
            clip: None,
            speed: one(),
            clips: BTreeMap::new(),
        }
    }
}

/// An animation state machine with parameters and layers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxAnimController {
    /// Source-stable id.
    pub id: IxId,
    /// Display name.
    pub name: String,
    /// Parameters.
    #[serde(default)]
    pub parameters: Vec<IxAnimParameter>,
    /// Layers, each with its machine.
    #[serde(default)]
    pub layers: Vec<IxAnimLayer>,
}

/// A controller parameter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxAnimParameter {
    /// Name.
    pub name: String,
    /// Type.
    pub kind: IxAnimParameterKind,
    /// Default value (booleans and triggers: 0 or 1).
    #[serde(default)]
    pub default: f64,
}

/// A parameter's type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum IxAnimParameterKind {
    /// Float.
    Float,
    /// Integer.
    Int,
    /// Boolean.
    Bool,
    /// A trigger reset after use.
    Trigger,
}

/// A controller layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxAnimLayer {
    /// Name.
    pub name: String,
    /// Weight 0..1.
    #[serde(default)]
    pub weight: f64,
    /// States.
    #[serde(default)]
    pub states: Vec<IxAnimState>,
    /// Transitions.
    #[serde(default)]
    pub transitions: Vec<IxAnimTransition>,
    /// The state it starts in.
    #[serde(default)]
    pub default_state: Option<IxId>,
}

/// A state and what it plays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxAnimState {
    /// Source-stable id.
    pub id: IxId,
    /// Name.
    pub name: String,
    /// What it plays.
    pub motion: IxMotion,
}

/// What a state plays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum IxMotion {
    /// Nothing.
    None,
    /// One clip.
    Clip {
        /// The clip.
        animation: IxId,
    },
    /// Clips blended along one parameter.
    Blend1d {
        /// The parameter.
        parameter: String,
        /// Clips at thresholds.
        children: Vec<IxBlendChild>,
    },
    /// Clips blended over two parameters.
    Blend2d {
        /// The X parameter.
        parameter_x: String,
        /// The Y parameter.
        parameter_y: String,
        /// Clips at positions.
        children: Vec<IxBlendChild>,
    },
}

/// A blend child: a clip at a position (1D uses `position[0]`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxBlendChild {
    /// The clip.
    pub animation: IxId,
    /// Where it sits.
    pub position: [f64; 2],
}

/// A transition between states.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxAnimTransition {
    /// From (none: any state).
    #[serde(default)]
    pub from: Option<IxId>,
    /// To.
    pub to: IxId,
    /// All must hold.
    #[serde(default)]
    pub conditions: Vec<IxAnimCondition>,
    /// Normalized exit time, if it waits for one.
    #[serde(default)]
    pub exit_time: Option<f64>,
    /// Cross-fade seconds.
    #[serde(default)]
    pub duration_s: f64,
}

/// A transition condition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxAnimCondition {
    /// The parameter.
    pub parameter: String,
    /// The comparison.
    pub op: IxCompare,
    /// The value compared against.
    #[serde(default)]
    pub threshold: f64,
}

/// A comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum IxCompare {
    /// Greater than.
    Greater,
    /// Less than.
    Less,
    /// Equal.
    Equal,
    /// Not equal.
    NotEqual,
    /// True (booleans, triggers).
    If,
    /// False.
    IfNot,
}
