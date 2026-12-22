//! Meshes a source holds as data rather than as model files (since 1.9): parametric primitives
//! and vertex arrays, which lowering writes as generated GLBs (one per surface); and an imported
//! model's mesh named by its surfaces (since 1.19), drawn surface by surface like the others.

use concordia_assets::Primitive;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::id::IxId;

/// A node's own culling bounds (since 1.68; Godot's `extra_cull_margin` and `custom_aabb`):
/// `custom`'s min and max corners (about the node, document units) replace its meshes' bounds,
/// then `margin` grows them.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxCullBounds {
    /// Added to every side of the bounds.
    #[serde(default)]
    pub margin: f64,
    /// The bounds' min and max corners, replacing the meshes' own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom: Option<[[f64; 3]; 2]>,
}

/// A mesh in the document; components name it by `id` in `IxMeshRef.asset`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxMesh {
    /// Source-stable id.
    pub id: IxId,
    /// Display name.
    pub name: String,
    /// Its geometry.
    pub geometry: IxMeshGeometry,
}

/// How a mesh's geometry is given.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum IxMeshGeometry {
    /// A parametric primitive (one surface), laid out along the document's axes.
    Primitive {
        /// The shape.
        shape: Primitive,
        /// Turned inside out.
        #[serde(default)]
        flip_faces: bool,
    },
    /// Vertex arrays, one entry per surface (in document space).
    Surfaces(Vec<IxMeshSurface>),
    /// An imported model's mesh: each surface is a sub-asset of `asset` (since 1.19).
    Model {
        /// The model file.
        asset: IxId,
        /// Each surface's sub-path in it, in order.
        surfaces: Vec<String>,
    },
}

/// One surface's triangles (document space; triangles counter-clockwise from outside).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxMeshSurface {
    /// Positions.
    pub positions: Vec<[f32; 3]>,
    /// Unit normals (empty: computed from the triangles).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub normals: Vec<[f32; 3]>,
    /// Tangents, xyz and the bitangent sign (empty: MikkTSpace).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tangents: Vec<[f32; 4]>,
    /// First UV set, V down (empty: zeros).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uv0: Vec<[f32; 2]>,
    /// Second UV set.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub uv1: Vec<[f32; 2]>,
    /// Linear vertex colours.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub colors: Vec<[f32; 4]>,
    /// Four joint indices per vertex.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub joints: Vec<[u16; 4]>,
    /// Four joint weights per vertex.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub weights: Vec<[f32; 4]>,
    /// Triangle list.
    pub indices: Vec<u32>,
    /// Give it levels of detail (the source drew coarser levels with distance; since 1.61).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub generate_lods: bool,
}
