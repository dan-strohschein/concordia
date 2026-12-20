//! The outline a scene importer reads: nodes, joints and clips, without decoding buffers.

use std::collections::BTreeMap;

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
            clip_lengths: clip_lengths(doc, &names.clips),
            clips: names.clips,
        })
    }
}

/// Each clip's length: its samplers' largest input time (glTF requires the input accessors'
/// `max`), as the clip importer's last key; a clip with an unreadable bound is left out.
fn clip_lengths(doc: &gltf::Document, names: &[String]) -> BTreeMap<String, f64> {
    doc.animations()
        .filter_map(|a| {
            let ends: Option<Vec<f64>> = a
                .samplers()
                .map(|s| s.input().max()?.get(0)?.as_f64())
                .collect();
            let end = ends?
                .into_iter()
                .filter(|t| t.is_finite())
                .fold(0.0, f64::max);
            Some((names.get(a.index())?.clone(), end))
        })
        .collect()
}
