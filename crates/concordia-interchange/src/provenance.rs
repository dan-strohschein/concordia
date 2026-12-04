//! `import-provenance.ron` (ADR-0122): source ids, instance origins and unmapped raw data,
//! beside the import report and never in scenes.

use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// Where every imported object came from, and what of it did not map.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ImportProvenance {
    /// The interchange version it was made with.
    pub schema_version: String,
    /// The source project or file.
    pub source: String,
    /// One record per source object, sorted by output file then source id.
    pub records: Vec<ProvenanceRecord>,
}

/// One source object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ProvenanceRecord {
    /// The source id (instanced nodes: `<instance>/<prefab node>`).
    pub source: String,
    /// The project file it went to.
    pub output: String,
    /// The entity it became, if any.
    pub entity: Option<EntityId>,
    /// The prefabs it was instanced from, outermost first.
    pub instance_of: Vec<String>,
    /// What did not map, with the report entry about it.
    pub unmapped: Vec<UnmappedItem>,
    /// The source parent of a body lowering lifted to the root (since 1.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hoisted_from: Option<String>,
}

/// A feature kept only here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct UnmappedItem {
    /// The feature, e.g. "Unknown:GPUParticles3D".
    pub feature: String,
    /// The report entry's key.
    pub report_key: String,
    /// The source data, as interchange JSON.
    pub value: serde_json::Value,
}

impl ImportProvenance {
    /// The provenance as canonical RON.
    pub fn to_ron(&self) -> Result<String, crate::IxError> {
        concordia_scene::write_document(self).map_err(|e| crate::IxError::Write(e.to_string()))
    }
}
