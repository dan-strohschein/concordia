//! Reflected physics components (scene data).

use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::error::MeshError;
use crate::layers::{CollisionGroups, PhysicsLayer};

/// How a body moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum BodyKind {
    /// Never moves (ground, walls).
    Static,
    /// Moved by the simulation.
    #[default]
    Dynamic,
    /// Follows its `Transform`, pushing dynamic bodies.
    Kinematic,
}

/// A rigid body; needs a `Transform` and a `Collider` on the same entity (root entities only).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Physics", default)]
#[serde(default, deny_unknown_fields)]
pub struct RigidBody {
    /// Static, dynamic or kinematic.
    pub kind: BodyKind,
    /// Mass in kg (default: from the shape at 1000 kg/m³).
    #[reflect(range(min = 0.0, max = 1000000.0))]
    pub mass: Option<f32>,
    /// Friction coefficient.
    #[reflect(range(min = 0.0, max = 10.0))]
    pub friction: f32,
    /// Bounciness (0 = none, 1 = elastic).
    #[reflect(range(min = 0.0, max = 1.0))]
    pub restitution: f32,
    /// Linear velocity damping per second.
    #[reflect(range(min = 0.0, max = 100.0))]
    pub linear_damping: f32,
    /// Angular velocity damping per second.
    #[reflect(range(min = 0.0, max = 100.0))]
    pub angular_damping: f32,
    /// Multiplier on world gravity.
    #[reflect(range(min = -100.0, max = 100.0))]
    pub gravity_scale: f32,
    /// Continuous collision detection for fast bodies.
    pub ccd: bool,
    /// Axes it may not move or turn along (Unreal's Lock Rotation / DOF constraints; M21 21.78).
    #[serde(skip_serializing_if = "concordia_reflect::is_default")]
    pub locks: AxisLocks,
    /// Principal moments of inertia in kg m² (Unreal's inertia tensor override, Godot's
    /// `inertia`); an axis at 0 or less takes the shape's (default: all from the shape).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inertia: Option<Vec3>,
}

/// The axes a body's motion is locked on, in its local frame for rotation and the world's for
/// translation (M21 21.78).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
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

impl AxisLocks {
    /// Every rotation locked (Godot's `lock_rotation`, Unreal's Lock Rotation on all axes).
    pub const ROTATION: Self = Self {
        translation_x: false,
        translation_y: false,
        translation_z: false,
        rotation_x: true,
        rotation_y: true,
        rotation_z: true,
    };

    /// The locked axes as bits: 0-2 translation x, y, z; 3-5 rotation x, y, z.
    pub fn bits(self) -> u8 {
        [
            self.translation_x,
            self.translation_y,
            self.translation_z,
            self.rotation_x,
            self.rotation_y,
            self.rotation_z,
        ]
        .iter()
        .enumerate()
        .fold(0, |b, (i, on)| b | (u8::from(*on) << i))
    }
}

