//! Scripts (translation units) and behaviour traces.

use std::collections::BTreeMap;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::id::IxId;

/// A script attached to a node or project; each is a translation unit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxScriptRef {
    /// The translation unit's id.
    pub unit_id: String,
    /// The source language.
    pub language: IxScriptLanguage,
    /// Path relative to the source root.
    pub source_path: String,
    /// Exported field values set on this instance.
    #[serde(default)]
    pub field_values: BTreeMap<String, serde_json::Value>,
    /// The global name it runs under when the project makes it a singleton (Godot autoloads;
    /// since 1.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub singleton: Option<String>,
}

/// The key of a node reference in [`IxScriptRef::field_values`]: `{"node": "<IxId>"}` names a
/// node of the same scene (since M5 5.8; lowering binds it to that node's entity).
pub const NODE_REF: &str = "node";

/// The key of a resource reference in [`IxScriptRef::field_values`] (since 1.34):
/// `{"asset": "<IxId>", "path": "<source path>"}` names a scene, file or sub-resource an
/// exported value holds (`@export var weapon: PackedScene`). Lowering fills a text field with the
/// path and an asset reference field with the asset the id became.
pub const ASSET_REF: &str = "asset";

/// The key of a dictionary value (since 1.49, M21 21.68): `{"map": {"<key>": <value>, ...}}`,
/// string keys and values in this same form (Godot's `Dictionary`; an Unreal `TMap` variable).
pub const MAP_VALUE: &str = "map";

/// The source path beside [`ASSET_REF`] (`res://weapons/sword.tscn`).
pub const ASSET_PATH: &str = "path";

/// A resource an exported value names (see [`ASSET_REF`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IxAssetValue {
    /// The document id of what it names (an asset, material, scene or data document).
    pub id: IxId,
    /// The path the source names it by.
    pub path: String,
}

impl IxScriptRef {
    /// A node reference value for `field_values`.
    pub fn node_value(id: &IxId) -> serde_json::Value {
        serde_json::json!({ NODE_REF: id.0 })
    }

    /// The node a `field_values` value references, if it is a node reference.
    pub fn node_ref(value: &serde_json::Value) -> Option<IxId> {
        let object = value.as_object().filter(|o| o.len() == 1)?;
        let id = object.get(NODE_REF)?.as_str().filter(|s| !s.is_empty())?;
        Some(IxId::new(id))
    }

    /// A resource reference value for `field_values` (since 1.34).
    pub fn asset_value(id: &IxId, path: &str) -> serde_json::Value {
        serde_json::json!({ ASSET_REF: id.0, ASSET_PATH: path })
    }

    /// A dictionary value for `field_values` (see [`MAP_VALUE`]).
    pub fn map_value(entries: serde_json::Map<String, serde_json::Value>) -> serde_json::Value {
        serde_json::json!({ MAP_VALUE: entries })
    }

    /// The entries of a `field_values` value, if it is a dictionary value.
    pub fn map_entries(
        value: &serde_json::Value,
    ) -> Option<&serde_json::Map<String, serde_json::Value>> {
        let object = value.as_object().filter(|o| o.len() == 1)?;
        object.get(MAP_VALUE)?.as_object()
    }

    /// The resource a `field_values` value references, if it is a resource reference.
    pub fn asset_ref(value: &serde_json::Value) -> Option<IxAssetValue> {
        let object = value.as_object().filter(|o| o.len() == 2)?;
        let id = object.get(ASSET_REF)?.as_str().filter(|s| !s.is_empty())?;
        let path = object.get(ASSET_PATH)?.as_str().filter(|s| !s.is_empty())?;
        Some(IxAssetValue {
            id: IxId::new(id),
            path: path.to_owned(),
        })
    }
}

/// A script language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum IxScriptLanguage {
    /// GDScript (Godot).
    GdScript,
    /// Blueprint (Unreal).
    Blueprint,
    /// C# (Unity, Godot .NET).
    CSharp,
}

/// Input and sampled properties recorded at a fixed rate in the source editor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxBehaviorTrace {
    /// Source-stable id.
    pub id: IxId,
    /// Name.
    pub name: String,
    /// Ticks per second.
    pub tick_rate_hz: f64,
    /// Frames in tick order.
    #[serde(default)]
    pub frames: Vec<IxTraceFrame>,
}

/// One recorded tick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxTraceFrame {
    /// Tick number.
    pub tick: u64,
    /// Input actions and their values.
    #[serde(default)]
    pub inputs: BTreeMap<String, f64>,
    /// Sampled properties.
    #[serde(default)]
    pub samples: Vec<IxTraceSample>,
}

/// One sampled property.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxTraceSample {
    /// The node.
    pub object: IxId,
    /// The property.
    pub property_path: String,
    /// Its value.
    pub value: serde_json::Value,
}
