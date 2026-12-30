//! The replicated components a client writes itself: predicted ones, and interpolated ones while
//! they are on their way (M22 22.3c). Snapshots don't overwrite them and checkpoints don't compare them.

use std::collections::{BTreeMap, BTreeSet};

use concordia_core::id::EntityId;
use concordia_terra::World;

/// Which components of which entities this client keeps itself (a client world's resource).
#[derive(Debug, Clone, Default)]
pub struct LocalValues {
    kept: BTreeMap<EntityId, BTreeSet<&'static str>>,
    interpolated: BTreeMap<EntityId, &'static str>,
}

impl LocalValues {
    /// Keeps exactly `components` of `entity` (none: the server's values again).
    pub fn keep(&mut self, entity: EntityId, components: BTreeSet<&'static str>) {
        match components.is_empty() {
            true => self.kept.remove(&entity),
            false => self.kept.insert(entity, components),
        };
    }

    /// Whether this client keeps `entity`'s `component` itself.
    pub fn keeps(&self, entity: EntityId, component: &str) -> bool {
        self.kept
            .get(&entity)
            .is_some_and(|c| c.contains(component))
            || self.interpolated.get(&entity) == Some(&component)
    }

    /// Interpolation shows `entity`'s `component` now (none: it holds the server's value).
    pub(crate) fn interpolate(&mut self, entity: EntityId, component: Option<&'static str>) {
        match component {
            Some(component) => self.interpolated.insert(entity, component),
            None => self.interpolated.remove(&entity),
        };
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
