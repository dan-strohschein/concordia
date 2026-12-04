//! A Godot project's scripts and the dependency graph between its files.

use std::collections::BTreeMap;
use std::path::Path;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::error::TranslateError;
use crate::gdscript::Structure;
use crate::maps::ApiMap;

/// Why one file depends on another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Reflect)]
pub enum EdgeKind {
    /// `extends` (a path, or a `class_name`).
    Extends,
    /// `preload("...")`.
    Preload,
    /// `load("...")`.
    Load,
    /// A use of another script's `class_name`.
    ClassName,
    /// A use of an autoload's name.
    Autoload,
    /// A scene or resource's script slot.
    SceneScript,
    /// A scene or resource's other `ext_resource` (instanced scenes, resources).
    SceneResource,
}

/// One dependency.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Reflect)]
pub struct Edge {
    /// The dependent file (`res://`).
    pub from: String,
    /// What it depends on (`res://`).
    pub to: String,
    /// Why.
    pub kind: EdgeKind,
}

/// A slice manifest: the entry points a slice starts from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct SliceManifest {
    /// `res://` paths (scenes or scripts).
    pub entries: Vec<String>,
}

impl SliceManifest {
    /// Reads a manifest's RON text.
    pub fn read(text: &str) -> Result<Self, TranslateError> {
        concordia_scene::read_document(text)
            .map_err(|e| TranslateError::document("slice manifest", e))
    }
}

/// The dependency graph: files and their edges.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DependencyGraph {
    edges: Vec<Edge>,
    files: std::collections::BTreeSet<String>,
}

impl DependencyGraph {
    /// The edges out of `from`, sorted.
    pub fn edges_from<'a>(&'a self, from: &'a str) -> impl Iterator<Item = &'a Edge> + 'a {
        self.edges.iter().filter(move |e| e.from == from)
    }

    /// The edges into `to`, sorted.
    pub fn edges_to<'a>(&'a self, to: &'a str) -> impl Iterator<Item = &'a Edge> + 'a {
        self.edges.iter().filter(move |e| e.to == to)
    }

    /// Every file reachable from the manifest's entries (entries included), sorted.
    pub fn closure(&self, _manifest: &SliceManifest) -> Result<Vec<String>, TranslateError> {
        Err(TranslateError::Graph("not yet".into()))
    }
}

/// A scanned Godot project.
#[derive(Debug, Clone, PartialEq)]
pub struct GodotProject {
    scripts: BTreeMap<String, Structure>,
    autoloads: BTreeMap<String, String>,
    classes: BTreeMap<String, String>,
    graph: DependencyGraph,
}

impl GodotProject {
    /// Scans the project at `root`.
    pub fn scan(root: &Path, _api: &ApiMap) -> Result<Self, TranslateError> {
        Err(TranslateError::Graph(format!(
            "not yet: {}",
            root.display()
        )))
    }

    /// Each script's structure by `res://` path.
    pub fn scripts(&self) -> impl Iterator<Item = (&String, &Structure)> {
        self.scripts.iter()
    }

    /// Autoload names → their scripts.
    pub fn autoloads(&self) -> &BTreeMap<String, String> {
        &self.autoloads
    }

    /// Global `class_name`s → their scripts.
    pub fn global_classes(&self) -> &BTreeMap<String, String> {
        &self.classes
    }

    /// The dependency graph.
    pub fn graph(&self) -> &DependencyGraph {
        &self.graph
    }

    /// The slice closure with line counts, as RON (the corpus snapshot).
    pub fn closure_report(&self, manifest: &SliceManifest) -> Result<String, TranslateError> {
        self.graph.closure(manifest).map(|c| c.join("\n"))
    }
}
