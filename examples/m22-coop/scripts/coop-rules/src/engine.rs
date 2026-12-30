//! Engine types the rules read or write, mirrored field for field.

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

/// The engine's `Follow`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "Follow", default)]
pub struct Follow {
    /// Whom.
    pub target: Option<EntityId>,
    /// From where.
    pub offset: Vec3,
}

/// The engine's `NetOwner`: whose an entity is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "NetOwner")]
pub struct NetOwner {
    /// The player's number, from 0.
    pub player: u16,
}

/// The engine's `Predicted`: on a client, only its own character has it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "Predicted", default)]
pub struct Predicted;

/// The engine's `NetPlayerJoined`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "NetPlayerJoined")]
pub struct NetPlayerJoined {
    /// Who.
    pub player: u16,
}

/// The engine's `NetPlayerLeft`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "NetPlayerLeft")]
pub struct NetPlayerLeft {
    /// Who.
    pub player: u16,
}

/// The engine's `ConnectionState`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ConnectionState")]
pub enum ConnectionState {
    /// Not in the game yet.
    #[default]
    Connecting,
    /// In the game.
    Joined,
    /// The server said no.
    Refused,
    /// The connection ended.
    Lost,
}

/// The engine's `NetConnection`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "NetConnection", default)]
pub struct NetConnection {
    /// How it stands.
    pub state: ConnectionState,
    /// This client's player number.
    pub player: Option<u16>,
}
