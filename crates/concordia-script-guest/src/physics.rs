//! The engine's rigid-body components, mirrored field for field (ADR-0062), so a module gives what
//! it builds collision (M21 21.41, ADR-0456): Unreal's `UProceduralMeshComponent` with
//! `bUseComplexAsSimpleCollision` (a static triangle mesh from the render mesh), landscape
//! height-field collision, and simple shapes; Godot's `StaticBody3D` with a `CollisionShape3D`
//! made in code (`ConcavePolygonShape3D.set_faces`, `HeightMapShape3D.map_data`,
//! `BoxShape3D`, `ConvexPolygonShape3D`) and `MeshInstance3D.create_trimesh_collision`.
//! Inserting a new `Collider` rebuilds a static body, so collision follows a regenerated mesh.

use concordia_core::math::{Quat, Vec3};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use concordia_script_protocol::asset::MeshArrays;
use concordia_script_protocol::body::HEIGHT_FIELD_MAX;

/// The engine's `BodyKind`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "BodyKind")]
pub enum BodyKind {
    /// Never moves.
    Static,
    /// Moved by the simulation.
    #[default]
    Dynamic,
    /// Follows its `Transform`.
    Kinematic,
}

/// The engine's `RigidBody` (needs a `Transform` and a `Collider`; root entities only).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "RigidBody")]
pub struct RigidBody {
    /// Static, dynamic or kinematic.
    pub kind: BodyKind,
    /// Mass in kg (default: from the shape).
    pub mass: Option<f32>,
    /// Friction coefficient.
    pub friction: f32,
    /// Bounciness.
    pub restitution: f32,
    /// Linear damping per second.
    pub linear_damping: f32,
    /// Angular damping per second.
    pub angular_damping: f32,
    /// Multiplier on gravity.
    pub gravity_scale: f32,
    /// Continuous collision detection.
    pub ccd: bool,
    /// Axes it may not move or turn along (left out of scene text when none).
    #[serde(default, skip_serializing_if = "concordia_reflect::is_default")]
    pub locks: AxisLocks,
    /// Principal moments of inertia in kg m² (an axis at 0 or less: the shape's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inertia: Option<Vec3>,
}

/// The engine's `AxisLocks`: translation in world axes, rotation in local axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "AxisLocks")]
pub struct AxisLocks {
    /// No motion along world X.
    pub translation_x: bool,
    /// No motion along world Y.
    pub translation_y: bool,
    /// No motion along world Z.
    pub translation_z: bool,
    /// No turning about X.
    pub rotation_x: bool,
    /// No turning about Y.
    pub rotation_y: bool,
    /// No turning about Z.
    pub rotation_z: bool,
}

impl RigidBody {
    /// A body of `kind` with the engine's defaults.
    pub fn of(kind: BodyKind) -> Self {
        Self {
            kind,
            mass: None,
            friction: 0.5,
            restitution: 0.0,
            linear_damping: 0.05,
            angular_damping: 0.05,
            gravity_scale: 1.0,
            ccd: false,
            locks: AxisLocks::default(),
            inertia: None,
        }
    }

    /// A static body (Godot's `StaticBody3D`).
    pub fn fixed() -> Self {
        Self::of(BodyKind::Static)
    }
}

/// The engine's `PhysicsLayer` (0..=15; which layers collide is the project's layer matrix,
/// which an import builds from Godot's layers and masks).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "PhysicsLayer")]
#[serde(transparent)]
pub struct PhysicsLayer(pub u8);

/// The engine's `CollisionGroups` (M21 21.95): the groups an object is in and the groups it scans.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "CollisionGroups")]
pub struct CollisionGroups {
    /// The groups it is in, bit `n` for group `n`.
    pub member: u32,
    /// The groups it scans.
    pub mask: u32,
}

