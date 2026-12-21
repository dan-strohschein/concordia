//! What a mapper sees of one node, and what it hands back.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use concordia_interchange::{
    IxAnimGraph, IxAnimation, IxAsset, IxComponent, IxId, IxMesh, IxRig, IxSkeleton, IxTrs,
    ReportCategory, Severity,
};

use super::table::NodeTable;
use super::value::file_id;

use crate::document::{ResourceDocument, SubResource};
use crate::instance::{FlatNode, FlatProperty, SceneLibrary};
use crate::res_path::ResPath;
use crate::text::{GodotVariant, Property, PropertyList, ResourceRef};

/// What mappers may consult besides the node: the files its values refer to, the table and
/// project defaults.
pub struct MapContext<'a> {
    /// The project folder, for files read on demand (shader code).
    pub root: &'a Path,
    /// The files by `SourceId` (`FlatScene::sources`).
    pub sources: &'a [ResPath],
    /// Every parsed scene (model scenes included) and the project's uids.
    pub library: &'a SceneLibrary,
    /// Model files (glTF, FBX) read as scenes.
    pub models: &'a BTreeSet<ResPath>,
    /// Every resource file (`.tres`) of the project.
    pub resources: &'a BTreeMap<ResPath, ResourceDocument>,
    /// The node table.
    pub table: &'a NodeTable,
    /// Project physics defaults.
    pub physics: PhysicsDefaults,
    /// The shader uniform names the project sets anywhere (M21 21.82); `None`: not known.
    pub set_uniforms: Option<&'a BTreeSet<String>>,
}

/// Project-wide physics defaults bodies combine with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PhysicsDefaults {
    /// `physics/3d/default_linear_damp` (Godot's default 0.1).
    pub linear_damp: f64,
    /// `physics/3d/default_angular_damp` (Godot's default 0.1).
    pub angular_damp: f64,
}

impl Default for PhysicsDefaults {
    fn default() -> Self {
        Self {
            linear_damp: 0.1,
            angular_damp: 0.1,
        }
    }
}

impl<'a> MapContext<'a> {
    /// The parsed file at `path`: a scene, model scene or resource.
    pub fn document(&self, path: &ResPath) -> Option<&'a ResourceDocument> {
        self.library
            .scenes
            .get(path)
            .or_else(|| self.resources.get(path))
    }

    /// `r` as written in the file at `file`.
    pub fn resolve(&self, file: &'a ResPath, r: &ResourceRef) -> Option<Resolved<'a>> {
        resolve(self.document(file)?, file, r, self)
    }

    /// The resource `resolved` names, with its properties: a resource file's main resource or a
    /// sub-resource.
    pub fn load(&self, resolved: &Resolved<'a>) -> Option<ResourceView<'a>> {
        match resolved {
            Resolved::External { path, .. } => {
                let (file, doc) = self.resources.get_key_value(path)?;
                Some(ResourceView {
                    file,
                    doc,
                    sub_id: None,
                    type_name: doc.header.resource_type.as_deref()?,
                    properties: &doc.resource.as_ref()?.properties,
                })
            }
            Resolved::Internal { file, resource } => Some(ResourceView {
                file,
                doc: self.document(file)?,
                sub_id: Some(&resource.id),
                type_name: &resource.type_name,
                properties: &resource.properties,
            }),
        }
    }

    /// Whether `godot_type` is `base` or derives from it, by the table.
    pub fn is_a(&self, godot_type: &str, base: &str) -> bool {
        self.table
            .chain(godot_type)
            .is_ok_and(|c| c.iter().any(|e| e.godot_type == base))
    }
}

/// A resource a property names, resolved through its file.
#[derive(Debug, Clone, PartialEq)]
pub enum Resolved<'a> {
    /// An `ExtResource`: another file.
    External {
        /// The file (resolved through its uid).
        path: ResPath,
        /// Its declared type.
        type_name: &'a str,
    },
    /// A `SubResource` of `file`.
    Internal {
        /// The file declaring it.
        file: &'a ResPath,
        /// The resource.
        resource: &'a SubResource,
    },
}

/// A resource's own properties, and the file that declares it (for its references).
#[derive(Debug, Clone, Copy)]
pub struct ResourceView<'a> {
    /// The file.
    pub file: &'a ResPath,
    /// The file, parsed.
    pub doc: &'a ResourceDocument,
    /// The sub-resource id (none: the file's main resource).
    pub sub_id: Option<&'a str>,
    /// The resource class.
    pub type_name: &'a str,
    /// Its properties, in source order.
    pub properties: &'a [Property],
}