impl Default for RigidBody {
    fn default() -> Self {
        Self {
            kind: BodyKind::Dynamic,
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
}

impl RigidBody {
    /// A dynamic body with defaults.
    pub fn dynamic() -> Self {
        Self::default()
    }

    /// A static body with defaults.
    pub fn fixed() -> Self {
        Self {
            kind: BodyKind::Static,
            ..Self::default()
        }
    }
}

/// Checks a `ColliderShape::TriMesh` for a body of `kind`: the one validator for meshes (the
/// Jolt shim only asserts). Static and kinematic bodies only, at least one triangle, finite
/// vertices and indices in range.
pub fn check_triangle_mesh(
    vertices: &[Vec3],
    triangles: &[[u32; 3]],
    kind: BodyKind,
) -> Result<(), MeshError> {
    if kind == BodyKind::Dynamic {
        return Err(MeshError::Dynamic);
    }
    if triangles.is_empty() {
        return Err(MeshError::Empty);
    }
    if let Some(i) = vertices.iter().position(|v| !v.is_finite()) {
        return Err(MeshError::NonFinite(i));
    }
    let past = |t: &[u32; 3]| t.iter().copied().find(|&i| i as usize >= vertices.len());
    match triangles
        .iter()
        .enumerate()
        .find_map(|(n, t)| past(t).map(|i| (n, i)))
    {
        Some((triangle, index)) => Err(MeshError::IndexOutOfRange {
            triangle,
            index,
            vertices: vertices.len(),
        }),
        None => Ok(()),
    }
}

/// The most samples a height field has along a side.
pub const HEIGHT_FIELD_MAX: u32 = concordia_script_protocol::body::HEIGHT_FIELD_MAX;

/// Checks a `ColliderShape::HeightField` for a body of `kind` (static or kinematic, as a mesh):
/// 2 to [`HEIGHT_FIELD_MAX`] samples a side, `width × depth` finite heights and a positive cell.
pub fn check_height_field(
    width: u32,
    depth: u32,
    cell_size: f32,
    heights: &[f32],
    kind: BodyKind,
) -> Result<(), MeshError> {
    if kind == BodyKind::Dynamic {
        return Err(MeshError::Dynamic);
    }
    let side = 2..=HEIGHT_FIELD_MAX;
    let fits = side.contains(&width)
        && side.contains(&depth)
        && heights.len() == width as usize * depth as usize;
    if !fits {
        return Err(MeshError::HeightField {
            width,
            depth,
            heights: heights.len(),
        });
    }
    if !(cell_size.is_finite() && cell_size > 0.0) {
        return Err(MeshError::CellSize);
    }
    match heights.iter().position(|h| !h.is_finite()) {
        Some(i) => Err(MeshError::NonFinite(i)),
        None => Ok(()),
    }
}

/// A height field's triangle mesh: sample `(x, z)` (height `heights[z * width + x]`) at
/// `((x - (width - 1) / 2) · cell, h, (z - (depth - 1) / 2) · cell)`, centred on the origin as
/// Godot's `HeightMapShape3D`; two triangles per cell, wound to face +Y. Call after
/// [`check_height_field`].
pub fn height_field_mesh(
    width: u32,
    depth: u32,
    cell_size: f32,
    heights: &[f32],
) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    debug_assert_eq!(heights.len(), width as usize * depth as usize);
    let half = |n: u32| (n.saturating_sub(1)) as f32 * 0.5;
    let (hx, hz) = (half(width), half(depth));
    let vertices = (0..depth)
        .flat_map(|z| (0..width).map(move |x| (x, z)))
        .map(|(x, z)| {
            let h = heights[(z * width + x) as usize];
            Vec3::new((x as f32 - hx) * cell_size, h, (z as f32 - hz) * cell_size)
        })
        .collect();
    let at = |x: u32, z: u32| z * width + x;
    let triangles = (0..depth.saturating_sub(1))
        .flat_map(|z| (0..width.saturating_sub(1)).map(move |x| (x, z)))
        .flat_map(|(x, z)| {
            let (a, b, c, d) = (at(x, z), at(x, z + 1), at(x + 1, z), at(x + 1, z + 1));
            [[a, b, c], [c, b, d]]
        })
        .collect();
    (vertices, triangles)
}

/// A collision shape, centered on the entity (plus the collider's offset).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum ColliderShape {
    /// A box.
    Box {
        /// Half the size along each axis, in meters.
        half_extents: Vec3,
    },
    /// A sphere.
    Sphere {
        /// Radius in meters.
        radius: f32,
    },
    /// A Y-aligned capsule.
    Capsule {
        /// Half the height of the cylindrical part.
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
    /// The convex hull of points in body space (at least 4, not all in a plane; M8 8.0a).
    ConvexHull {
        /// The points.
        points: Vec<Vec3>,
    },
    /// Several convex hulls as one body (a fractured piece's cluster; M8 8.0a).
    Compound {
        /// Each part's points, in body space.
        parts: Vec<Vec<Vec3>>,
    },
    /// A triangle mesh in body space (static or kinematic bodies only: it has no volume; M5 5.4b).
    TriMesh {
        /// The vertices.
        vertices: Vec<Vec3>,
        /// Vertex indices, three per triangle, counter-clockwise seen from the front.
        triangles: Vec<[u32; 3]>,
    },
    /// A grid of heights (static or kinematic bodies only; M21 21.41): Unreal's landscape
    /// collision, Godot's `HeightMapShape3D`. Centred on the entity; collides as its triangle
    /// mesh ([`height_field_mesh`]).
    HeightField {
        /// Samples along X (2..=4096).
        width: u32,
        /// Samples along Z (2..=4096).
        depth: u32,
        /// Metres between samples.
        cell_size: f32,
        /// Heights in metres, row by row along X (`heights[z * width + x]`).
        heights: Vec<f32>,
    },
}

/// The shape a rigid body collides with. `Transform.scale` does not scale it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Physics", default)]
#[serde(deny_unknown_fields)]
pub struct Collider {
    /// Geometry.
    pub shape: ColliderShape,
    /// Collision layer (0..=15).
    #[serde(default)]
    #[reflect(range(min = 0.0, max = 15.0))]
    pub layer: PhysicsLayer,
    /// Detects overlaps (contact signals) without pushing anything.
    #[serde(default)]
    pub is_sensor: bool,
    /// Shape offset from the entity's origin, in local space.
    #[serde(default)]
    pub offset: Vec3,
    /// The shape's rotation in the entity's local space, about its offset (Unreal's shape
    /// element rotation; M21 21.78).
    #[serde(default, skip_serializing_if = "concordia_reflect::is_default")]
    pub rotation: Quat,
    /// Per-object collision groups on top of the layer pairs (M21 21.95; none: every group).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groups: Option<CollisionGroups>,
}

impl Default for Collider {
    /// A solid 1 m box.
    fn default() -> Self {
        Self::new(ColliderShape::Box {
            half_extents: Vec3::splat(0.5),
        })
    }
}

impl Collider {
    /// A point of the shape (shape space) in the entity's local space: turned by `rotation`,
    /// then moved by `offset`.
    pub fn local_point(&self, p: Vec3) -> Vec3 {
        self.offset + self.rotation * p
    }

