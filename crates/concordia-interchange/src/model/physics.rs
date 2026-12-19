//! Collision shapes, bodies, physics materials and project physics settings.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::document::IxMeshRef;
use crate::id::IxId;

/// A trigger's overlap reporting (since 1.33, M21 21.38): Unreal's Generate Overlap Events on a
/// trigger shape, Godot's `Area3D` `monitoring` and `monitorable`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxOverlapEvents {
    /// Reports what enters and leaves it.
    #[serde(default = "yes")]
    pub monitoring: bool,
    /// Other monitoring triggers see it.
    #[serde(default = "yes")]
    pub monitorable: bool,
}

impl Default for IxOverlapEvents {
    fn default() -> Self {
        Self {
            monitoring: true,
            monitorable: true,
        }
    }
}

fn yes() -> bool {
    true
}

/// A collision shape on a node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxCollider {
    /// Geometry.
    pub shape: IxShape,
    /// Offset from the node, in document units.
    #[serde(default)]
    pub offset: [f64; 3],
    /// Detects overlaps without pushing.
    #[serde(default)]
    pub is_sensor: bool,
    /// The physics material.
    #[serde(default)]
    pub material: Option<IxId>,
    /// The shape's rotation about its offset, [x, y, z, w] (since 1.54; identity when left out).
    #[serde(default = "identity", skip_serializing_if = "is_identity")]
    pub rotation: [f64; 4],
}

/// The identity rotation.
pub const IDENTITY_ROTATION: [f64; 4] = [0.0, 0.0, 0.0, 1.0];

fn identity() -> [f64; 4] {
    IDENTITY_ROTATION
}

fn is_identity(q: &[f64; 4]) -> bool {
    *q == IDENTITY_ROTATION
}

/// Collision geometry (lengths in document units).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum IxShape {
    /// A box.
    Box {
        /// Half the size along each axis.
        half_extents: [f64; 3],
    },
    /// A sphere.
    Sphere {
        /// Radius.
        radius: f64,
    },
    /// A capsule along a local axis.
    Capsule {
        /// Radius.
        radius: f64,
        /// Half the height of the cylindrical part.
        half_height: f64,
        /// The local axis it runs along.
        axis: IxShapeAxis,
    },
    /// The convex hull of a mesh.
    ConvexMesh {
        /// The mesh.
        mesh: IxMeshRef,
    },
    /// A triangle mesh (static only).
    TriMesh {
        /// The mesh.
        mesh: IxMeshRef,
    },
    /// A cylinder along a local axis (since 1.2).
    Cylinder {
        /// Radius.
        radius: f64,
        /// Half the height.
        half_height: f64,
        /// The local axis it runs along.
        axis: IxShapeAxis,
    },
    /// The convex hull of points in the node's space (since 1.2).
    ConvexPoints {
        /// The points.
        points: Vec<[f64; 3]>,
    },
    /// A triangle soup in the node's space, counter-clockwise seen from the front (since 1.2).
    Triangles {
        /// The vertices.
        vertices: Vec<[f64; 3]>,
        /// Vertex indices, three per triangle.
        indices: Vec<[u32; 3]>,
    },
    /// A terrain's heightfield.
    Heightfield {
        /// The terrain node.
        terrain: IxId,
    },
}

/// A local axis of a shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum IxShapeAxis {
    /// X.
    X,
    /// Y.
    Y,
    /// Z.
    Z,
}

/// A rigid body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxBody {
    /// How it moves.
    pub kind: IxBodyKind,
    /// Mass in kg (none: from the shape).
    #[serde(default)]
    pub mass: Option<f64>,
    /// Linear damping per second.
    #[serde(default)]
    pub linear_damping: f64,
    /// Angular damping per second.
    #[serde(default)]
    pub angular_damping: f64,
    /// Multiplier on gravity.
    #[serde(default = "one")]
    pub gravity_scale: f64,
    /// Continuous collision detection.
    #[serde(default)]
    pub ccd: bool,
    /// Axes it may not move along, world X, Y, Z (since 1.54; Unreal's Lock Position).
    #[serde(default, skip_serializing_if = "is_unlocked")]
    pub lock_translation: [bool; 3],
    /// Axes it may not turn about, local X, Y, Z (since 1.54; Unreal's Lock Rotation).
    #[serde(default, skip_serializing_if = "is_unlocked")]
    pub lock_rotation: [bool; 3],
    /// Principal moments of inertia in kg times document units squared; an axis at 0 or less
    /// takes the shape's (since 1.54; none: all from the shape).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inertia: Option<[f64; 3]>,
}

fn is_unlocked(axes: &[bool; 3]) -> bool {
    *axes == [false; 3]
}

fn one() -> f64 {
    1.0
}

/// How a body moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum IxBodyKind {
    /// Never moves.
    Static,
    /// Simulated.
    Dynamic,
    /// Moved by its transform.
    Kinematic,
    /// A character controller (Godot `CharacterBody3D`, Unity `CharacterController`).
    Character,
}

/// Friction and bounciness.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxPhysicsMaterial {
    /// Source-stable id.
    pub id: IxId,
    /// Friction coefficient.
    pub friction: f64,
    /// Restitution 0..1.
    pub restitution: f64,
    /// How two frictions combine.
    #[serde(default)]
    pub friction_combine: IxCombine,
    /// How two restitutions combine.
    #[serde(default)]
    pub restitution_combine: IxCombine,
}

/// How two materials' values combine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum IxCombine {
    /// The engine's own rule.
    #[default]
    Default,
    /// The average.
    Average,
    /// The smaller.
    Minimum,
    /// The larger.
    Maximum,
    /// The product.
    Multiply,
}

/// Project-wide physics settings.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxPhysicsSettings {
    /// Gravity in document units per second squared (none: the engine's).
    #[serde(default)]
    pub gravity: Option<[f64; 3]>,
    /// Layer names by index.
    #[serde(default)]
    pub layer_names: Vec<String>,
    /// Pairs of layers that collide.
    #[serde(default)]
    pub layer_pairs: Vec<[u32; 2]>,
    /// Physics materials.
    #[serde(default)]
    pub materials: Vec<IxPhysicsMaterial>,
    /// Fixed step in seconds (none: the engine's).
    #[serde(default)]
    pub fixed_timestep: Option<f64>,
}
