//! An entity's own culling bounds (M21 21.100, ADR-0535): Godot's `GeometryInstance3D`
//! `extra_cull_margin` and `custom_aabb`, Unreal's per-component bounds scale and extension. A
//! mesh whose material moves its vertices without a bound is culled by these, as in Godot.

use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// Overrides how an entity's meshes are culled: `custom` (its min and max corners, in the mesh's
/// own units) replaces each mesh's bounds unless both corners are zero (Godot's "an AABB with all
/// fields 0 is the mesh's own"), then `margin` grows the bounds on every side.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Rendering", default, validate = Self::validate)]
#[serde(default, deny_unknown_fields)]
pub struct CullBounds {
    /// Added to every side of the bounds, in the mesh's own units (0 or more).
    #[reflect(range(min = 0.0, max = 100000.0))]
    pub margin: f32,
    /// The custom bounds' least corner.
    pub custom_min: Vec3,
    /// The custom bounds' greatest corner.
    pub custom_max: Vec3,
}

impl CullBounds {
    /// Refuses a negative or non-finite margin, non-finite corners or a min above its max.
    pub fn validate(&self) -> Result<(), String> {
        if !(self.margin.is_finite() && self.margin >= 0.0) {
            return Err(format!(
                "cull margin {} must be finite and 0 or more",
                self.margin
            ));
        }
        let (lo, hi) = (self.custom_min, self.custom_max);
        if !(lo.is_finite() && hi.is_finite()) || lo.cmpgt(hi).any() {
            return Err(format!(
                "custom bounds {lo:?}..{hi:?} must be finite, min at most max"
            ));
        }
        Ok(())
    }

    /// Object-space `bounds` as culled: the custom box when set, grown by the margin.
    pub fn apply(&self, (lo, hi): (Vec3, Vec3)) -> (Vec3, Vec3) {
        let custom = self.custom_min != Vec3::ZERO || self.custom_max != Vec3::ZERO;
        let (lo, hi) = match custom {
            true => (self.custom_min, self.custom_max),
            false => (lo, hi),
        };
        let m = Vec3::splat(self.margin.max(0.0));
        (lo - m, hi + m)
    }
}
