//! Worst-triangle stretch of one flattened piece (Sander et al. 2001's Γ), used to decide splits.

use crate::geom::{V2, V3, cross, dot, length, signed_area2, sub};

/// Largest Γ over the piece's non-degenerate triangles, after scaling its UV area to its 3D area.
pub(crate) fn max_stretch(positions: &[V3], triangles: &[[u32; 3]], uvs: &[V2]) -> f64 {
    let Some(normalise) = area_normalisation(positions, triangles, uvs) else {
        return 1.0;
    };
    let mut worst: f64 = 1.0;
    for t in triangles {
        if let Some((_, sigma_min, _)) = singular_values(positions, uvs, *t) {
            worst = worst.max(if sigma_min > 0.0 {
                normalise / sigma_min
            } else {
                f64::INFINITY
            });
        }
    }
    worst
}

/// Area-weighted L2 stretch of the piece (Sander et al. 2001), after scaling its UV area to its 3D area.
pub(crate) fn l2_stretch(positions: &[V3], triangles: &[[u32; 3]], uvs: &[V2]) -> f64 {
    let Some(normalise) = area_normalisation(positions, triangles, uvs) else {
        return 1.0;
    };
    let (mut sum, mut weight) = (0.0, 0.0);
    for t in triangles {
        if let Some((sigma_max, sigma_min, area)) = singular_values(positions, uvs, *t) {
            if sigma_min <= 0.0 {
                return f64::INFINITY;
            }
            let (big, small) = (normalise / sigma_min, normalise / sigma_max);
            sum += (big * big + small * small) * 0.5 * area;
            weight += area;
        }
    }
    if weight > 0.0 {
        (sum / weight).sqrt()
    } else {
        1.0
    }
}

/// √(UV area / 3D area) of the piece, `None` when either is zero.
fn area_normalisation(positions: &[V3], triangles: &[[u32; 3]], uvs: &[V2]) -> Option<f64> {
    let (mut area3, mut area2) = (0.0, 0.0);
    for t in triangles {
        let [p0, p1, p2] = t.map(|v| positions[v as usize]);
        area3 += 0.5 * length(cross(sub(p1, p0), sub(p2, p0)));
        let [a, b, c] = t.map(|v| uvs[v as usize]);
        area2 += 0.5 * signed_area2(a, b, c).abs();
    }
    (area3 > 0.0 && area2 > 0.0).then(|| (area2 / area3).sqrt())
}

/// The larger and smaller singular values of the 3D-to-UV Jacobian of a triangle and its 3D area; `None` if degenerate in 3D.
fn singular_values(positions: &[V3], uvs: &[V2], t: [u32; 3]) -> Option<(f64, f64, f64)> {
    let [p0, p1, p2] = t.map(|v| positions[v as usize]);
    let e1 = sub(p1, p0);
    let x2 = length(e1);
    if x2 == 0.0 {
        return None;
    }
    let e2 = sub(p2, p0);
    let x3 = dot(e2, e1) / x2;
    let y3 = length(cross(e1, e2)) / x2;
    if (x2 * y3).is_nan() || x2 * y3 <= 0.0 {
        return None;
    }
    let [q0, q1, q2] = t.map(|v| uvs[v as usize]);
    let (du1, du2) = (
        [q1[0] - q0[0], q1[1] - q0[1]],
        [q2[0] - q0[0], q2[1] - q0[1]],
    );
    // J = [du1 du2] · inverse([[x2, x3], [0, y3]]).
    let a = du1[0] / x2;
    let c = du1[1] / x2;
    let b = (du2[0] - a * x3) / y3;
    let d = (du2[1] - c * x3) / y3;
    let (e, f, g, h) = ((a + d) * 0.5, (a - d) * 0.5, (c + b) * 0.5, (c - b) * 0.5);
    let q = (e * e + h * h).sqrt();
    let r = (f * f + g * g).sqrt();
    Some((q + r, (q - r).abs(), 0.5 * x2 * y3))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRI: [[u32; 3]; 1] = [[0, 1, 2]];

    #[test]
    fn an_isometric_triangle_has_unit_stretch() {
        let p = [[0.0, 0.0, 1.0], [2.0, 0.0, 1.0], [0.5, 1.5, 1.0]];
        let uv = [[0.0, 0.0], [2.0, 0.0], [0.5, 1.5]];
        assert!((max_stretch(&p, &TRI, &uv) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn l2_stretch_of_a_two_to_one_squash_is_known() {
        let p = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ];
        let uv = [[0.0, 0.0], [0.5, 0.0], [0.5, 1.0], [0.0, 1.0]];
        // Γ = √2, γ = 1/√2: √((2 + 1/2) / 2).
        let s = l2_stretch(&p, &[[0, 1, 2], [0, 2, 3]], &uv);
        assert!((s - 1.25f64.sqrt()).abs() < 1e-12, "{s}");
        assert!((l2_stretch(&p, &[[0, 1, 2]], &p.map(|q| [q[0], q[1]])) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn l2_stretch_of_a_triangle_collapsed_in_uv_is_infinite() {
        // A solid 3D triangle whose UVs lie on a line has σ_min = 0, beside a healthy one.
        let p = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ];
        let uv = [[0.0, 0.0], [1.0, 0.0], [2.0, 0.0], [0.0, 1.0]];
        assert_eq!(l2_stretch(&p, &[[0, 2, 3], [0, 1, 2]], &uv), f64::INFINITY);
    }

    #[test]
    fn a_two_to_one_squash_has_known_stretch() {
        // Square split in two; u is squashed by 2, area renormalised: singular values √2 and 1/√2.
        let p = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ];
        let uv = [[0.0, 0.0], [0.5, 0.0], [0.5, 1.0], [0.0, 1.0]];
        let s = max_stretch(&p, &[[0, 1, 2], [0, 2, 3]], &uv);
        assert!((s - 2f64.sqrt()).abs() < 1e-12, "{s}");
    }

    #[test]
    fn collapsed_uvs_report_no_stretch() {
        // Validity (a flip), not stretch, rejects a piece with no UV area.
        let p = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        assert_eq!(max_stretch(&p, &TRI, &[[0.5, 0.5]; 3]), 1.0);
    }
}
