//! Instanced scenes: flattening a scene's instances and their overrides into one node list.
//!
//! A pure function of the scene and a [`SceneLoader`]; the import mapping reuses it.

use std::collections::{BTreeMap, HashMap};

use crate::document::{DocumentKind, ExtResource, Node, ResourceDocument};
use crate::res_path::ResPath;
use crate::text::{GodotVariant, ResourceRef, Span};
use crate::uid::UidIndex;

/// Index of a file in [`FlatScene::sources`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SourceId(pub usize);

/// A property after merging, with the file whose ids its value uses.
#[derive(Debug, Clone, PartialEq)]
pub struct FlatProperty {
    /// The key.
    pub key: String,
    /// The value; its `ExtResource`/`SubResource` ids belong to `source`.
    pub value: GodotVariant,
    /// The file that wrote this value.
    pub source: SourceId,
    /// Where in that file.
    pub span: Span,
}

/// One node of the flattened tree.
#[derive(Debug, Clone, PartialEq)]
pub struct FlatNode {
    /// The path from the top scene's root: `.` for the root, `A/B` below it.
    pub path: String,
    /// The node name.
    pub name: String,
    /// The Godot class, from the innermost scene that declares it.
    pub type_name: Option<String>,
    /// The properties: the base scene's first, then each override in document order.
    pub properties: Vec<FlatProperty>,
    /// The groups, base first, without duplicates.
    pub groups: Vec<String>,
    /// The outermost `unique_id` written for this node.
    pub unique_id: Option<i64>,
    /// The scene an `instance_placeholder` node would load.
    pub instance_placeholder: Option<ResPath>,
    /// The scenes instanced at this node, outermost first.
    pub instances: Vec<SourceId>,
    /// The file that declared the node.
    pub source: SourceId,
}

/// A signal connection with paths from the top scene's root.
#[derive(Debug, Clone, PartialEq)]
pub struct FlatConnection {
    /// The signal.
    pub signal: String,
    /// The emitting node's path.
    pub from: String,
    /// The receiving node's path.
    pub to: String,
    /// The method.
    pub method: String,
    /// `CONNECT_*` flags.
    pub flags: Option<i64>,
    /// Extra arguments.
    pub binds: Vec<GodotVariant>,
    /// Trailing arguments dropped.
    pub unbinds: Option<i64>,
    /// The file that wrote it.
    pub source: SourceId,
}

/// A node that could not be placed: an override of a missing node, or a child of one.
#[derive(Debug, Clone, PartialEq)]
pub struct UnresolvedOverride {
    /// The path it names.
    pub path: String,
    /// The file that wrote it.
    pub source: SourceId,
    /// Where.
    pub span: Span,
}

/// A scene with every instance expanded.
#[derive(Debug, Clone, PartialEq)]
pub struct FlatScene {
    /// The files involved; `SourceId(0)` is the top scene.
    pub sources: Vec<ResPath>,
    /// The nodes, parents before children, in document order.
    pub nodes: Vec<FlatNode>,
    /// The connections of every file.
    pub connections: Vec<FlatConnection>,
    /// Overrides that name no node.
    pub unresolved: Vec<UnresolvedOverride>,
}

/// Why a scene could not be flattened.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum InstanceError {
    /// The document is not a scene.
    #[error("{0} is not a scene")]
    NotAScene(ResPath),
    /// An `instance=` names an id that is not declared.
    #[error("{path}: instance {id:?} is not an ext_resource")]
    UnknownExtResource {
        /// The file.
        path: ResPath,
        /// The id.
        id: String,
        /// Where.
        span: Span,
    },
    /// An instanced scene the loader does not have.
    #[error("{path}: scene {target} is not available")]
    SceneNotFound {
        /// The file.
        path: ResPath,
        /// The missing scene.
        target: ResPath,
        /// Where.
        span: Span,
    },
    /// A scene instances itself, directly or not.
    #[error("instancing cycle through {0}")]
    Cycle(ResPath),
}

/// Supplies the scenes that `instance=` references name.
pub trait SceneLoader {
    /// The scene an `[ext_resource]` names, and its resolved path.
    fn load(&self, ext: &ExtResource) -> Option<(ResPath, &ResourceDocument)>;
}

/// Parsed scenes (and resource files) by path, resolved through a uid index.
#[derive(Debug, Clone, Default)]
pub struct SceneLibrary {
    /// The scenes, by path.
    pub scenes: BTreeMap<ResPath, ResourceDocument>,
    /// The `.tres` resource files, by path (mappers read the resources nodes use).
    pub resources: BTreeMap<ResPath, ResourceDocument>,
    /// The project's uids.
    pub uids: UidIndex,
}

impl SceneLoader for SceneLibrary {
    fn load(&self, ext: &ExtResource) -> Option<(ResPath, &ResourceDocument)> {
        let resolved = self.uids.resolve(ext.uid.as_ref(), &ext.path);
        self.scenes
            .get_key_value(&resolved.path)
            .map(|(path, doc)| (path.clone(), doc))
    }
}

/// Expands every instance of `scene` (at `path`), merging overrides in document order.
pub fn flatten(
    path: &ResPath,
    scene: &ResourceDocument,
    loader: &impl SceneLoader,
) -> Result<FlatScene, InstanceError> {
    let mut flattener = Flattener {
        loader,
        out: FlatScene {
            sources: Vec::new(),
            nodes: Vec::new(),
            connections: Vec::new(),
            unresolved: Vec::new(),
        },
        index: HashMap::new(),
        stack: Vec::new(),
    };
    flattener.expand(path, scene, ROOT)?;
    Ok(flattener.out)
}

/// The root's path.
const ROOT: &str = ".";

