//! Run-time input-map edits (M21 21.33), the Enhanced Input way: mapping contexts added and
//! removed by priority (`UEnhancedInputLocalPlayerSubsystem::AddMappingContext` /
//! `RemoveMappingContext`), per-action binding edits (Godot's `InputMap.add_action`,
//! `action_add_event`, `action_erase_event(s)`, `erase_action`, `load_from_project_settings`), and
//! the player's own bindings (`UEnhancedInputUserSettings` key remapping), which persist in
//! [`UserSettings::input_mappings`](crate::save::UserSettings::input_mappings).
//!
//! A script raises [`InputMapEdit`] on any entity; the input module applies it at the start of
//! the next tick, before sampling. Actions and bindings are the JSON of `concordia-input`'s
//! `ActionDef`, `Binding` and `InputMap` (the guest SDK doesn't link the input crate): a binding
//! is `{"Key": "Space"}`, `{"GamepadButton": "South"}`, `{"MouseButton": "Left"}`.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// One edit of the play world's input map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum InputMapOp {
    /// Adds or replaces an action of the project layer (`InputMap.add_action`).
    AddAction {
        /// Its name (`[a-z][a-z0-9_]*`).
        action: String,
        /// An `ActionDef` as JSON (`{"kind": "Button", "bindings": []}`).
        definition: serde_json::Value,
    },
    /// Removes an action from the project layer (`InputMap.erase_action`).
    RemoveAction(String),
    /// Adds a binding to an action (`InputMap.action_add_event`, Unreal's `MapKey`).
    AddBinding {
        /// The action.
        action: String,
        /// A `Binding` as JSON.
        binding: serde_json::Value,
    },
    /// Removes a binding from an action (`InputMap.action_erase_event`, `UnmapKey`).
    RemoveBinding {
        /// The action.
        action: String,
        /// A `Binding` as JSON.
        binding: serde_json::Value,
    },
    /// Removes every binding of an action (`InputMap.action_erase_events`).
    ClearBindings(String),
    /// Adds or replaces a mapping context: its actions replace same-named ones of lower layers
    /// (`AddMappingContext`).
    AddContext {
        /// Its name.
        context: String,
        /// Higher wins; the project layer is below every context.
        priority: i32,
        /// An `InputMap` as JSON (`{"actions": {…}}`).
        actions: serde_json::Value,
    },
    /// Removes a mapping context (`RemoveMappingContext`).
    RemoveContext(String),
    /// Sets the player's own bindings of an action, above every context (Unreal's player-mapped
    /// keys); an empty list drops them. Persist them with `UserSettings::input_mappings`.
    SetPlayerBindings {
        /// The action.
        action: String,
        /// `Binding`s as JSON.
        bindings: Vec<serde_json::Value>,
    },
    /// Back to the project's map: edits, contexts and player bindings dropped
    /// (`InputMap.load_from_project_settings`).
    Reset,
}

/// Raised by a script (on any entity) to edit the play world's input map; applied next tick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(signal, category = "Input")]
#[serde(deny_unknown_fields)]
pub struct InputMapEdit {
    /// The edit.
    pub op: InputMapOp,
}