    /// A solid collider on layer 0 with no offset.
    pub fn new(shape: ColliderShape) -> Self {
        Self {
            shape,
            layer: PhysicsLayer(0),
            is_sensor: false,
            offset: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            groups: None,
        }
    }
}

/// A walking character (Jolt CharacterVirtual): moved by `CharacterMotion`, feet at
/// `Transform.translation` plus `offset` turned by `Transform.rotation`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Physics", default)]
#[serde(default, deny_unknown_fields)]
pub struct CharacterController {
    /// Total capsule height in meters.
    #[reflect(range(min = 0.1, max = 100.0))]
    pub height: f32,
    /// Capsule radius in meters.
    #[reflect(range(min = 0.01, max = 50.0))]
    pub radius: f32,
    /// Steepest walkable slope in degrees.
    #[reflect(range(min = 1.0, max = 89.0))]
    pub max_slope_deg: f32,
    /// Tallest step it climbs, in meters.
    #[reflect(range(min = 0.0, max = 10.0))]
    pub step_height: f32,
    /// Collision layer (0..=15).
    #[reflect(range(min = 0.0, max = 15.0))]
    pub layer: PhysicsLayer,
    /// Where the capsule's feet are from the entity's origin, in its local axes (M21 21.95; turns
    /// with the body since 21.97; Unreal's capsule relative location, Godot's `CollisionShape3D`
    /// position): zero puts the feet at the origin. The capsule itself stays upright.
    #[serde(skip_serializing_if = "concordia_reflect::is_default")]
    pub offset: Vec3,
    /// Per-object collision groups on top of the layer pairs (M21 21.95; none: every group).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub groups: Option<CollisionGroups>,
}

impl Default for CharacterController {
    fn default() -> Self {
        Self {
            height: 1.8,
            radius: 0.3,
            max_slope_deg: 45.0,
            step_height: 0.3,
            layer: PhysicsLayer(0),
            offset: Vec3::ZERO,
            groups: None,
        }
    }
}

/// Desired horizontal velocity of a character this tick (gameplay writes it; y is ignored).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Physics", default)]
#[serde(default, deny_unknown_fields)]
pub struct CharacterMotion {
    /// Meters per second.
    pub velocity: Vec3,
}

/// Launches a character upward once at the next step (Unreal's `ACharacter::LaunchCharacter` on
/// Z, a jump); the step removes it. It flies, under gravity, until it lands.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Physics", default)]
#[serde(default, deny_unknown_fields)]
pub struct CharacterLaunch {
    /// Upward speed in meters per second (positive).
    #[reflect(range(min = 0.0, max = 1000.0))]
    pub speed: f32,
}

/// Moves a character by its owner's [`MoveInput`](crate::MoveInput)s (M22 22.3b): on the server and
/// standalone it steers the physics step, and on the owner's client it is predicted (with
/// `NetPredicted` and `[net.prediction]`). Without inputs, a predicted system may write
/// `CharacterMotion` itself and the client still predicts the move. A character without this
/// component is never predicted by the engine.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Physics", default)]
#[serde(default, deny_unknown_fields)]
pub struct CharacterMover {
    /// Speed at full input, in meters per second.
    #[reflect(replicated(owner_only), range(min = 0.0, max = 1000.0))]
    pub max_speed: f32,
    /// Upward speed of a jump in meters per second (0: it can't jump).
    #[reflect(replicated(owner_only), range(min = 0.0, max = 1000.0))]
    pub jump_speed: f32,
    /// Seconds the last input still counts for. Play state; never author it.
    #[serde(skip_serializing_if = "concordia_reflect::is_default")]
    pub input_left: f32,
}

impl Default for CharacterMover {
    fn default() -> Self {
        Self {
            max_speed: 5.0,
            jump_speed: 4.5,
            input_left: 0.0,
        }
    }
}

/// How a character is supported (Jolt's ground state; Unreal's walking and falling modes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Physics")]
pub enum GroundState {
    /// Standing on walkable ground (Unreal's `IsMovingOnGround`).
    OnGround,
    /// Touching ground too steep to walk on: it slides.
    OnSteepGround,
    /// Touching something that can't hold it.
    NotSupported,
    /// Touching nothing below (Unreal's `IsFalling`).
    #[default]
    InAir,
}

/// A character's contacts after its last move, written by the physics step (M21 21.27): Unreal's
/// movement mode and `CurrentFloor`, Godot's `is_on_floor`, `get_floor_normal`, `is_on_wall`,
/// `get_wall_normal`, `is_on_ceiling` and `get_real_velocity`. Play state; never author it.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Physics", default)]
#[serde(default, deny_unknown_fields)]
pub struct CharacterState {
    /// How it is supported.
    #[reflect(replicated)]
    pub ground: GroundState,
    /// Whether it stands on walkable ground (`ground` is `OnGround`).
    #[reflect(replicated)]
    pub on_floor: bool,
    /// The normal of the ground it touches (zero in the air).
    pub floor_normal: Vec3,
    /// The entity it stands on, if any.
    pub floor: Option<EntityId>,
    /// Whether it touches a surface too steep to stand on that isn't overhead.
    pub on_wall: bool,
    /// That surface's normal (zero without one).
    pub wall_normal: Vec3,
    /// Whether it touches something overhead.
    pub on_ceiling: bool,
    /// The velocity it moved with, after sliding (meters per second).
    #[reflect(replicated(tolerance = 0.05))]
    pub velocity: Vec3,
}

/// Asks for [`crate::ContactImpact`] signals on this entity for contacts that begin at least
/// `min_strength` hard (N·s; M8 8.0b). Breakables use it; nothing else pays for it.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Physics", default)]
#[serde(deny_unknown_fields)]
pub struct ContactReports {
    /// The weakest impact reported (N·s, at least 0).
    #[reflect(range(min = 0.0, max = 100000.0))]
    pub min_strength: f32,
}

impl ContactReports {
    /// Reports impacts at least `min_strength` hard; it must be finite and not negative.
    pub fn new(min_strength: f32) -> Result<Self, crate::PhysicsError> {
        match min_strength.is_finite() && min_strength >= 0.0 {
            true => Ok(Self { min_strength }),
            false => Err(crate::PhysicsError::Invalid(format!(
                "min_strength must be finite and at least 0, got {min_strength}"
            ))),
        }
    }
}

/// A one-shot push on a dynamic body (M8 8.4b): applied at the start of the next physics step,
/// then removed. Velocity is read only when a body is made, so this is how to push a live one.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Physics", default)]
#[serde(deny_unknown_fields)]
pub struct Impulse {
    /// Linear impulse at the centre of mass (N·s).
    pub linear: Vec3,
    /// Angular impulse (N·m·s).
    pub angular: Vec3,
}

/// A one-shot request to put a body to sleep at the next physics step (M8 8.4b); removed once
/// done. A contact or an impulse wakes it again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Physics", default)]
#[serde(deny_unknown_fields)]
pub struct Sleep {}

/// Takes the entity's body out of the physics world while present (M8 8.4b); removing it puts
/// the body back where it was, with its `Velocity`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Physics", default)]
#[serde(deny_unknown_fields)]
pub struct PhysicsDisabled {}
