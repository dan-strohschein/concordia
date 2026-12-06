//! In-memory scene and prefab documents.

use std::collections::BTreeMap;

use concordia_core::id::{EntityId, PrefabId, SceneId};
use concordia_evolve_api::PluginId;
use concordia_reflect::DynReflect;
use serde::{Deserialize, Serialize};

/// The scene format version this engine reads and writes.
pub const FORMAT_VERSION: u32 = 1;

/// Scene identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneMeta {
    /// Stable scene id.
    pub id: SceneId,
    /// Display name.
    pub name: String,
}

/// One entity: its stable id and components by stable name.
#[derive(Debug, Clone)]
pub struct EntityDoc {
    /// Stable id.
    pub id: EntityId,
    /// Component values by stable name.
    pub components: BTreeMap<String, Box<dyn DynReflect>>,
    /// Components of known but missing plugins, kept read-only by stable name (ADR-0142).
    pub opaque: BTreeMap<String, OpaqueComponent>,
}

impl EntityDoc {
    /// An entity with `components` and no opaque components.
    pub fn new(id: EntityId, components: BTreeMap<String, Box<dyn DynReflect>>) -> Self {
        Self {
            id,
            components,
            opaque: BTreeMap::new(),
        }
    }
}

impl PartialEq for EntityDoc {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.opaque == other.opaque
            && self.components.len() == other.components.len()
            && self
                .components
                .iter()
                .zip(&other.components)
                .all(|((a, x), (b, y))| a == b && x.eq_dyn(y.as_ref()))
    }
}

/// A `.scene.ron` document.
#[derive(Debug, Clone, PartialEq)]
pub struct SceneDoc {
    /// Format version (always [`FORMAT_VERSION`] once read).
    pub format: u32,
    /// Stable scene id.
    pub id: SceneId,
    /// Display name.
    pub name: String,
    /// Entities (written sorted by id).
    pub entities: Vec<EntityDoc>,
}

impl SceneDoc {
    /// The scene's identity.
    pub fn meta(&self) -> SceneMeta {
        SceneMeta {
            id: self.id,
            name: self.name.clone(),
        }
    }
}

/// A `.prefab.ron` document.
#[derive(Debug, Clone, PartialEq)]
pub struct PrefabDoc {
    /// Format version.
    pub format: u32,
    /// Stable prefab id.
    pub id: PrefabId,
    /// Display name.
    pub name: String,
    /// The root entity (must be one of `entities`).
    pub root: EntityId,
    /// Entities (written sorted by id).
    pub entities: Vec<EntityDoc>,
}

/// A `.template.ron` document (M2 phase 2.0c): Terra traits with their parameters, and
/// component values, by stable name.
#[derive(Debug, Clone)]
pub struct TemplateDoc {
    /// Format version (always [`FORMAT_VERSION`] once read).
    pub format: u32,
    /// What the template is for.
    pub description: String,
    /// Trait parameters by trait name (any registered reflected type).
    pub traits: BTreeMap<String, Box<dyn DynReflect>>,
    /// Component values by component name.
    pub components: BTreeMap<String, Box<dyn DynReflect>>,
}

impl PartialEq for TemplateDoc {
    fn eq(&self, other: &Self) -> bool {
        let same = |a: &BTreeMap<String, Box<dyn DynReflect>>,
                    b: &BTreeMap<String, Box<dyn DynReflect>>| {
            a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|((k, x), (l, y))| k == l && x.eq_dyn(y.as_ref()))
        };
        self.format == other.format
            && self.description == other.description
            && same(&self.traits, &other.traits)
            && same(&self.components, &other.components)
    }
}

/// A component whose plugin is known to the project but not loaded (ADR-0142): kept as its
/// syntax, re-emitted byte for byte, never validated or changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "RawOpaque", into = "RawOpaque")]
pub struct OpaqueComponent {
    pub(crate) name: String,
    pub(crate) plugin: PluginId,
    pub(crate) value: OpaqueValue,
}

/// An opaque value: an owned mirror of the scene syntax, with the source field order and number
/// tokens kept verbatim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum OpaqueValue {
    /// A string.
    Str(String),
    /// A number token, verbatim (`1.0e-7`, `-0.0`).
    Num(String),
    /// A bare identifier: `true`, `None`, a unit variant.
    Ident(String),
    /// `Name(...)` or `(...)`: a struct, tuple, `Some(x)` or enum variant.
    Call {
        /// The name before `(`, if any.
        name: Option<String>,
        /// What is inside the parentheses.
        body: OpaqueBody,
    },
    /// `[a, b]`.
    List(Vec<OpaqueValue>),
    /// `{k: v}`, in source order.
    Map(Vec<(OpaqueValue, OpaqueValue)>),
}

/// The inside of an [`OpaqueValue::Call`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum OpaqueBody {
    /// `field: value` pairs, in source order.
    Fields(Vec<(String, OpaqueValue)>),
    /// Positional items.
    Items(Vec<OpaqueValue>),
}

/// The serialized form of an [`OpaqueComponent`], checked on the way in.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawOpaque {
    pub(crate) name: String,
    pub(crate) plugin: PluginId,
    pub(crate) value: OpaqueValue,
}

impl From<OpaqueComponent> for RawOpaque {
    fn from(c: OpaqueComponent) -> Self {
        Self {
            name: c.name,
            plugin: c.plugin,
            value: c.value,
        }
    }
}

impl TryFrom<RawOpaque> for OpaqueComponent {
    type Error = crate::SceneError;

    fn try_from(raw: RawOpaque) -> Result<Self, Self::Error> {
        Self::new(&raw.name, raw.plugin, raw.value)
    }
}
