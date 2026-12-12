//! A Godot project's scripts and the dependency graph between its files.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use concordia_import_godot::uid::project_files;
use concordia_import_godot::{ProjectSettings, ResPath, ResourceDocument, Uid, UidIndex};

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::error::TranslateError;
use crate::gdscript::{ProjectScope, ReferenceKind, ScriptMembers, Structure, resolve_res};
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
    files: BTreeSet<String>,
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
    pub fn closure(&self, manifest: &SliceManifest) -> Result<Vec<String>, TranslateError> {
        let mut seen = BTreeSet::new();
        let mut todo: Vec<&str> = Vec::new();
        for entry in &manifest.entries {
            if !self.files.contains(entry) {
                return Err(TranslateError::Graph(format!(
                    "slice entry {entry} is not a script, scene or resource of the project"
                )));
            }
            todo.push(entry);
        }
        while let Some(file) = todo.pop() {
            if seen.insert(file.to_owned()) {
                todo.extend(self.edges_from(file).map(|e| e.to.as_str()));
            }
        }
        Ok(seen.into_iter().collect())
    }

    /// The closure's scripts as unit ids (`.gd` paths relative to the project, no `res://`).
    pub fn closure_scripts(&self, manifest: &SliceManifest) -> Result<Vec<String>, TranslateError> {
        Ok(self
            .closure(manifest)?
            .into_iter()
            .filter(|f| f.ends_with(".gd"))
            .map(|f| f.trim_start_matches("res://").to_owned())
            .collect())
    }

    /// Adds an edge unless `from` already depends on `to`.
    fn add(&mut self, from: &str, to: &str, kind: EdgeKind) {
        if from == to || self.edges.iter().any(|e| e.from == from && e.to == to) {
            return;
        }
        self.edges.push(Edge {
            from: from.to_owned(),
            to: to.to_owned(),
            kind,
        });
    }
}

/// One file of a closure report.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ClosureFile {
    /// `res://` path.
    pub path: String,
    /// Its lines.
    pub lines: u32,
}

/// A slice closure with line counts (`port/slice-closure.ron`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ClosureReport {
    /// The files, sorted.
    pub files: Vec<ClosureFile>,
    /// Their lines together.
    pub total_lines: u32,
}

/// A scanned Godot project.
#[derive(Debug, Clone, PartialEq)]
pub struct GodotProject {
    scripts: BTreeMap<String, Structure>,
    autoloads: BTreeMap<String, String>,
    classes: BTreeMap<String, String>,
    lines: BTreeMap<String, u32>,
    graph: DependencyGraph,
}

/// The file kinds the graph holds.
const KINDS: [&str; 3] = ["gd", "tscn", "tres"];

/// A file a tolerant scan left out: it couldn't be read or parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreadable {
    /// `res://` path.
    pub path: String,
    /// Why it couldn't be read.
    pub problem: String,
}

/// What a scan does with a file it can't read: fail, or record it and go on.
type OnUnreadable<'a> = dyn FnMut(&str, TranslateError) -> Result<(), TranslateError> + 'a;

/// One file's text, structured: a script or a scene/resource document.
enum Parsed {
    Script(String, Structure),
    Document(ResourceDocument),
}

impl GodotProject {
    /// Scans the project at `root` as Godot sees it: hidden folders such as `.godot`, folders
    /// with a `.gdignore` and nested projects are skipped. Any unreadable file is an error.
    pub fn scan(root: &Path, api: &ApiMap) -> Result<Self, TranslateError> {
        Self::scan_with(root, api, &mut |_, e| Err(e))
    }

    /// Scans like [`Self::scan`], but leaves out the files it can't read or parse and lists them.
    pub fn scan_tolerant(
        root: &Path,
        api: &ApiMap,
    ) -> Result<(Self, Vec<Unreadable>), TranslateError> {
        let mut unreadable = Vec::new();
        let project = Self::scan_with(root, api, &mut |path, e| {
            unreadable.push(Unreadable {
                path: path.to_owned(),
                problem: e.to_string(),
            });
            Ok(())
        })?;
        Ok((project, unreadable))
    }