/// The engine's `ColliderShape`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ColliderShape")]
pub enum ColliderShape {
    /// A box of these half extents.
    Box {
        /// Half sizes.
        half_extents: Vec3,
    },
    /// A sphere.
    Sphere {
        /// Radius.
        radius: f32,
    },
    /// A Y-aligned capsule.
    Capsule {
        /// Half the cylinder's height.
        half_height: f32,
        /// Radius.
        radius: f32,
    },
    /// A Y-aligned cylinder.
    Cylinder {
        /// Half the height.
        half_height: f32,
        /// Radius.
        radius: f32,
    },
    /// The convex hull of points (at least 4, not flat).
    ConvexHull {
        /// The points.
        points: Vec<Vec3>,
    },
    /// Several convex hulls.
    Compound {
        /// Each part's points.
        parts: Vec<Vec<Vec3>>,
    },
    /// A triangle mesh (static or kinematic bodies only).
    TriMesh {
        /// The vertices.
        vertices: Vec<Vec3>,
        /// Indices, three per triangle, counter-clockwise from the front.
        triangles: Vec<[u32; 3]>,
    },
    /// A grid of heights centred on the entity (static or kinematic bodies only).
    HeightField {
        /// Samples along X.
        width: u32,
        /// Samples along Z.
        depth: u32,
        /// Metres between samples.
        cell_size: f32,
        /// Heights, row by row along X (`heights[z * width + x]`).
        heights: Vec<f32>,
    },
}

impl ColliderShape {
    /// A triangle mesh from a mesh's positions and indices (Unreal's complex-as-simple
    /// collision, Godot's `create_trimesh_collision`).
    pub fn tri_mesh(mesh: &MeshArrays) -> Result<Self, String> {
        if mesh.indices.is_empty() || !mesh.indices.len().is_multiple_of(3) {
            return Err(format!(
                "a collision mesh needs whole triangles, got {} indices",
                mesh.indices.len()
            ));
        }
        Ok(Self::TriMesh {
            vertices: mesh
                .positions
                .iter()
                .map(|p| Vec3::from_array(*p))
                .collect(),
            triangles: mesh.indices.as_chunks::<3>().0.to_vec(),
        })
    }

    /// A triangle mesh from a flat list of corners, three per face (Godot's
    /// `ConcavePolygonShape3D.set_faces`).
    pub fn from_faces(faces: &[Vec3]) -> Result<Self, String> {
        if faces.is_empty() || !faces.len().is_multiple_of(3) {
            return Err(format!(
                "faces come three corners at a time, got {} corners",
                faces.len()
            ));
        }
        let count = u32::try_from(faces.len()).map_err(|_| "too many faces".to_owned())?;
        Ok(Self::TriMesh {
            vertices: faces.to_vec(),
            triangles: (0..count / 3)
                .map(|t| [3 * t, 3 * t + 1, 3 * t + 2])
                .collect(),
        })
    }

    /// The convex hull of a mesh's positions (Godot's `create_convex_collision`).
    pub fn convex_hull(mesh: &MeshArrays) -> Self {
        Self::ConvexHull {
            points: mesh
                .positions
                .iter()
                .map(|p| Vec3::from_array(*p))
                .collect(),
        }
    }

    /// A height field (Godot's `HeightMapShape3D` with `map_width`, `map_depth`, `map_data`;
    /// Godot's cells are 1 m, scaled by the node: pass the scale as `cell_size` and scale the
    /// heights by its Y).
    pub fn height_field(
        width: u32,
        depth: u32,
        cell_size: f32,
        heights: Vec<f32>,
    ) -> Result<Self, String> {
        let side = 2..=HEIGHT_FIELD_MAX;
        let fits = side.contains(&width)
            && side.contains(&depth)
            && heights.len() == width as usize * depth as usize;
        match fits && cell_size.is_finite() && cell_size > 0.0 {
            true => Ok(Self::HeightField {
                width,
                depth,
                cell_size,
                heights,
            }),
            false => Err(format!(
                "a height field needs 2..={HEIGHT_FIELD_MAX} samples a side, width × depth \
                 heights and a positive cell size; got {width} × {depth} with {} heights, cell \
                 {cell_size}",
                heights.len()
            )),
        }
    }
}

/// The engine's `Collider`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "Collider")]
pub struct Collider {
    /// Geometry.
    pub shape: ColliderShape,
    /// Collision layer (0..=15).
    pub layer: PhysicsLayer,
    /// Detects overlaps without pushing.
    pub is_sensor: bool,
    /// Offset from the entity's origin.
    pub offset: Vec3,
    /// The shape's rotation about its offset (left out of scene text when identity).
    #[serde(default, skip_serializing_if = "concordia_reflect::is_default")]
    pub rotation: Quat,
    /// Per-object collision groups (none: every group).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groups: Option<CollisionGroups>,
}

impl Collider {
    /// A solid collider of `shape` on `layer`.
    pub fn new(shape: ColliderShape, layer: u8) -> Self {
        Self {
            shape,
            layer: PhysicsLayer(layer),
            is_sensor: false,
            offset: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            groups: None,
        }
    }
}
