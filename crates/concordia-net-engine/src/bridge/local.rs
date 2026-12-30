//! The replicated components a client writes itself: predicted ones now, interpolated ones later
//! (M22 22.3c). Snapshots don't overwrite them and checkpoints don't compare them.

use std::collections::{BTreeMap, BTreeSet};

use concordia_core::id::EntityId;
use concordia_terra::World;

/// Which components of which entities this client keeps itself (a client world's resource).
#[derive(Debug, Clone, Default)]
pub struct LocalValues(BTreeMap<EntityId, BTreeSet<&'static str>>);

impl LocalValues {
    /// Keeps exactly `components` of `entity` (none: the server's values again).
    pub fn keep(&mut self, entity: EntityId, components: BTreeSet<&'static str>) {
        match components.is_empty() {
            true => self.0.remove(&entity),
            false => self.0.insert(entity, components),
        };
    }

    /// Whether this client keeps `entity`'s `component` itself.
    pub fn keeps(&self, entity: EntityId, component: &str) -> bool {
        self.0.get(&entity).is_some_and(|c| c.contains(component))
    }

    /// The world's, added when missing.
    pub fn of(world: &mut World) -> Option<&mut Self> {
        if world.resource::<Self>().is_none() {
            world.insert_resource(Self::default());
        }
        world.resource_mut::<Self>()
    }
}

/// Whether `world` keeps `entity`'s `component` itself.
pub(crate) fn kept_here(world: &World, entity: EntityId, component: &str) -> bool {
    world
        .resource::<LocalValues>()
        .is_some_and(|l| l.keeps(entity, component))
}
