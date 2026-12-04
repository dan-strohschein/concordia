//! The outline a scene importer reads: nodes, joints and clips, without decoding buffers.

use concordia_import_model::{ModelOutline, OutlineReader};

use crate::GltfImporter;
use crate::names::Names;
use crate::prefab::tree;

impl OutlineReader for GltfImporter {
    fn outline_extensions(&self) -> &'static [&'static str] {
        &["gltf", "glb"]
    }

    fn outline(&self, bytes: &[u8]) -> Result<ModelOutline, String> {
        let gltf = gltf::Gltf::from_slice_without_validation(bytes).map_err(|e| e.to_string())?;
        let doc = &gltf.document;
        let names = Names::of(doc);
        Ok(ModelOutline {
            tree: tree(doc, &names),
            joints: doc
                .skins()
                .flat_map(|s| s.joints().map(|j| j.index()))
                .collect(),
            clips: names.clips,
        })
    }
}
