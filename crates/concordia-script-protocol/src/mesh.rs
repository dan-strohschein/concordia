//! Imported mesh reads for scripts (M21 21.39, ADR-0454): bounds, surfaces (sections) with their
//! materials, and a surface's vertex streams (Unreal's `UStaticMesh::GetBounds`,
//! `GetNumSections`, `GetMaterial` and mesh description reads; Godot's `Mesh.get_aabb`,
//! `get_surface_count`, `surface_get_material` and `surface_get_arrays`), answered from the
//! import artifacts, which are fixed during play. M21 21.53 adds slot names and a model's nodes.

use concordia_core::math::{Mat4, Vec3};
use serde::{Deserialize, Serialize};

use crate::query::BonePose;
use crate::reference::AssetRef;

/// One surface (an Unreal section, a glTF primitive) of a mesh.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshSurface {
    /// The surface's own mesh (`asset:<id>#mesh/<name>/<part>`): what `mesh_arrays` reads and a
    /// `MeshRenderer` draws.
    pub mesh: AssetRef,
    /// The material the import gave it, if any.
    pub material: Option<AssetRef>,
    /// Vertex count.
    pub vertices: u32,
    /// Index count (three per triangle).
    pub indices: u32,
    /// Bounds' low corner, in the mesh's space.
    pub min: Vec3,
    /// Bounds' high corner.
    pub max: Vec3,
    /// Its slot name (M21 21.53; Unreal's `MaterialSlotName`, Godot's `surface_get_name`): the
    /// import's name for its material, empty for the default material.
    #[serde(default)]
    pub name: String,
}

/// One node of a model (M21 21.53): its name, parent and transforms, and the surfaces it draws
/// (Unreal's component `GetRelativeTransform`; Godot's imported `MeshInstance3D` nodes).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshNode {
    /// The node's name in the source file.
    pub name: String,
    /// Its parent node's name (none: the model's root).
    pub parent: Option<String>,
    /// Its transform relative to its parent.
    pub local: BonePose,
    /// Its transform within the model (relative to the model's root).
    pub model: BonePose,
    /// The surfaces it draws (their `mesh` references), in sub-asset order.
    pub surfaces: Vec<AssetRef>,
}

/// What a mesh reference holds: every surface, in sub-asset order, and their joint bounds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshInfo {
    /// Bounds' low corner (Godot's `get_aabb().position`).
    pub min: Vec3,
    /// Bounds' high corner.
    pub max: Vec3,
    /// The surfaces.
    pub surfaces: Vec<MeshSurface>,
    /// A model's nodes, parents before children (M21 21.53; empty for a lone mesh).
    #[serde(default)]
    pub nodes: Vec<MeshNode>,
}

impl MeshInfo {
    /// Bounds' size (Godot's `get_aabb().size`).
    pub fn size(&self) -> Vec3 {
        self.max - self.min
    }

    /// Bounds' centre (Unreal's `GetBounds().Origin`).
    pub fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    /// Info for `surfaces`, bounded by their union; `None` when there are none.
    pub fn of(surfaces: Vec<MeshSurface>) -> Option<Self> {
        let first = surfaces.first()?;
        let (min, max) = surfaces.iter().fold((first.min, first.max), |(lo, hi), s| {
            (lo.min(s.min), hi.max(s.max))
        });
        Some(Self {
            min,
            max,
            surfaces,
            nodes: Vec::new(),
        })
    }

    /// The surface whose slot name is `name` (Godot's `surface_find_by_name`), if any.
    pub fn surface_named(&self, name: &str) -> Option<&MeshSurface> {
        self.surfaces.iter().find(|s| s.name == name)
    }

    /// The node named `name`, if any.
    pub fn node(&self, name: &str) -> Option<&MeshNode> {
        self.nodes.iter().find(|n| n.name == name)
    }
}

/// One bind of a skin (M21 21.50): a joint by name and its bind pose (Godot's
/// `Skin.get_bind_name` / `get_bind_pose`; Unreal's reference pose, `GetRefPoseMatrix`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SkinBind {
    /// The joint's name (the bone `bone_transform` takes).
    pub name: String,
    /// The inverse bind matrix, column-major: mesh space to the bone's space (Godot's bind pose).
    pub inverse_bind: [f32; 16],
    /// The index of the nearest ancestor joint that is also bound, if any (M21 21.55; Unreal's
    /// `FReferenceSkeleton::GetParentIndex`, Godot's `Skeleton3D.get_bone_parent`).
    #[serde(default)]
    pub parent: Option<u32>,
}

impl SkinBind {
    /// The inverse bind matrix (Godot's `get_bind_pose`).
    pub fn bind_pose(&self) -> Mat4 {
        Mat4::from_cols_array(&self.inverse_bind)
    }

    /// The bone's rest in the mesh's space (Unreal's `GetRefPoseMatrix` in component space).
    pub fn ref_pose(&self) -> Mat4 {
        self.bind_pose().inverse()
    }
}

/// A skin's binds in joint-index order: the order of a mesh's `joints` stream.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SkinInfo {
    /// The binds.
    pub binds: Vec<SkinBind>,
}

impl SkinInfo {
    /// The index of bind `name` (Godot's `find_bone` over a skin), if any.
    pub fn find(&self, name: &str) -> Option<usize> {
        self.binds.iter().position(|b| b.name == name)
    }

    /// The parent bind of bind `i`, if `i` is a bind with a bound ancestor (Unreal's
    /// `GetParentIndex`).
    pub fn parent(&self, i: usize) -> Option<usize> {
        let p = self.binds.get(i)?.parent? as usize;
        (p < self.binds.len()).then_some(p)
    }
}
