//! Source-stable ids and the deterministic engine ids derived from them (ADR-0121).

use concordia_core::id::{IdError, TypedId, Uuid, name_based};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// A source-stable id, e.g. `godot:uid://b2x/Level.tscn:Door` or
/// `unreal:/Game/Maps/Courtyard.Courtyard:PersistentLevel.BP_Door_2`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Reflect)]
#[serde(transparent)]
pub struct IxId(pub String);

impl IxId {
    /// An id from text.
    pub fn new(id: impl Into<String>) -> Self {
        Self(id.into())
    }

    /// The text.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Why the id is unusable, if it is: empty, or with control characters.
    pub fn problem(&self) -> Option<&'static str> {
        if self.0.is_empty() {
            Some("is empty")
        } else if self.0.chars().any(char::is_control) {
            Some("contains control characters")
        } else {
            None
        }
    }
}

impl std::fmt::Display for IxId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// The namespace an import derives its ids in: the same source in the same namespace always
/// gets the same ids, and another namespace gets different ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ImportNamespace(Uuid);

/// The root every project import namespace is derived from (a fixed UUIDv5 of a URL we own).
const IMPORT_ROOT: Uuid = Uuid::from_u128(0x7d1b_6a1e_5c2f_5e0a_9c4e_2b1f_8a3d_6e51);

impl ImportNamespace {
    /// A namespace from a UUID (e.g. a project's configured one).
    pub fn from_uuid(uuid: Uuid) -> Self {
        Self(uuid)
    }

    /// The default namespace of an import into `dest` (a project-relative folder), so two
    /// imports into different folders never share ids.
    pub fn for_destination(dest: &str) -> Self {
        Self(Uuid::new_v5(&IMPORT_ROOT, dest.as_bytes()))
    }

    /// The UUID.
    pub fn as_uuid(&self) -> Uuid {
        self.0
    }

    /// The engine id of source object `id` of kind `kind` (`entity`, `scene`, `asset`, ...).
    pub fn derive<I: TypedId>(&self, kind: &str, id: &str) -> Result<I, IdError> {
        name_based(self.0, format!("{kind}:{id}").as_bytes())
    }
}