    fn scan_with(
        root: &Path,
        api: &ApiMap,
        on_unreadable: &mut OnUnreadable<'_>,
    ) -> Result<Self, TranslateError> {
        if !root.join("project.godot").is_file() {
            return Err(TranslateError::Project {
                path: root.display().to_string(),
                message: "no project.godot: not a Godot project".into(),
            });
        }
        let uids = UidIndex::scan(root)
            .map_err(|e| TranslateError::io(root.display(), &e))?
            .index;
        let mut p = Self {
            scripts: BTreeMap::new(),
            autoloads: autoloads(root, &uids)?,
            classes: BTreeMap::new(),
            lines: BTreeMap::new(),
            graph: DependencyGraph::default(),
        };
        let mut documents = Vec::new();
        let mut sources = Vec::new();
        for (res, file) in files(root) {
            let (lines, parsed) = match parse_file(&res, &file, api) {
                Ok(read) => read,
                Err(e) => {
                    on_unreadable(&res, e)?;
                    continue;
                }
            };
            p.lines.insert(res.clone(), lines);
            p.graph.files.insert(res.clone());
            match parsed {
                Parsed::Script(text, s) => {
                    if let Some(name) = &s.class_name {
                        p.classes.entry(name.clone()).or_insert_with(|| res.clone());
                    }
                    p.scripts.insert(res.clone(), s);
                    sources.push((res, text));
                }
                Parsed::Document(doc) => documents.push((res, doc)),
            }
        }
        p.resolve_in_project(sources, api)?;
        p.script_edges();
        for (res, doc) in &documents {
            p.document_edges(res, doc, &uids);
        }
        p.graph.edges.sort();
        Ok(p)
    }

    /// What the scripts see of the project: class names, autoloads and their members.
    pub fn scope(&self) -> ProjectScope {
        ProjectScope {
            classes: self.classes.clone(),
            autoloads: self.autoloads.clone(),
            scripts: self
                .scripts
                .iter()
                .map(|(path, s)| (path.clone(), ScriptMembers::of(s)))
                .collect(),
        }
    }

    /// Structures again, with calls into the project's own scripts resolved (`Project`).
    fn resolve_in_project(
        &mut self,
        sources: Vec<(String, String)>,
        api: &ApiMap,
    ) -> Result<(), TranslateError> {
        let scope = self.scope();
        for (res, text) in sources {
            let s = crate::gdscript::structure_in(&text, api, &scope, &res)?;
            self.scripts.insert(res, s);
        }
        Ok(())
    }

    /// Edges from each script: extends, preloads, loads, class names and autoloads.
    fn script_edges(&mut self) {
        let mut graph = std::mem::take(&mut self.graph);
        for (path, s) in &self.scripts {
            for r in &s.references {
                let kind = match r.kind {
                    ReferenceKind::Extends => EdgeKind::Extends,
                    ReferenceKind::Preload => EdgeKind::Preload,
                    ReferenceKind::Load => EdgeKind::Load,
                };
                graph.add(path, &resolve_res(path, &r.target), kind);
            }
            let base = s.classes.first().and_then(|c| c.extends.as_deref());
            if let Some(target) = base.and_then(|b| self.classes.get(b)) {
                graph.add(path, target, EdgeKind::Extends);
            }
            for id in &s.identifiers {
                if let Some(target) = self.classes.get(id) {
                    graph.add(path, target, EdgeKind::ClassName);
                }
                if let Some(target) = self.autoloads.get(id) {
                    graph.add(path, target, EdgeKind::Autoload);
                }
            }
        }
        self.graph = graph;
    }

