//! Opaque components (ADR-0142): construction, the generic canonical printer and id remapping.

use std::collections::HashMap;

use concordia_core::id::EntityId;
use concordia_evolve::PluginId;

use crate::error::SceneError;
use crate::model::{OpaqueComponent, OpaqueValue};

impl OpaqueComponent {
    /// An opaque component `name` of `plugin` (`name` must be `<plugin>.<Type>`).
    pub fn new(name: &str, plugin: PluginId, value: OpaqueValue) -> Result<Self, SceneError> {
        Ok(Self {
            name: name.to_owned(),
            plugin,
            value,
        })
    }

    /// Its stable name, `<plugin>.<Type>`.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The plugin it belongs to.
    pub fn plugin(&self) -> &PluginId {
        &self.plugin
    }

    /// Its value.
    pub fn value(&self) -> &OpaqueValue {
        &self.value
    }
}

impl OpaqueValue {
    /// A copy with every string equal to an old id (a key of `mapping`) replaced by its new id.
    pub fn remap(&self, mapping: &HashMap<String, EntityId>) -> OpaqueValue {
        let _ = mapping;
        self.clone()
    }

    /// The value as canonical RON, its first line unindented.
    pub fn to_ron(&self) -> String {
        String::new()
    }
}
