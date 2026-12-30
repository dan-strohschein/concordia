//! Engine types the rules read or raise, mirrored field for field.

use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use concordia_script_guest::EntityId;
use serde::{Deserialize, Serialize};

/// The engine's `CharacterMotion`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "CharacterMotion", default)]
pub struct CharacterMotion {
    /// Meters per second.
    pub velocity: Vec3,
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

/// The engine's `ai.Noise`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Noise", default)]
pub struct Noise {
    /// Where.
    pub position: [f32; 3],
    /// How far it carries.
    pub radius: f32,
    /// How loud at its source (0 to 1).
    pub loudness: f32,
}

/// The engine's `ai.Called`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Called", default)]
pub struct Called {
    /// What about.
    pub topic: String,
    /// Where from (none: the caller's place).
    pub position: Option<[f32; 3]>,
    /// Whom it is about.
    pub about: Option<EntityId>,
    /// Where the caller believes that is.
    pub about_position: Option<[f32; 3]>,
    /// Metres it carries.
    pub range: f32,
    /// Who called first, when it is passed on.
    pub origin: Option<EntityId>,
    /// The tick it was first called, when it is passed on.
    pub raised: u64,
}
