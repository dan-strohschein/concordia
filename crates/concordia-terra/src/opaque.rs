//! Opaque components (ADR-0142): a missing plugin's component values, kept beside the world.

use std::collections::BTreeMap;

use concordia_core::id::EntityId;
use serde_json::Value;

use crate::world::World;

/// A world resource: opaque component values by entity and component name (`concordia-scene`'s
/// `OpaqueComponent` as JSON). Absent until the first value is stored; hashed only when
/// non-empty, so worlds without plugins hash as before.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OpaqueTable(BTreeMap<EntityId, BTreeMap<String, Value>>);

impl OpaqueTable {
    /// The world's table, inserted empty if it has none.
    pub fn in_world(world: &mut World) -> &mut Self {
        if world.resource::<Self>().is_none() {
            world.insert_resource(Self::default());
        }
        world.resource_mut::<Self>().expect("inserted above")
    }

    /// The entity's opaque values by component name (`None`: it has none).
    pub fn of(&self, id: EntityId) -> Option<&BTreeMap<String, Value>> {
        self.0.get(&id)
    }

    /// One opaque value.
    pub fn get(&self, id: EntityId, component: &str) -> Option<&Value> {
        self.0.get(&id)?.get(component)
    }

    /// Stores `value` (`None`: removes it) and returns the previous value.
    pub fn set(&mut self, id: EntityId, component: &str, value: Option<Value>) -> Option<Value> {
        match value {
            Some(value) => self
                .0
                .entry(id)
                .or_default()
                .insert(component.to_owned(), value),
            None => {
                let entries = self.0.get_mut(&id)?;
                let old = entries.remove(component);
                if entries.is_empty() {
                    self.0.remove(&id);
                }
                old
            }
        }
    }

    /// Removes and returns every opaque value of the entity.
    pub fn take(&mut self, id: EntityId) -> BTreeMap<String, Value> {
        self.0.remove(&id).unwrap_or_default()
    }

    /// True when no entity has an opaque value.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Every value, by entity then name, sorted.
    pub fn iter(&self) -> impl Iterator<Item = (EntityId, &str, &Value)> {
        self.0
            .iter()
            .flat_map(|(id, m)| m.iter().map(move |(n, v)| (*id, n.as_str(), v)))
    }
}
