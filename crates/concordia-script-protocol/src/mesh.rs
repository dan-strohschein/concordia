//! Imported mesh reads for scripts (M21 21.39, ADR-0454): bounds, surfaces (sections) with their
//! materials, and a surface's vertex streams (Unreal's `UStaticMesh::GetBounds`,
//! `GetNumSections`, `GetMaterial` and mesh description reads; Godot's `Mesh.get_aabb`,
//! `get_surface_count`, `surface_get_material` and `surface_get_arrays`), answered from the
//! import artifacts, which are fixed during play.

use concordia_core::math::{Mat4, Vec3};
use serde::{Deserialize, Serialize};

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
        Some(Self { min, max, surfaces })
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
}
