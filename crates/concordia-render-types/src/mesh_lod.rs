//! Mesh levels of detail by screen-space error (M21 21.89, ADR-0525): a view draws the coarsest
//! level whose error, projected to pixels, stays within its threshold over the mesh's bias.

use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::Projection;

/// The default screen-space error a level may show, in pixels (Godot's
/// `rendering/mesh_lod/lod_change/threshold_pixels`; Nanite's one-pixel target).
pub const DEFAULT_LOD_THRESHOLD: f32 = 1.0;

/// Scales how much detail an entity's meshes keep with distance (Godot's `lod_bias`, Unreal's
/// per-component LOD scale): above 1 keeps detail farther, below 1 drops it sooner, 0 draws the
/// coarsest level.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Rendering", default, validate = Self::validate)]
#[serde(deny_unknown_fields)]
pub struct LodBias {
    /// The bias (0 or more; 1 is neutral).
    #[reflect(range(min = 0.0, max = 100.0))]
    pub bias: f32,
}

impl Default for LodBias {
    fn default() -> Self {
        Self { bias: 1.0 }
    }
}

impl LodBias {
    /// Refuses a negative or non-finite bias.
    pub fn validate(&self) -> Result<(), String> {
        match self.bias.is_finite() && self.bias >= 0.0 {
            true => Ok(()),
            false => Err(format!(
                "lod bias {} must be finite and 0 or more",
                self.bias
            )),
        }
    }
}

/// How one view turns object-space error into pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LodView {
    /// The camera's position.
    pub eye: Vec3,
    /// Pixels per world unit at one unit's distance (perspective), or at any (orthographic).
    pixels: f32,
    /// Whether the projection is perspective (error shrinks with distance).
    perspective: bool,
    /// The pixels of error allowed at bias 1 (0: always the full mesh).
    pub threshold: f32,
}

impl LodView {
    /// The view of a camera at `eye` with `projection`, `height` pixels tall; a non-finite or
    /// negative threshold is treated as 0 (full detail).
    pub fn new(eye: Vec3, projection: &Projection, height: u32, threshold: f32) -> Self {
        let h = height as f32;
        let (pixels, perspective) = match *projection {
            Projection::Perspective { fov_y, .. } => (h / (2.0 * (fov_y * 0.5).tan()), true),
            Projection::Orthographic { height, .. } => (h / height, false),
        };
        Self {
            eye,
            pixels: if pixels.is_finite() { pixels } else { 0.0 },
            perspective,
            threshold: if threshold.is_finite() {
                threshold.max(0.0)
            } else {
                0.0
            },
        }
    }

    /// Pixels one world unit of error covers on a mesh whose bounds are `aabb` (world space).
    pub fn pixels_per_unit(&self, aabb: (Vec3, Vec3)) -> f32 {
        if !self.perspective {
            return self.pixels;
        }
        let nearest = self.eye.clamp(aabb.0, aabb.1);
        let distance = nearest.distance(self.eye);
        match distance > 0.0 {
            true => self.pixels / distance,
            false => f32::INFINITY,
        }
    }

    /// What an object must be to cover `least` pixels across (M7 7.0d).
    pub fn size_cut(&self, least: f32) -> SizeCut {
        let radius = match self.pixels > 0.0 && least > 0.0 {
            true => least / (2.0 * self.pixels),
            false => 0.0,
        };
        let (per_metre, flat) = match self.perspective {
            true => (radius, 0.0),
            false => (0.0, radius),
        };
        SizeCut {
            eye: self.eye,
            per_metre,
            flat,
        }
    }

    /// The level to draw (0: in full, k: the k-th coarser) of a mesh whose levels have
    /// object-space `errors` (finest first), scaled into world units by `scale`, with `bias`.
    pub fn pick(
        &self,
        errors: impl ExactSizeIterator<Item = f32>,
        aabb: (Vec3, Vec3),
        scale: f32,
        bias: f32,
    ) -> usize {
        if self.threshold <= 0.0 || errors.len() == 0 {
            return 0;
        }
        if bias <= 0.0 {
            return errors.len();
        }
        let allowed = self.threshold / bias;
        let per_unit = self.pixels_per_unit(aabb) * scale;
        errors.take_while(|e| *e * per_unit <= allowed).count()
    }
}

