//! `asset-registry.ron` (M21 21.36): what an import made from each source file, written beside
//! its report (Unreal's Asset Registry cache: an asset's soft object path, its package and its
//! class). Scripts resolve `res://` paths and list folders through it.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

pub use concordia_script_protocol::registry::{AssetEntry, AssetQuery, TEXT_CLASS, source_key};

/// The registry file's name, under an import's destination.
pub const REGISTRY_FILE: &str = "asset-registry.ron";

/// The only registry version this engine reads and writes.
pub const REGISTRY_VERSION: u32 = 1;

/// One import's registry.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AssetRegistryDoc {
    /// Format version (1).
    pub version: u32,
    /// Entries, sorted by source then path.
    pub entries: Vec<AssetEntry>,
}

impl AssetRegistryDoc {
    /// Checks the version and that every entry names a source, a project path and a class.
    pub fn validate(&self) -> Result<(), String> {
        if self.version != REGISTRY_VERSION {
            return Err(format!(
                "asset registry version {} is not {REGISTRY_VERSION}",
                self.version
            ));
        }
        self.entries.iter().try_for_each(check_entry)
    }
}

fn check_entry(e: &AssetEntry) -> Result<(), String> {
    if source_key(&e.source).is_empty() || e.class.trim().is_empty() {
        return Err(format!(
            "asset registry entry {e:?} needs a source and a class"
        ));
    }
    concordia_command::check_document_path(&e.path)
}

/// Reads and validates registry text.
pub fn read_registry(text: &str) -> Result<AssetRegistryDoc, String> {
    let doc = concordia_scene::read_document::<AssetRegistryDoc>(text)
        .map_err(|e| format!("asset registry: {e}"))?;
    doc.validate()?;
    Ok(doc)
}

/// Writes a registry as canonical text, its entries sorted.
pub fn write_registry(doc: &AssetRegistryDoc) -> Result<String, String> {
    doc.validate()?;
    let mut sorted = doc.clone();
    sorted.entries.sort();
    sorted.entries.dedup();
    concordia_scene::write_document(&sorted).map_err(|e| format!("asset registry: {e}"))
}
