//! 22.2c: roles and authority. Which systems run on which role (Terra's role tags), the check
//! that a tag doesn't contradict a system's access, and ownership of entities.

use concordia_core::id::EntityId;
use concordia_net::session::PlayerId;
use concordia_terra::{NetRunRole, NetSide, Schedule, World};

use crate::bridge::PropertyTable;
use crate::{NetEngineError, NetOwner, NetRole};

/// The Terra run role for a `[net]` role.
pub fn run_role(role: NetRole) -> NetRunRole {
    match role {
        NetRole::Standalone => NetRunRole::Standalone,
        NetRole::Server => NetRunRole::Server,
        NetRole::Client => NetRunRole::Client,
    }
}

/// Errors if a client-only processor writes a component with replicated (server-authoritative)
/// fields, naming both (`Transform` aside: a client moves what isn't networked). A predicted
/// processor may write them: the prediction pass puts back what the server had (ADR-0462).
pub fn check_role_tags(schedule: &Schedule, table: &PropertyTable) -> Result<(), NetEngineError> {
    let replicated: Vec<&str> = table.enrolling_names().collect();
    for node in schedule.side_access() {
        if node.side != NetSide::Client {
            continue;
        }
        if let Some(component) = node.writes.iter().find(|c| replicated.contains(c)) {
            return Err(NetEngineError::Roles(format!(
                "client-only processor {} writes {component}, which has replicated fields the \
                 server owns; make the processor server-only or both, or stop writing it",
                node.name
            )));
        }
    }
    Ok(())
}

/// True if `player` owns the entity (`NetOwner`), so its input and server RPCs may act on it.
pub fn owns(world: &World, player: PlayerId, entity: EntityId) -> bool {
    owner(world, entity) == Some(player)
}

/// The player owning `entity`, if it has a `NetOwner`.
pub fn owner(world: &World, entity: EntityId) -> Option<PlayerId> {
    world
        .get::<NetOwner>(entity)
        .map(|owner| PlayerId(owner.player))
}
