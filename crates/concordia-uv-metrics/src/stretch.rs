//! Texture stretch (Sander et al. 2001, *Texture Mapping Progressive Meshes*, section 3).

use super::predicates::Orientation;
use super::{STRETCH_CAP, Tri, UvMesh, dot3};

/// The mesh's L2 and L∞ stretch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Stretch {
    pub(super) l2: f64,
    pub(super) linf: f64,
}

/// One triangle's squared stretch terms before area normalisation.
#[derive(Debug, Clone, Copy)]
struct Terms {
    /// `a = Sₛ·Sₛ`, `b = Sₛ·Sₜ`, `c = Sₜ·Sₜ`.
    a: f64,
    b: f64,
    c: f64,
}

/// L2 = √(Σ ((Γ² + γ²)/2)·A / Σ A) and L∞ = max Γ over solid triangles, with UV area scaled
/// to the 3D area; triangles collinear in UV report [`STRETCH_CAP`].
pub(super) fn stretch(mesh: &UvMesh<'_>, tris: &[Tri]) -> Stretch {
    let solid = || tris.iter().filter(|t| t.is_solid());
    let area: f64 = solid().map(|t| t.area3d).sum();
    if area <= 0.0 {
        return Stretch { l2: 1.0, linf: 1.0 };
    }
    let uv_area: f64 = solid().map(|t| uv_area(t.uv).abs()).sum();
    // Scaling UVs by s with s² = area / uv_area scales a, b, c by 1/s².
    let k = if uv_area > 0.0 { uv_area / area } else { 1.0 };
    let cap2 = STRETCH_CAP * STRETCH_CAP;
    let (mut weighted, mut linf) = (0.0f64, 0.0f64);
    for t in solid() {
        let (mean2, max2) = match terms(mesh, t) {
            Some(Terms { a, b, c }) => {
                let (a, b, c) = (a * k, b * k, c * k);
                let root = ((a - c) * (a - c) + 4.0 * b * b).sqrt();
                (
                    capped((a + c) * 0.5, cap2),
                    capped((a + c + root) * 0.5, cap2),
                )
            }
            None => (cap2, cap2),
        };
        weighted += mean2 * t.area3d;
        linf = linf.max(max2.sqrt());
    }
    Stretch {
        l2: (weighted / area).sqrt().min(STRETCH_CAP),
        linf,
    }
}

fn capped(v: f64, cap: f64) -> f64 {
    if v.is_finite() { v.min(cap) } else { cap }
}

/// Signed UV area.
fn uv_area(uv: [[f32; 2]; 3]) -> f64 {
    let [[s1, t1], [s2, t2], [s3, t3]] = uv.map(|p| p.map(f64::from));
    ((s2 - s1) * (t3 - t1) - (s3 - s1) * (t2 - t1)) * 0.5
}

/// The partial derivatives Sₛ and Sₜ of the UV → 3D map, as dot products; `None` when the UVs
/// are collinear.
fn terms(mesh: &UvMesh<'_>, t: &Tri) -> Option<Terms> {
    let area = uv_area(t.uv);
    if t.winding == Orientation::Collinear || area == 0.0 {
        return None;
    }
    let [q1, q2, q3] = t.corners.map(|i| mesh.positions[i as usize].map(f64::from));
    let [[s1, t1], [s2, t2], [s3, t3]] = t.uv.map(|p| p.map(f64::from));
    let inv = 1.0 / (2.0 * area);
    let ss = combine(q1, q2, q3, [t2 - t3, t3 - t1, t1 - t2], inv);
    let st = combine(q1, q2, q3, [s3 - s2, s1 - s3, s2 - s1], inv);
    Some(Terms {
        a: dot3(ss, ss),
        b: dot3(ss, st),
        c: dot3(st, st),
    })
}

/// (w₀q₁ + w₁q₂ + w₂q₃)·scale.
fn combine(q1: [f64; 3], q2: [f64; 3], q3: [f64; 3], w: [f64; 3], scale: f64) -> [f64; 3] {
    std::array::from_fn(|k| (q1[k] * w[0] + q2[k] * w[1] + q3[k] * w[2]) * scale)
}
