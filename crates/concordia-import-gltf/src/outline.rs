//! The outline a scene importer reads: nodes, joints and clips (with their keys when the
//! buffers are in the file or beside it), without decoding meshes or images.

use std::collections::BTreeMap;
use std::path::Path;

use concordia_assets::{AssetError, Channel};
use concordia_core::id::{EntityId, Uuid, name_based};
use concordia_import_model::{ModelOutline, OutlineReader};

use crate::GltfImporter;
use crate::anim::clip_channels;
use crate::names::Names;
use crate::prefab::tree;
use crate::source;

impl OutlineReader for GltfImporter {
    fn outline_extensions(&self) -> &'static [&'static str] {
        &["gltf", "glb"]
    }

    fn outline(&self, bytes: &[u8]) -> Result<ModelOutline, String> {
        outline(bytes, &|uri| {
            Err(AssetError::Io(format!(
                "{uri}: an outline from bytes reads no files"
            )))
        })
    }

    fn outline_at(&self, path: &Path, bytes: &[u8]) -> Result<ModelOutline, String> {
        let dir = path.parent().unwrap_or(Path::new(""));
        outline(bytes, &|uri| {
            std::fs::read(dir.join(uri)).map_err(|e| AssetError::Io(format!("{uri}: {e}")))
        })
    }
}

/// The outline of `bytes`, reading buffer files through `read_relative`.
fn outline(
    bytes: &[u8],
    read_relative: &dyn Fn(&str) -> Result<Vec<u8>, AssetError>,
) -> Result<ModelOutline, String> {
    let gltf = gltf::Gltf::from_slice_without_validation(bytes).map_err(|e| e.to_string())?;
    let doc = &gltf.document;
    let names = Names::of(doc);
    Ok(ModelOutline {
        clip_channels: channels(&gltf, read_relative, &names),
        tree: tree(doc, &names),
        joints: doc
            .skins()
            .flat_map(|s| s.joints().map(|j| j.index()))
            .collect(),
        clip_lengths: clip_lengths(doc, &names.clips),
        clips: names.clips,
    })
}

/// Each clip's channels with their source keys (as the clip importer reads them), by name;
/// empty when a buffer can't be read, and a clip whose keys don't decode is left out. Targets
/// are placeholder ids named after the node index.
fn channels(
    gltf: &gltf::Gltf,
    read_relative: &dyn Fn(&str) -> Result<Vec<u8>, AssetError>,
    names: &Names,
) -> BTreeMap<String, Vec<Channel>> {
    let Ok(buffers) = source::buffers(gltf, read_relative) else {
        return BTreeMap::new();
    };
    let get = |b: gltf::Buffer<'_>| buffers.get(b.index()).map(Vec::as_slice);
    let target = |node: usize| {
        name_based::<EntityId>(Uuid::nil(), &node.to_le_bytes()).map_err(|e| e.to_string())
    };
    gltf.document
        .animations()
        .filter_map(|a| {
            let keys = clip_channels(&a, get, names, &target).ok()?;
            Some((names.clips.get(a.index())?.clone(), keys))
        })
        .collect()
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
