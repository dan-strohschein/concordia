//! The outline a scene importer reads: nodes, joints and clips, without decoding meshes.

use std::collections::BTreeSet;

use concordia_import_model::{ModelOutline, OutlineReader};

use crate::FbxImporter;
use crate::ffi::Scene;
use crate::names::Names;
use crate::prefab::indexed_tree;

impl OutlineReader for FbxImporter {
    fn outline_extensions(&self) -> &'static [&'static str] {
        &["fbx"]
    }

    fn outline(&self, bytes: &[u8]) -> Result<ModelOutline, String> {
        let scene = Scene::load(bytes).map_err(|e| format!("FBX: {e}"))?;
        let nodes = scene.nodes()?;
        let meshes = scene.meshes()?;
        let names = Names::of(
            &nodes,
            &meshes,
            &scene.materials()?,
            &scene.texture_files()?,
            &scene.stacks()?,
        );
        let (tree, index) = indexed_tree(&nodes, &meshes, &names);
        let mut joints = BTreeSet::new();
        for skin in meshes
            .iter()
            .filter_map(|m| m.skin)
            .collect::<BTreeSet<_>>()
        {
            let clusters = scene
                .clusters(skin)
                .ok_or_else(|| format!("skin/{skin}: a cluster has no bone"))?;
            joints.extend(
                clusters
                    .iter()
                    .filter_map(|c| index.get(c.bone).copied().flatten()),
            );
        }
        Ok(ModelOutline {
            tree,
            joints,
            clips: names.clips,
            ..Default::default()
        })
    }
}
