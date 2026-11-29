//! Exact signed distances to analytic shapes (negative inside), shared by `concordia-gen`'s
//! meshing and the fields' tests (M9 P9). Quílez's formulas.

use concordia_core::math::{Vec2, Vec3};

/// To a sphere.
pub fn sphere(p: Vec3, center: Vec3, radius: f32) -> f32 {
    (p - center).length() - radius
}

/// To an axis-aligned box of half extents `half`.
pub fn cuboid(p: Vec3, center: Vec3, half: Vec3) -> f32 {
    let q = (p - center).abs() - half;
    q.max(Vec3::ZERO).length() + q.max_element().min(0.0)
}

/// To a torus in the XZ plane: `major` from the centre to the tube's centre line, `minor` the
/// tube's radius.
pub fn torus(p: Vec3, center: Vec3, major: f32, minor: f32) -> f32 {
    let d = p - center;
    Vec2::new(Vec2::new(d.x, d.z).length() - major, d.y).length() - minor
}

/// A polynomial smooth minimum blending over `k` (0: the plain minimum).
pub fn smooth_min(a: f32, b: f32, k: f32) -> f32 {
    if k <= 0.0 {
        return a.min(b);
    }
    let h = (k - (a - b).abs()).max(0.0) / k;
    a.min(b) - h * h * k * 0.25
}
