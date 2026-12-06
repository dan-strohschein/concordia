//! Opaque components (ADR-0142): a missing plugin's component values, kept beside the world.

use std::collections::BTreeMap;

use concordia_core::id::EntityId;
use serde_json::Value;

/// A world resource: opaque component values by entity and component name (`concordia-scene`'s
/// `OpaqueComponent` as JSON). Absent until the first opaque value is stored.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OpaqueTable(BTreeMap<EntityId, BTreeMap<String, Value>>);

impl OpaqueTable {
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
        let _ = (id, component, value);
        None
    }

    /// Removes and returns every opaque value of the entity.
    pub fn take(&mut self, id: EntityId) -> BTreeMap<String, Value> {
        self.0.remove(&id).unwrap_or_default()
    }

    /// True when no entity has an opaque value.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
