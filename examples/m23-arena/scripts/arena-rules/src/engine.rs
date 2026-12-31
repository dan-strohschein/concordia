//! Engine types the rules read or raise, mirrored field for field.

use std::collections::BTreeMap;

use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use concordia_script_guest::EntityId;
use serde::{Deserialize, Serialize};

/// The engine's `CharacterMotion`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "CharacterMotion", default)]
pub struct CharacterMotion {
    /// Metres a second.
    pub velocity: Vec3,
}

/// The engine's `AnimGraphPlayer`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "AnimGraphPlayer", default)]
pub struct AnimGraphPlayer {
    /// The graph (an asset reference).
    pub graph: String,
    /// Float parameters.
    pub floats: BTreeMap<String, f32>,
    /// Int parameters.
    pub ints: BTreeMap<String, i32>,
    /// Bool parameters.
    pub bools: BTreeMap<String, bool>,
    /// Triggers fired this tick.
    pub triggers: Vec<String>,
    /// State machine travel requests.
    pub travel: BTreeMap<String, String>,
    /// State machine start requests.
    pub start: BTreeMap<String, String>,
    /// Each state machine's current state (engine-written).
    pub states: BTreeMap<String, String>,
    /// Custom clip timelines by clip node name.
    pub timelines: BTreeMap<String, ClipTimeline>,
}

/// The engine's `ClipTimeline`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ClipTimeline")]
pub struct ClipTimeline {
    /// Seconds into the clip where the window begins.
    pub start: f32,
    /// The window's length in seconds.
    pub length: f32,
    /// Wraps at the window's end.
    pub looping: bool,
}

/// The engine's `ai.ActStarted`: an actor asks for an action.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.ActStarted", default)]
pub struct ActStarted {
    /// Its number.
    pub act: u64,
    /// Its name.
    pub action: String,
    /// Whom it is aimed at.
    pub target: Option<EntityId>,
}

/// The engine's `ai.ActDone`: the rules' answer.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.ActDone", default)]
pub struct ActDone {
    /// Its number.
    pub act: u64,
    /// Whether it went well.
    pub success: bool,
}

/// The engine's `ai.ActAborted`: the actor dropped it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.ActAborted", default)]
pub struct ActAborted {
    /// Its number.
    pub act: u64,
    /// Its name.
    pub action: String,
}

/// The engine's `ai.Damaged`: `source` hurt this actor, so it notices them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Damaged")]
pub struct Damaged {
    /// Who.
    pub source: EntityId,
    /// How much.
    pub amount: f32,
}

/// The engine's `ai.BbValue`: a value an actor may know.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "BbValue")]
pub enum BbValue {
    /// Unset.
    #[default]
    None,
    /// `Bool`.
    Bool(bool),
    /// `Int`.
    Int(i64),
    /// `Float`.
    Float(f32),
    /// `Vec3`.
    Vec3([f32; 3]),
    /// `Entity`.
    Entity(EntityId),
    /// `Text`.
    Text(String),
}

/// The engine's `ai.Tell`: the game tells an actor something.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Tell", default)]
pub struct Tell {
    /// The key.
    pub key: String,
    /// Its new value.
    pub value: BbValue,
}
