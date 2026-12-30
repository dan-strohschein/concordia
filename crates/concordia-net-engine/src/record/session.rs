//! The session entity and the join and leave signals raised on it, so gameplay (which spawns and
//! despawns pawns) sees joins and leaves the same way live and in a replay.

use concordia_core::id::{EntityId, Uuid, name_based};
use concordia_reflect::Reflect;
use concordia_terra::World;
use serde::{Deserialize, Serialize};

use super::NetInput;
use crate::NetEngineError;

/// Namespace of the session entity's name-based id.
const SESSION_NAMESPACE: Uuid = Uuid::from_u128(0x6e65_7473_6573_7369_6f6e_2d32_3265_2d01);

/// Marks the one session entity that join and leave signals are raised on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Reflect, Serialize, Deserialize)]
#[reflect(category = "Networking", default)]
pub struct NetSession;

/// Raised on the session entity when a player joins; delivered next tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(signal, category = "Networking")]
#[serde(deny_unknown_fields)]
pub struct NetPlayerJoined {
    /// The player's number.
    pub player: u16,
}

/// Raised on the session entity when a player leaves for good; delivered next tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Reflect, Serialize, Deserialize)]
#[reflect(signal, category = "Networking")]
#[serde(deny_unknown_fields)]
pub struct NetPlayerLeft {
    /// The player's number.
    pub player: u16,
}

/// The session entity (a fixed name-based id), spawned with `NetSession` the first time.
pub fn session_entity(world: &mut World) -> Result<EntityId, NetEngineError> {
    let id: EntityId = name_based(SESSION_NAMESPACE, b"concordia.net.session")
        .map_err(|e| NetEngineError::World(format!("the session entity's id: {e}")))?;
    if world.contains(id) {
        return Ok(id);
    }
    world
        .spawn_with_id(id)
        .and_then(|mut e| e.insert(NetSession).map(drop))
        .map_err(|e| NetEngineError::World(format!("spawning the session entity: {e}")))?;
    Ok(id)
}

/// Raises the gameplay signal for a join or leave on the session entity; RPCs raise nothing.
pub fn announce(world: &mut World, input: &NetInput) -> Result<(), NetEngineError> {
    match input {
        NetInput::Joined { player } => {
            let target = session_entity(world)?;
            world.signal(target, NetPlayerJoined { player: player.0 });
        }
        NetInput::Left { player } => {
            let target = session_entity(world)?;
            world.signal(target, NetPlayerLeft { player: player.0 });
        }
        NetInput::Rpc { .. } | NetInput::Predicted { .. } | NetInput::Viewed { .. } => {}
    }
    Ok(())
}
