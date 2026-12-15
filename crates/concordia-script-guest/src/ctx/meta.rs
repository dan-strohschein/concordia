//! Node metadata from scripts (M21 21.50, ADR-0485): Godot's `get_meta` / `has_meta` /
//! `set_meta` / `remove_meta` on an entity's `NodeMeta` (Unreal's `UAssetUserData` and
//! instance-editable variables). Reading another entity's metadata is a declared
//! `looks_up::<NodeMeta>()`; a processor reading its own rows can `reads::<NodeMeta>()`.

use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use concordia_script_protocol::Target;
use concordia_script_protocol::meta::{NodeMeta, check_name};
use serde_json::{Value, json};

use super::RunCtx;

impl RunCtx<'_> {
    /// `id`'s metadata, or `None` when it has none (a declared `looks_up::<NodeMeta>()`).
    pub fn meta_of(&self, id: EntityId) -> Result<Option<NodeMeta>, String> {
        self.find_component::<NodeMeta>(id)
    }

    /// Value `name` of `id`'s metadata (`get_meta`), or `None`.
    pub fn get_meta(&self, id: EntityId, name: &str) -> Result<Option<Value>, String> {
        Ok(self.meta_of(id)?.and_then(|m| m.get(name).cloned()))
    }

    /// Whether `id` has metadata value `name` (`has_meta`).
    pub fn has_meta(&self, id: EntityId, name: &str) -> Result<bool, String> {
        Ok(self.meta_of(id)?.is_some_and(|m| m.has(name)))
    }

    /// Sets metadata value `name` of `target` (`set_meta`; a `null` value removes it, as Godot
    /// does). The entity gets a `NodeMeta` if it has none; applies at the end of the phase.
    pub fn set_meta(
        &mut self,
        target: impl Into<Target>,
        name: &str,
        value: Value,
    ) -> Result<(), String> {
        check_name(name)?;
        let target = target.into();
        let component = NodeMeta::type_info().name;
        // A merge patch merges objects, so the old value goes first.
        self.patch(target, component, &json!({ name: null }))?;
        match value {
            Value::Null => Ok(()),
            value => self.patch(target, component, &json!({ name: value })),
        }
    }

    /// Removes metadata value `name` of `target` (`remove_meta`).
    pub fn remove_meta(&mut self, target: impl Into<Target>, name: &str) -> Result<(), String> {
        self.set_meta(target, name, Value::Null)
    }
}
