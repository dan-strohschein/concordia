//! Exact 2D orientation for `f32` points (Shewchuk 1997: a floating-point filter, then an
//! exact expansion sum).

/// Orientation of `c` relative to the directed line `a → b`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Orientation {
    /// Counter-clockwise (left of the line).
    Ccw,
    /// Clockwise (right of the line).
    Cw,
    /// Collinear.
    Collinear,
}

/// Shewchuk's `ccwerrboundA` for `f64`: (3 + 16ε)ε with ε = 2⁻⁵³.
const CCW_ERR_BOUND: f64 = (3.0 + 16.0 * f64::EPSILON / 2.0) * (f64::EPSILON / 2.0);

/// The exact orientation of `(a, b, c)`.
pub(crate) fn orient(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> Orientation {
    let [ax, ay] = a.map(f64::from);
    let [bx, by] = b.map(f64::from);
    let [cx, cy] = c.map(f64::from);
    let left = (bx - ax) * (cy - ay);
    let right = (by - ay) * (cx - ax);
    let det = left - right;
    if det.abs() > CCW_ERR_BOUND * (left.abs() + right.abs()) {
        return sign(det);
    }
    // Every product of two f32 values is exact in f64 (48 significant bits).
    let terms = [
        ax * by,
        -(ax * cy),
        -(ay * bx),
        ay * cx,
        bx * cy,
        -(by * cx),
    ];
    sign(exact_sum_leading(&terms))
}

fn sign(v: f64) -> Orientation {
    if v > 0.0 {
        Orientation::Ccw
    } else if v < 0.0 {
        Orientation::Cw
    } else {
        Orientation::Collinear
    }
}

/// Knuth's two-sum: `a + b = s + e` exactly.
fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let s = a + b;
    let bv = s - a;
    let av = s - bv;
    (s, (a - av) + (b - bv))
}

/// The largest non-zero component of the exact sum's nonoverlapping expansion, which carries
/// the sum's sign (Shewchuk's Grow-Expansion).
fn exact_sum_leading(terms: &[f64; 6]) -> f64 {
    let mut expansion = [0.0f64; 6];
    let mut len = 0;
    for &t in terms {
        let mut q = t;
        for e in expansion.iter_mut().take(len) {
            let (s, h) = two_sum(q, *e);
            *e = h;
            q = s;
        }
        expansion[len] = q;
        len += 1;
    }
    expansion[..len]
        .iter()
        .rev()
        .copied()
        .find(|v| *v != 0.0)
        .unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orientation_signs() {
        assert_eq!(orient([0.0, 0.0], [1.0, 0.0], [0.0, 1.0]), Orientation::Ccw);
        assert_eq!(orient([0.0, 0.0], [0.0, 1.0], [1.0, 0.0]), Orientation::Cw);
        assert_eq!(
            orient([0.0, 0.0], [1.0, 1.0], [2.0, 2.0]),
            Orientation::Collinear
        );
    }

    #[test]
    fn nearly_collinear_points_are_exact() {
        // Points one ulp off a line through widely different magnitudes: the filter can't
        // decide, the exact sum must.
        let a = [0.5f32, 0.5];
        let b = [12.0f32, 12.0];
        for k in 0..64u32 {
            let x = 0.5 + k as f32 * 0.17;
            let on = [x, x];
            assert_eq!(orient(a, b, on), Orientation::Collinear, "{x}");
            let above = [x, f32::from_bits(x.to_bits() + 1)];
            assert_eq!(orient(a, b, above), Orientation::Ccw, "{x}");
            let below = [x, f32::from_bits(x.to_bits() - 1)];
            assert_eq!(orient(a, b, below), Orientation::Cw, "{x}");
        }
    }

    #[test]
    fn tiny_and_huge_coordinates_do_not_lose_the_sign() {
        let t = f32::MIN_POSITIVE;
        assert_eq!(orient([0.0, 0.0], [t, 0.0], [0.0, t]), Orientation::Ccw);
        let big = 1e30f32;
        assert_eq!(
            orient([big, big], [big, big], [big, big]),
            Orientation::Collinear
        );
        // A tiny offset beside huge coordinates: the filter can't see it, the exact sum can.
        assert_eq!(orient([-big, 0.0], [big, 0.0], [0.0, t]), Orientation::Ccw);
        assert_eq!(orient([-big, 0.0], [big, 0.0], [0.0, -t]), Orientation::Cw);
    }

    #[test]
    fn cyclic_order_keeps_the_orientation() {
        let pts = [
            [0.1f32, 0.7],
            [1e-7, 3.0],
            [12345.0, -0.003],
            [0.3, 0.3],
            [f32::from_bits(0.3f32.to_bits() + 1), 0.3],
        ];
        for a in pts {
            for b in pts {
                for c in pts {
                    let o = orient(a, b, c);
                    assert_eq!(orient(b, c, a), o);
                    assert_eq!(orient(c, a, b), o);
                }
            }
        }
    }

    fn pt(x: u32, y: u32) -> [f32; 2] {
        [f32::from_bits(x), f32::from_bits(y)]
    }

    #[test]
    fn the_filter_defers_when_the_naive_determinant_is_wrong() {
        // Three exactly collinear points on y = 3x at very different magnitudes: the naive f64
        // determinant is positive, the exact one zero.
        let (a, b, c) = (
            pt(0x362522d0, 0x36f7b438),
            pt(0x4ab21118, 0x4b858cd2),
            pt(0x56e9ace8, 0x57af41ae),
        );
        assert_eq!(orient(a, b, c), Orientation::Collinear);
        assert_eq!(orient(b, c, a), Orientation::Collinear);
    }

    #[test]
    fn the_sign_comes_from_the_largest_component() {
        // Near-collinear: the exact sum is positive but its smallest expansion component isn't.
        let (a, b, c) = (
            pt(0x303c6da0, 0x310d5239),
            pt(0x4f9a6910, 0x50679d98),
            pt(0x55fa97c0, 0x56bbf1d0),
        );
        assert_eq!(orient(a, b, c), Orientation::Ccw);
        assert_eq!(orient(a, c, b), Orientation::Cw);
    }
}