/// A node's path inside its own scene.
fn local_path(node: &Node) -> String {
    match node.parent.as_deref() {
        None => ROOT.to_owned(),
        Some(ROOT) => node.name.clone(),
        Some(parent) => format!("{parent}/{}", node.name),
    }
}

/// `rel` (a path inside an instanced scene) under the node at `mount`.
fn join(mount: &str, rel: &str) -> String {
    match (mount, rel) {
        (_, ROOT) => mount.to_owned(),
        (ROOT, _) => rel.to_owned(),
        _ => format!("{mount}/{rel}"),
    }
}

/// The parent of a non-root path.
fn parent_of(path: &str) -> &str {
    path.rsplit_once('/').map_or(ROOT, |(parent, _)| parent)
}

struct Flattener<'l, L> {
    loader: &'l L,
    out: FlatScene,
    index: HashMap<String, usize>,
    stack: Vec<ResPath>,
}

impl<L: SceneLoader> Flattener<'_, L> {
    fn source_id(&mut self, path: &ResPath) -> SourceId {
        let found = self.out.sources.iter().position(|p| p == path);
        SourceId(found.unwrap_or_else(|| {
            self.out.sources.push(path.clone());
            self.out.sources.len() - 1
        }))
    }

    /// Adds `doc`'s nodes with its root at `mount`; returns its source id.
    fn expand(
        &mut self,
        path: &ResPath,
        doc: &ResourceDocument,
        mount: &str,
    ) -> Result<SourceId, InstanceError> {
        if doc.header.kind != DocumentKind::Scene {
            return Err(InstanceError::NotAScene(path.clone()));
        }
        if self.stack.contains(path) {
            return Err(InstanceError::Cycle(path.clone()));
        }
        let source = self.source_id(path);
        self.stack.push(path.clone());
        for node in &doc.nodes {
            let full = join(mount, &local_path(node));
            self.place(node, full, source, path, doc)?;
        }
        for c in &doc.connections {
            self.out.connections.push(FlatConnection {
                signal: c.signal.clone(),
                from: join(mount, &c.from),
                to: join(mount, &c.to),
                method: c.method.clone(),
                flags: c.flags,
                binds: c.binds.clone(),
                unbinds: c.unbinds,
                source,
            });
        }
        self.stack.pop();
        Ok(source)
    }

    fn place(
        &mut self,
        node: &Node,
        full: String,
        source: SourceId,
        doc_path: &ResPath,
        doc: &ResourceDocument,
    ) -> Result<(), InstanceError> {
        if let Some(ResourceRef::External(id)) = &node.instance {
            return self.instance(node, &full, id, source, doc_path, doc);
        }
        if let Some(&at) = self.index.get(&full) {
            merge(&mut self.out.nodes[at], node, source);
            return Ok(());
        }
        let parent_known = full == ROOT || self.index.contains_key(parent_of(&full));
        let declares = node.type_name.is_some() || node.instance_placeholder.is_some();
        if !(parent_known && declares) {
            self.out.unresolved.push(UnresolvedOverride {
                path: full,
                source,
                span: node.span,
            });
            return Ok(());
        }
        self.push(new_node(node, full, source));
        Ok(())
    }

    fn instance(
        &mut self,
        node: &Node,
        full: &str,
        id: &str,
        source: SourceId,
        doc_path: &ResPath,
        doc: &ResourceDocument,
    ) -> Result<(), InstanceError> {
        let ext = doc
            .ext_resource(id)
            .ok_or_else(|| InstanceError::UnknownExtResource {
                path: doc_path.clone(),
                id: id.to_owned(),
                span: node.span,
            })?;
        let (target, inner) =
            self.loader
                .load(ext)
                .ok_or_else(|| InstanceError::SceneNotFound {
                    path: doc_path.clone(),
                    target: ext.path.clone(),
                    span: node.span,
                })?;
        let inner_source = self.expand(&target, inner, full)?;
        let Some(&at) = self.index.get(full) else {
            // The instanced scene has no nodes, or its root could not be placed.
            return Ok(());
        };
        let flat = &mut self.out.nodes[at];
        flat.name.clone_from(&node.name);
        flat.source = source;
        flat.instances.insert(0, inner_source);
        merge(flat, node, source);
        Ok(())
    }

    fn push(&mut self, node: FlatNode) {
        self.index.insert(node.path.clone(), self.out.nodes.len());
        self.out.nodes.push(node);
    }
}

fn new_node(node: &Node, path: String, source: SourceId) -> FlatNode {
    let mut flat = FlatNode {
        path,
        name: node.name.clone(),
        type_name: node.type_name.clone(),
        properties: Vec::new(),
        groups: Vec::new(),
        unique_id: None,
        instance_placeholder: node.instance_placeholder.clone(),
        instances: Vec::new(),
        source,
    };
    merge(&mut flat, node, source);
    flat
}

/// Applies `node`'s properties, groups and id over `flat`: same keys replace in place.
fn merge(flat: &mut FlatNode, node: &Node, source: SourceId) {
    for p in &node.properties {
        let merged = FlatProperty {
            key: p.key.clone(),
            value: p.value.clone(),
            source,
            span: p.span,
        };
        match flat.properties.iter_mut().find(|q| q.key == p.key) {
            Some(existing) => *existing = merged,
            None => flat.properties.push(merged),
        }
    }
    for g in &node.groups {
        if !flat.groups.contains(g) {
            flat.groups.push(g.clone());
        }
    }
    if node.unique_id.is_some() {
        flat.unique_id = node.unique_id;
    }
    if flat.type_name.is_none() {
        flat.type_name.clone_from(&node.type_name);
    }
}
