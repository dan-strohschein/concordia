//! Where things are drawn when that isn't where the simulation has them (M22 22.3a).

use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, Quat, Vec3};
use concordia_reflect::Reflect;
use concordia_terra::World;
use serde::{Deserialize, Serialize};

use super::follow::drawn_shift;
use super::{Parent, Transform, WorldTransforms, world_matrix_with, world_transforms_with};

/// Where an entity is drawn relative to its `Transform`, in the same space: what is left to fade
/// out of a jump the simulation made at once (M22 22.3a, a corrected prediction). Its children are
/// drawn with it. Presentation-only: never hashed, never replicated.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Core", default, presentation)]
#[serde(deny_unknown_fields)]
pub struct PresentedOffset {
    /// Added to the translation (meters).
    pub translation: Vec3,
    /// Applied after the rotation.
    pub rotation: Quat,
}

impl PresentedOffset {
    /// The offset that draws something now at `to` where it was, at `from`.
    pub fn between(from: &Transform, to: &Transform) -> Self {
        Self {
            translation: from.translation - to.translation,
            rotation: (from.rotation * to.rotation.inverse()).normalize(),
        }
    }

    /// `transform` as drawn.
    pub fn apply(&self, transform: &Transform) -> Transform {
        Transform {
            translation: transform.translation + self.translation,
            rotation: (self.rotation * transform.rotation).normalize(),
            scale: transform.scale,
        }
    }

    /// The offset with `share` (0 to 1) of it left.
    pub fn faded(&self, share: f32) -> Self {
        Self {
            translation: self.translation * share,
            rotation: Quat::IDENTITY.slerp(self.rotation, share),
        }
    }
}

/// `id`'s `Transform` as drawn: with its [`PresentedOffset`], if it has one, and that of what it
/// follows ([`super::Follow`]).
pub fn drawn_transform(world: &World, id: EntityId) -> Option<Transform> {
    let mut t = offset_transform(world, id)?;
    t.translation += drawn_shift(world, id);
    Some(t)
}

/// `id`'s `Transform` with its own [`PresentedOffset`].
pub(super) fn offset_transform(world: &World, id: EntityId) -> Option<Transform> {
    let t = world.get::<Transform>(id)?;
    Some(match world.get::<PresentedOffset>(id) {
        Some(offset) => offset.apply(t),
        None => *t,
    })
}

/// One entity's world matrix as drawn (`None` without a `Transform`); ancestors' offsets count.
pub fn drawn_world_transform(world: &World, id: EntityId) -> Option<Mat4> {
    world_matrix_with(id, &|e| drawn_transform(world, e), &|e| {
        world.get::<Parent>(e).map(|p| p.0)
    })
}

/// Every entity's world matrix as drawn, by the rules of [`super::world_transforms`].
pub fn drawn_world_transforms(world: &World) -> WorldTransforms {
    world_transforms_with(world, &|id| drawn_transform(world, id))
}
