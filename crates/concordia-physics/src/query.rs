//! Gameplay scene queries (M21 21.27): traces (a line, or a sphere, capsule or box swept) and
//! overlaps, filtered by layers, body kinds and ignored entities. Unreal's `LineTrace*ByChannel`,
//! `Sweep*ByChannel` and `OverlapMultiByChannel`; Godot's `intersect_ray` and `intersect_shape`.

use std::collections::BTreeSet;

use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use jolt_sys as j;

use crate::error::PhysicsError;
use crate::layers::LayerMask;

/// A query's shape (Unreal's `FCollisionShape`): a line, or a primitive swept or overlapped.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum QueryShape {
    /// A ray (traces only).
    Line,
    /// A sphere.
    Sphere {
        /// Radius in meters.
        radius: f32,
    },
    /// A Y-up capsule.
    Capsule {
        /// Half the height of its cylinder part.
        half_height: f32,
        /// Radius in meters.
        radius: f32,
    },
    /// A box.
    Box {
        /// Half its size on each axis.
        half_extents: Vec3,
    },
}

impl QueryShape {
    /// The shim's kind and dims; an error names a size that isn't positive and finite.
    fn raw(&self) -> Result<(j::CjShapeKind, [f32; 3]), PhysicsError> {
        let (kind, dims, used) = match *self {
            Self::Line => return Err(invalid("a line has no volume to sweep or overlap")),
            Self::Sphere { radius } => (j::CjShapeKind::CJ_SHAPE_SPHERE, [radius, 0.0, 0.0], 1),
            Self::Capsule {
                half_height,
                radius,
            } => (
                j::CjShapeKind::CJ_SHAPE_CAPSULE,
                [half_height, radius, 0.0],
                2,
            ),
            Self::Box { half_extents } => {
                (j::CjShapeKind::CJ_SHAPE_BOX, half_extents.to_array(), 3)
            }
        };
        match dims[..used].iter().all(|d| d.is_finite() && *d > 0.0) {
            true => Ok((kind, dims)),
            false => Err(invalid(format!(
                "query shape sizes must be positive, got {self:?}"
            ))),
        }
    }

    /// The shim's posed shape.
    pub(crate) fn posed(&self, at: Vec3, rotation: Quat) -> Result<j::CjQueryShape, PhysicsError> {
        let (kind, dims) = self.raw()?;
        check_point("position", at)?;
        if !rotation.is_finite() || rotation.length_squared() < 1e-12 {
            return Err(invalid(format!(
                "the rotation must be finite and non-zero, got {rotation}"
            )));
        }
        Ok(j::CjQueryShape {
            kind,
            dims,
            position: at.to_array(),
            rotation: rotation.normalize().to_array(),
        })
    }
}

/// Which bodies a query sees: Unreal's object types (`layers`) and `FCollisionQueryParams`
/// ignored actors; Godot's `collision_mask` (`groups`), `exclude`, `collide_with_bodies` and
/// `collide_with_areas`. Each body has one collision shape, so simple and complex traces agree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryFilter {
    /// Layers it sees.
    pub layers: LayerMask,
    /// Per-object groups it sees (M21 21.97, Godot's 32-bit query `collision_mask`): an object
    /// with [`CollisionGroups`](crate::CollisionGroups) is seen when one of its `member` groups is
    /// here; one without is in every group.
    pub groups: u32,
    /// Entities it never hits.
    pub ignore: Vec<EntityId>,
    /// Whether it sees bodies that aren't sensors.
    pub solids: bool,
    /// Whether it sees sensors (trigger volumes).
    pub sensors: bool,
    /// Whether it sees characters' capsules.
    pub characters: bool,
    /// The player whose view it answers for (M22 22.3c, ADR-0462): on a server, moving bodies and
    /// characters are found where that player saw them, but for the player's own. Standalone and
    /// on a client it changes nothing. Only [`PhysicsQueries`](crate::PhysicsQueries) takes it.
    pub seen_by: Option<u16>,
}

impl Default for QueryFilter {
    /// Every layer, solids and characters, nothing ignored (Godot's query defaults).
    fn default() -> Self {
        Self {
            layers: LayerMask::ALL,
            groups: u32::MAX,
            ignore: Vec::new(),
            solids: true,
            sensors: false,
            characters: true,
            seen_by: None,
        }
    }
}

/// A trace: `shape` moved from `from` to `to` turned by `rotation`; the nearest hit, or with
/// `multi` the nearest hit on every body, by distance then entity.
#[derive(Debug, Clone, PartialEq)]
pub struct Trace {
    /// What moves.
    pub shape: QueryShape,
    /// Where it starts.
    pub from: Vec3,
    /// Where it ends.
    pub to: Vec3,
    /// The shape's rotation (ignored for lines).
    pub rotation: Quat,
    /// What it sees.
    pub filter: QueryFilter,
    /// Every body's nearest hit, not only the nearest.
    pub multi: bool,
}

impl Trace {
    /// A line trace from `from` to `to` with the default filter, nearest hit only.
    pub fn line(from: Vec3, to: Vec3) -> Self {
        Self {
            shape: QueryShape::Line,
            from,
            to,
            rotation: Quat::IDENTITY,
            filter: QueryFilter::default(),
            multi: false,
        }
    }

    /// Its direction times its length; an error if the ends aren't finite or are the same.
    pub(crate) fn delta(&self) -> Result<Vec3, PhysicsError> {
        check_point("start", self.from)?;
        check_point("end", self.to)?;
        let delta = self.to - self.from;
        match delta.length_squared() > 1e-12 {
            true => Ok(delta),
            false => Err(invalid("a trace needs distinct start and end points")),
        }
    }
}

/// `ignore`'s entities as the shim's sorted user ids, through `user_of`.
pub(crate) fn ignored_users(
    ignore: &[EntityId],
    user_of: impl Fn(EntityId) -> Vec<u64>,
) -> Vec<u64> {
    let set: BTreeSet<u64> = ignore.iter().flat_map(|e| user_of(*e)).collect();
    set.into_iter().collect()
}

fn check_point(name: &str, p: Vec3) -> Result<(), PhysicsError> {
    match p.is_finite() && p.abs().max_element() < 1.0e6 {
        true => Ok(()),
        false => Err(invalid(format!(
            "the {name} must be finite and within 1e6 m, got {p}"
        ))),
    }
}

fn invalid(message: impl Into<String>) -> PhysicsError {
    PhysicsError::Invalid(message.into())
}