/// The least size a view draws: a bounding sphere's radius as a share of its distance (perspective)
/// or in metres (orthographic).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SizeCut {
    eye: Vec3,
    /// Metres of radius needed per metre of distance.
    pub per_metre: f32,
    /// Metres of radius needed at any distance.
    pub flat: f32,
}

impl SizeCut {
    /// Whether the sphere (`center`, `radius`) is large enough to draw.
    pub fn keeps(&self, center: Vec3, radius: f32) -> bool {
        radius >= self.per_metre * center.distance(self.eye) + self.flat
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const UNIT: (Vec3, Vec3) = (Vec3::new(-1.0, -1.0, -1.0), Vec3::new(1.0, 1.0, 1.0));

    fn perspective() -> Projection {
        Projection::Perspective {
            fov_y: std::f32::consts::FRAC_PI_2,
            near: 0.1,
            far: 100.0,
        }
    }

    #[test]
    fn a_size_cut_drops_what_covers_too_few_pixels() {
        // 500 px per unit one unit away: a 0.1 m sphere 50 m off is 2 px across.
        let view = LodView::new(Vec3::ZERO, &perspective(), 1000, 1.0);
        let at = Vec3::new(0.0, 0.0, -50.0);
        assert!(view.size_cut(1.9).keeps(at, 0.1));
        assert!(!view.size_cut(2.1).keeps(at, 0.1));
        // Round the eye, and with no least size, everything stays.
        assert!(view.size_cut(100.0).keeps(Vec3::ZERO, 0.1));
        assert!(view.size_cut(0.0).keeps(at * 1e6, 1e-6));
        // 100 px per metre at any distance: a 0.1 m sphere is 20 px across.
        let flat = Projection::Orthographic {
            height: 10.0,
            near: 0.1,
            far: 100.0,
        };
        let view = LodView::new(Vec3::ZERO, &flat, 1000, 1.0);
        assert!(view.size_cut(19.0).keeps(at * 100.0, 0.1));
        assert!(!view.size_cut(21.0).keeps(at, 0.1));
    }

    #[test]
    fn perspective_error_shrinks_with_distance_to_the_bounds() {
        // 90° over 1000 px: 500 px per unit one unit away; the box's near face is 9 units off.
        let view = LodView::new(Vec3::new(0.0, 0.0, 10.0), &perspective(), 1000, 1.0);
        assert!((view.pixels_per_unit(UNIT) - 500.0 / 9.0).abs() < 1e-3);
        // 0.01 m → 0.56 px, 0.02 → 1.1 px: the first level only.
        assert_eq!(view.pick([0.01, 0.02].into_iter(), UNIT, 1.0, 1.0), 1);
        // Scaled up twice, even the first level shows 1.1 px.
        assert_eq!(view.pick([0.01, 0.02].into_iter(), UNIT, 2.0, 1.0), 0);
        // Bias 0.5 allows 2 px; bias 0 the coarsest; inside the bounds, full detail.
        assert_eq!(view.pick([0.01, 0.02].into_iter(), UNIT, 1.0, 0.5), 2);
        assert_eq!(view.pick([0.01, 0.02].into_iter(), UNIT, 1.0, 0.0), 2);
        let inside = LodView::new(Vec3::ZERO, &perspective(), 1000, 1.0);
        assert_eq!(inside.pick([0.0001].into_iter(), UNIT, 1.0, 1.0), 0);
    }

    #[test]
    fn orthographic_error_ignores_distance_and_threshold_zero_is_full_detail() {
        let ortho = Projection::Orthographic {
            height: 10.0,
            near: 0.1,
            far: 100.0,
        };
        let view = LodView::new(Vec3::new(0.0, 0.0, 50.0), &ortho, 1000, 1.0);
        assert_eq!(view.pixels_per_unit(UNIT), 100.0);
        assert_eq!(view.pick([0.005, 0.02].into_iter(), UNIT, 1.0, 1.0), 1);
        let off = LodView::new(Vec3::new(0.0, 0.0, 50.0), &ortho, 1000, 0.0);
        assert_eq!(off.pick([0.0].into_iter(), UNIT, 1.0, 0.0), 0);
    }

    #[test]
    fn lod_bias_refuses_negative_and_non_finite() {
        assert!(LodBias::default().validate().is_ok());
        assert!(LodBias { bias: -0.1 }.validate().is_err());
        assert!(LodBias { bias: f32::NAN }.validate().is_err());
    }
}
