//! 22.2c: roles and authority. Which systems run on which role (Terra's role tags), the check
//! that a tag doesn't contradict a system's access, and ownership of entities.

use concordia_net::session::PlayerId;
use concordia_terra::World;

use crate::{NetEngineError, NetRole};

/// Errors if a client-only system writes a replicated (server-authoritative) component.
pub fn check_role_tags(_role: NetRole, _world: &World) -> Result<(), NetEngineError> {
    todo!("22.2c")
}

/// True if `player` owns the entity (`NetOwner`), so its input and server RPCs may act on it.
pub fn owns(_world: &World, _player: PlayerId, _entity: concordia_core::id::EntityId) -> bool {
    todo!("22.2c")
}