impl<'a> ResourceView<'a> {
    /// The value of `key` (the last if repeated).
    pub fn get(&self, key: &str) -> Option<&'a GodotVariant> {
        self.properties.value(key)
    }

    /// The resource `key` names, if it is a reference that resolves.
    pub fn resource(&self, key: &str, ctx: &MapContext<'a>) -> Option<Resolved<'a>> {
        match self.get(key)? {
            GodotVariant::Resource(r) => resolve(self.doc, self.file, r, ctx),
            _ => None,
        }
    }

    /// Its interchange id: `godot:res://file` or `godot:res://file::sub_id`.
    pub fn id(&self) -> concordia_interchange::IxId {
        let file = super::value::file_id(self.file);
        match self.sub_id {
            Some(sub) => concordia_interchange::IxId::new(format!("{file}::{sub}")),
            None => file,
        }
    }
}

/// One flattened node, as a mapper sees it.
pub struct NodeView<'a> {
    /// The node path from the scene root (`.` for the root).
    pub path: &'a str,
    /// The Godot class.
    pub type_name: &'a str,
    /// The parent's Godot class, if it has a parent.
    pub parent_type: Option<&'a str>,
    /// Its merged properties.
    pub properties: &'a [FlatProperty],
    /// What else mappers may consult.
    pub ctx: &'a MapContext<'a>,
    /// Every node of the flattened scene (5.5: trees name their player and skeleton by path).
    pub scene: &'a [FlatNode],
}

impl<'a> NodeView<'a> {
    /// The property `key`.
    pub fn property(&self, key: &str) -> Option<&'a FlatProperty> {
        self.properties.iter().find(|p| p.key == key)
    }

    /// The value of `key`.
    pub fn get(&self, key: &str) -> Option<&'a GodotVariant> {
        self.property(key).map(|p| &p.value)
    }

    /// The resource `key` names, if it is a reference that resolves.
    pub fn resource(&self, key: &str) -> Option<Resolved<'a>> {
        let GodotVariant::Resource(r) = &self.property(key)?.value else {
            return None;
        };
        self.resolve_ref(key, r)
    }

    /// The resource `r` names, written in the file that sets property `key` (an item of an
    /// array property, say).
    pub fn resolve_ref(&self, key: &str, r: &ResourceRef) -> Option<Resolved<'a>> {
        let p = self.property(key)?;
        let file = self.ctx.sources.get(p.source.0)?;
        let doc = self.ctx.library.scenes.get(file)?;
        resolve(doc, file, r, self.ctx)
    }

    /// The id of the scene being mapped (`godot:res://<file>`).
    pub fn scene_id(&self) -> Option<IxId> {
        self.ctx.sources.first().map(file_id)
    }

    /// The scene path the `NodePath` property `key` names, relative to this node.
    pub fn node_path(&self, key: &str) -> Option<String> {
        match self.get(key)? {
            GodotVariant::NodePath(p) => relative_path(self.path, p),
            _ => None,
        }
    }

    /// Another node of the scene, by its path (`.` for the root).
    pub fn at(&self, path: &str) -> Option<NodeView<'a>> {
        let n = self.scene.iter().find(|n| n.path == path)?;
        let parent = parent_of(&n.path);
        Some(NodeView {
            path: &n.path,
            type_name: n.type_name.as_deref().unwrap_or("Node"),
            parent_type: parent.and_then(|p| {
                self.scene
                    .iter()
                    .find(|m| m.path == p)
                    .map(|m| m.type_name.as_deref().unwrap_or("Node"))
            }),
            properties: &n.properties,
            ctx: self.ctx,
            scene: self.scene,
        })
    }
}

/// `node_path` (a Godot `NodePath`, its `:subnames` ignored) from the node at `from`, as a
/// scene path; absolute paths and paths above the root are `None`.
pub fn relative_path(from: &str, node_path: &str) -> Option<String> {
    let path = node_path.split(':').next()?;
    if path.starts_with('/') {
        return None;
    }
    let mut parts: Vec<&str> = match from {
        "." => Vec::new(),
        p => p.split('/').collect(),
    };
    for part in path.split('/').filter(|p| !p.is_empty() && *p != ".") {
        match part {
            ".." => {
                parts.pop()?;
            }
            name => parts.push(name),
        }
    }
    Some(match parts.is_empty() {
        true => ".".to_owned(),
        false => parts.join("/"),
    })
}

