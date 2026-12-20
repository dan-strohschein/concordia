//! A model's outline: its node tree, the nodes skins use as joints, its clip names and (where
//! readable) the clips' keys, read without decoding meshes or images, so scene importers (Godot's instanced `.glb`) can place
//! a model's nodes the way its own importer does.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use concordia_assets::Channel;

use crate::prefab::ModelTree;

/// What a model file holds, as its importer names it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ModelOutline {
    /// The nodes, with the same names and mesh sub-paths the importer gives them.
    pub tree: ModelTree,
    /// Indices of the nodes that are skin joints.
    pub joints: BTreeSet<usize>,
    /// Clip names, in file order.
    pub clips: Vec<String>,
    /// Clip lengths in seconds (the last key's time, as the importer plays it), by name, where
    /// the outline knows them.
    pub clip_lengths: BTreeMap<String, f64>,
    /// Each clip's channels with their source keys, by name, where the outline can decode them
    /// (a scene importer measures what its own resampling would change); channel targets are
    /// placeholders, `target_name` names the node.
    pub clip_channels: BTreeMap<String, Vec<Channel>>,
}

/// Reads model outlines; implemented by each model importer.
pub trait OutlineReader: Send + Sync {
    /// The file extensions it reads, lowercase, without the dot.
    fn outline_extensions(&self) -> &'static [&'static str];
    /// The outline of a model file's bytes.
    fn outline(&self, bytes: &[u8]) -> Result<ModelOutline, String>;
    /// The outline of the model file at `path` (for formats whose names come from the file's
    /// name, like OBJ's); the same as [`OutlineReader::outline`] by default.
    fn outline_at(&self, _path: &Path, bytes: &[u8]) -> Result<ModelOutline, String> {
        self.outline(bytes)
    }
}