    /// Edges from a scene or resource to its `ext_resource`s.
    fn document_edges(&mut self, res: &str, doc: &ResourceDocument, uids: &UidIndex) {
        for ext in &doc.ext_resources {
            let target = uids.resolve(ext.uid.as_ref(), &ext.path).path;
            let kind = match ext.type_name.as_str() {
                "Script" => EdgeKind::SceneScript,
                _ => EdgeKind::SceneResource,
            };
            self.graph.add(res, target.as_str(), kind);
        }
    }

    /// Each script's structure by `res://` path.
    pub fn scripts(&self) -> impl Iterator<Item = (&String, &Structure)> {
        self.scripts.iter()
    }

    /// Autoload names → their scripts or scenes.
    pub fn autoloads(&self) -> &BTreeMap<String, String> {
        &self.autoloads
    }

    /// Global `class_name`s → their scripts (the first in path order wins).
    pub fn global_classes(&self) -> &BTreeMap<String, String> {
        &self.classes
    }

    /// The dependency graph.
    pub fn graph(&self) -> &DependencyGraph {
        &self.graph
    }

    /// The slice closure with line counts, as canonical RON (the corpus snapshot).
    pub fn closure_report(&self, manifest: &SliceManifest) -> Result<String, TranslateError> {
        let files: Vec<ClosureFile> = self
            .graph
            .closure(manifest)?
            .into_iter()
            .map(|path| ClosureFile {
                lines: self.lines.get(&path).copied().unwrap_or(0),
                path,
            })
            .collect();
        let report = ClosureReport {
            total_lines: files.iter().map(|f| f.lines).sum(),
            files,
        };
        concordia_scene::write_document(&report).map_err(|e| TranslateError::document("closure", e))
    }
}

/// `res://` path and file of every script, scene and resource, in path order.
fn files(root: &Path) -> Vec<(String, std::path::PathBuf)> {
    let mut out: Vec<(String, std::path::PathBuf)> = project_files(root)
        .files
        .into_iter()
        .filter(|p| p.extension().is_some_and(|x| KINDS.iter().any(|k| x == *k)))
        .filter_map(|p| ResPath::from_fs(root, &p).map(|r| (r.as_str().to_owned(), p)))
        .collect();
    out.sort();
    out
}

/// Reads and structures one file of the scan, with its line count.
fn parse_file(res: &str, file: &Path, api: &ApiMap) -> Result<(u32, Parsed), TranslateError> {
    let text = std::fs::read_to_string(file).map_err(|e| TranslateError::io(res, &e))?;
    let lines = u32::try_from(text.lines().count()).unwrap_or(u32::MAX);
    if res.ends_with(".gd") {
        let s = crate::gdscript::structure(&text, api)?;
        return Ok((lines, Parsed::Script(text, s)));
    }
    let doc = ResourceDocument::parse(&text).map_err(|e| TranslateError::Project {
        path: res.to_owned(),
        message: e.to_string(),
    })?;
    Ok((lines, Parsed::Document(doc)))
}

/// The project's autoloads: name → `res://` path.
fn autoloads(root: &Path, uids: &UidIndex) -> Result<BTreeMap<String, String>, TranslateError> {
    let file = root.join("project.godot");
    let text =
        std::fs::read_to_string(&file).map_err(|e| TranslateError::io(file.display(), &e))?;
    let project_error = |e: concordia_import_godot::ParseError| TranslateError::Project {
        path: "project.godot".into(),
        message: e.to_string(),
    };
    let settings = ProjectSettings::parse(&text).map_err(project_error)?;
    let mut out = BTreeMap::new();
    for a in settings.autoloads().map_err(project_error)? {
        let path = match Uid::parse(&a.path) {
            Ok(Some(uid)) => uids.get(&uid).map(|p| p.as_str().to_owned()),
            _ => Some(a.path.clone()),
        };
        if let Some(path) = path {
            out.insert(a.name, path);
        }
    }
    Ok(out)
}
