//! Where entities spawned in play came from, so a network client can spawn the same ones.

use std::collections::BTreeMap;

use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use concordia_terra::World;
use serde::{Deserialize, Serialize};

use crate::builtin::Transform;

/// What an entity was spawned from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum SpawnOrigin {
    /// One entity of a prefab instance.
    Prefab(PrefabPart),
    /// A template, by name.
    Template(String),
}

/// One entity of a prefab instance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PrefabPart {
    /// The prefab's reference, as spawned (see `PrefabSource`).
    pub prefab: String,
    /// The instance: its root entity's id in the world that spawned it.
    pub instance: EntityId,
    /// The entity's id in the prefab document.
    pub node: EntityId,
    /// Where the instance was placed (none: the prefab's own transform).
    pub at: Option<Transform>,
}

/// The origins of entities spawned in play. A world resource, never hashed; only a world that has
/// it (a network server's) records origins.
#[derive(Debug, Clone, Default)]
pub struct SpawnOrigins(BTreeMap<EntityId, SpawnOrigin>);

impl SpawnOrigins {
    /// Starts recording in `world`; keeps what is already recorded.
    pub fn record_in(world: &mut World) {
        if world.resource::<Self>().is_none() {
            world.insert_resource(Self::default());
        }
    }

    /// Notes `id`'s origin, if `world` records origins.
    pub fn note(world: &mut World, id: EntityId, origin: impl FnOnce() -> SpawnOrigin) {
        if let Some(origins) = world.resource_mut::<Self>() {
            origins.0.insert(id, origin());
        }
    }

    /// Where `id` came from, if recorded.
    pub fn get(&self, id: EntityId) -> Option<&SpawnOrigin> {
        self.0.get(&id)
    }

    /// Forgets entities `world` no longer has.
    pub fn forget_dead(world: &mut World) {
        world.resource_scope(|world, origins: &mut Self| {
            origins.0.retain(|id, _| world.contains(*id));
        });
    }
}
