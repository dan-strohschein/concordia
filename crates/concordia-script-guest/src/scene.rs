//! The engine components a module needs to show what it makes, mirrored field for field (ADR-0062:
//! a value crosses as the engine type's wire layout, which comes from its shape).

use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// The engine's `Name`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "Name")]
#[serde(transparent)]
pub struct Name(pub String);

/// The engine's `Transform` (local to `Parent`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "Transform")]
pub struct Transform {
    /// Position in metres.
    pub translation: Vec3,
    /// Orientation.
    pub rotation: Quat,
    /// Per-axis scale.
    pub scale: Vec3,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }
}

/// The engine's `Parent`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "Parent")]
#[serde(transparent)]
pub struct Parent(pub EntityId);

/// The engine's `Mobility` (a shadow-cache hint).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "Mobility")]
pub enum Mobility {
    /// By motion.
    #[default]
    Auto,
    /// Static.
    Static,
    /// Movable.
    Movable,
}

/// The engine's `MeshRenderer`, its asset references as text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "MeshRenderer")]
pub struct MeshRenderer {
    /// The mesh.
    pub mesh: String,
    /// The material.
    pub material: String,
    /// Casts shadows.
    pub cast_shadows: bool,
    /// Mobility hint.
    pub mobility: Mobility,
}

impl MeshRenderer {
    /// Draws `mesh` with `material`, casting shadows, mobility by motion.
    pub fn new(mesh: impl Into<String>, material: impl Into<String>) -> Self {
        Self {
            mesh: mesh.into(),
            material: material.into(),
            cast_shadows: true,
            mobility: Mobility::Auto,
        }
    }
}

/// The engine's `Skinned` (M21 21.50): the skin deforming the entity's mesh, which
/// [`RunCtx::mesh_skin`](crate::RunCtx::mesh_skin) reads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "Skinned")]
#[serde(deny_unknown_fields)]
pub struct Skinned {
    /// The skin sub-asset (`asset:<id>#skin/<index>`).
    pub skin: concordia_script_protocol::AssetRef,
}

/// The engine's `CullBounds` (M21 21.100): an entity's own culling bounds (Godot's
/// `extra_cull_margin` and `custom_aabb`): `custom_min`..`custom_max` replaces each mesh's bounds
/// unless both are zero, then `margin` grows them.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "CullBounds")]
#[serde(default, deny_unknown_fields)]
pub struct CullBounds {
    /// Added to every side of the bounds, in the mesh's own units (0 or more).
    pub margin: f32,
    /// The custom bounds' least corner.
    pub custom_min: Vec3,
    /// The custom bounds' greatest corner.
    pub custom_max: Vec3,
}

/// The engine's `LodBias` (M21 21.89): how long an entity's meshes keep detail with distance
/// (Godot's `lod_bias`): above 1 keeps it farther, below 1 drops it sooner, 0 the coarsest.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "LodBias")]
#[serde(deny_unknown_fields)]
pub struct LodBias {
    /// The bias (0 or more; 1 is neutral).
    pub bias: f32,
}
