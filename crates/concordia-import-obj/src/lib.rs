//! The Wavefront OBJ importer (`.obj`, with `.mtl` companions, through tobj): each object or
//! group is a mesh, each `usemtl` material a part, MTL materials one `Slab` each, and the
//! objects a prefab, in the glTF and FBX importers' asset types.

#![deny(unsafe_code)]

use concordia_assets::{AssetError, ImportInput, ImportOutput, Importer};
use concordia_import_model::ModelSettings;

/// The OBJ importer.
#[derive(Debug, Clone, Copy, Default)]
pub struct ObjImporter;

impl Importer for ObjImporter {
    fn name(&self) -> &'static str {
        "obj"
    }

    fn version(&self) -> u32 {
        1
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["obj"]
    }

    fn default_settings(&self) -> serde_json::Value {
        ModelSettings::defaults()
    }

    fn import(&self, input: ImportInput<'_>) -> Result<ImportOutput, AssetError> {
        Err(AssetError::Import {
            path: input.path.to_path_buf(),
            reason: "OBJ: not implemented".into(),
        })
    }
}
