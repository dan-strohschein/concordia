//! Edit operations: serializable data (never closures), with component values as JSON.

use std::collections::BTreeMap;

use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// One change to an edit world.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum EditOp {
    /// Create an entity with the given id and components.
    Spawn {
        /// The new entity's id.
        id: EntityId,
        /// Component values by stable name.
        components: BTreeMap<String, Value>,
    },
    /// Remove an entity and all its components.
    Despawn {
        /// The entity.
        id: EntityId,
    },
    /// Insert or replace one component.
    SetComponent {
        /// The entity.
        id: EntityId,
        /// Component stable name.
        component: String,
        /// The new value.
        value: Value,
    },
    /// Remove one component (it must be present).
    RemoveComponent {
        /// The entity.
        id: EntityId,
        /// Component stable name.
        component: String,
    },
    /// Move a script (dynamic) component type to a new version: the registry takes the new
    /// description and every stored value is converted through reflect `migrate`. Undo restores
    /// the previous version and the exact previous values.
    MigrateType {
        /// Component stable name.
        component: String,
        /// The new version's `TypeDesc`, as JSON.
        to: Value,
    },
    /// Replace a project text file (M4 4.10c): `before` must match what it holds now (`None`:
    /// absent); `after` is the new text (`None`: delete it). Full texts, so undo is byte-exact.
    Document {
        /// Project-relative path (`/`-separated, inside the project).
        path: String,
        /// The text it holds now.
        before: Option<String>,
        /// The text it will hold.
        after: Option<String>,
    },
    /// Replace a project file's bytes (M5 5.1: copied binary assets): `before` and `after` are
    /// content hashes (`bytes_hash`, `None`: absent) and the bytes live in the documents' blob
    /// store, so the journal stays small. Undo is byte-exact while the blobs are kept.
    File {
        /// Project-relative path (`/`-separated, inside the project).
        path: String,
        /// Hash of the bytes it holds now.
        before: Option<String>,
        /// Hash of the bytes it will hold (stored with `Documents::put_blob` first).
        after: Option<String>,
    },
    /// Store (`Some`) or clear (`None`) a component kept opaque because its plugin is missing
    /// (ADR-0142): `value` is `concordia-scene`'s `OpaqueComponent` as JSON.
    Opaque {
        /// The entity (it must exist).
        id: EntityId,
        /// Component stable name (never a registered component).
        component: String,
        /// The value to keep (`None`: none).
        value: Option<Value>,
    },
}

impl EditOp {
    /// The project file the op writes, if any.
    pub fn document_path(&self) -> Option<&str> {
        match self {
            Self::Document { path, .. } | Self::File { path, .. } => Some(path),
            _ => None,
        }
    }

    /// The entity the op touches (`None` for a type migration, which touches every entity with
    /// the component).
    pub fn entity(&self) -> Option<EntityId> {
        match self {
            Self::Spawn { id, .. }
            | Self::Despawn { id }
            | Self::SetComponent { id, .. }
            | Self::RemoveComponent { id, .. }
            | Self::Opaque { id, .. } => Some(*id),
            Self::MigrateType { .. } | Self::Document { .. } | Self::File { .. } => None,
        }
    }

    /// Label for an implicit single-op transaction.
    pub fn default_label(&self) -> &'static str {
        match self {
            Self::Spawn { .. } => "spawn",
            Self::Despawn { .. } => "despawn",
            Self::SetComponent { .. } => "set_component",
            Self::RemoveComponent { .. } => "remove_component",
            Self::MigrateType { .. } => "migrate_type",
            Self::Document { .. } => "document",
            Self::File { .. } => "file",
            Self::Opaque { .. } => "opaque",
        }
    }
}

/// An op as applied, with the ops that undo it (computed at apply time).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppliedOp {
    /// The op.
    pub op: EditOp,
    /// Applying these in order reverts `op`.
    pub inverse: Vec<EditOp>,
    /// Who made `op`, when not the transaction's author (a plugin editing inside the caller's
    /// open transaction, ADR-0141); `None`: the author.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<crate::actor::Actor>,
}