fn parent_of(path: &str) -> Option<&str> {
    match path {
        "." => None,
        p => Some(p.rsplit_once('/').map_or(".", |(parent, _)| parent)),
    }
}

/// `r` as written in `doc` (the file at `file`).
pub(crate) fn resolve<'a>(
    doc: &'a ResourceDocument,
    file: &'a ResPath,
    r: &ResourceRef,
    files: &MapContext<'a>,
) -> Option<Resolved<'a>> {
    match r {
        ResourceRef::External(id) => {
            let ext = doc.ext_resource(id)?;
            let path = files.library.uids.resolve(ext.uid.as_ref(), &ext.path).path;
            Some(Resolved::External {
                path,
                type_name: &ext.type_name,
            })
        }
        ResourceRef::Internal(id) => Some(Resolved::Internal {
            file,
            resource: doc.sub_resource(id)?,
        }),
    }
}

/// A physics object's layer and mask bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CollisionBits {
    /// `collision_layer`.
    pub layer: u32,
    /// `collision_mask`.
    pub mask: u32,
}

/// Something a mapper reports about the node.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    /// How bad.
    pub severity: Severity,
    /// What kind of feature.
    pub category: ReportCategory,
    /// The property it is about (empty: the node).
    pub property: String,
    /// The feature.
    pub feature: String,
    /// What happened.
    pub message: String,
}

/// What mappers produced for one node.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MappedNode {
    /// The local transform (none: identity).
    pub transform: Option<IxTrs>,
    /// Whether it is active, i.e. processed (none: yes).
    pub active: Option<bool>,
    /// Whether it is drawn (none: yes).
    pub visible: Option<bool>,
    /// Components on the node.
    pub components: Vec<IxComponent>,
    /// Components for the node's parent (collision shapes).
    pub parent_components: Vec<IxComponent>,
    /// Layer and mask bits, for physics objects.
    pub collision: Option<CollisionBits>,
    /// `input_ray_pickable` (none: yes; M21 21.95).
    pub pickable: Option<bool>,
    /// Model files the components use.
    pub assets: Vec<IxAsset>,
    /// Meshes held as data (`ArrayMesh`, primitives) the components draw (M21 21.4).
    pub meshes: Vec<IxMesh>,
    /// Properties the table names that could not map: they go to provenance with the rest.
    pub rejected: Vec<String>,
    /// Clips the node's player or tree uses (5.5).
    pub animations: Vec<IxAnimation>,
    /// Animation graphs (5.5).
    pub anim_graphs: Vec<IxAnimGraph>,
    /// Rigs (5.5).
    pub rigs: Vec<IxRig>,
    /// Skeletons skinned meshes and players name (M21 21.5).
    pub skeletons: Vec<IxSkeleton>,
    /// Report entries.
    pub notes: Vec<Note>,
    /// Per-instance material parameters the node's clips key (applied once all is mapped).
    pub animated_params: Vec<super::animated_params::AnimatedParam>,
    /// Decals' textures, made into their materials once every scene is mapped (M21 21.18).
    pub decals: Vec<super::mappers::DecalTextures>,
    /// Particle textures without a material, made into sprite materials once every scene is
    /// mapped (M21 21.47).
    pub sprite_textures: Vec<SpriteTexture>,
}

/// A particle renderer's texture drawn without a material of its own: the engine's textured
/// sprite material takes it (Niagara's default sprite material with its texture parameter).
#[derive(Debug, Clone, PartialEq)]
pub struct SpriteTexture {
    /// The material's id (one per texture).
    pub id: concordia_interchange::IxId,
    /// The image file.
    pub path: crate::res_path::ResPath,
}

impl SpriteTexture {
    /// The sprite material of the image at `path`.
    pub fn of(path: crate::res_path::ResPath) -> Self {
        Self {
            id: concordia_interchange::IxId::new(format!("godot-sprite:{path}")),
            path,
        }
    }
}

impl MappedNode {
    /// Reports something about `property`.
    pub fn note(
        &mut self,
        severity: Severity,
        category: ReportCategory,
        property: &str,
        feature: &str,
        message: impl Into<String>,
    ) {
        self.notes.push(Note {
            severity,
            category,
            property: property.to_owned(),
            feature: feature.to_owned(),
            message: message.into(),
        });
    }

    /// Sends `property` to provenance, with an entry saying why.
    pub fn reject(&mut self, category: ReportCategory, property: &str, message: impl Into<String>) {
        self.rejected.push(property.to_owned());
        self.note(Severity::Dropped, category, property, property, message);
    }
}
