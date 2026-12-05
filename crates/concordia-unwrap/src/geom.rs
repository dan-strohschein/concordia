//! Small `f64` vector helpers with a fixed operation order (no fused multiply-add).

/// A 3D vector in `f64`.
pub(crate) type V3 = [f64; 3];
/// A 2D vector in `f64`.
pub(crate) type V2 = [f64; 2];

/// Widens an `f32` position to `f64`.
pub(crate) fn widen(p: [f32; 3]) -> V3 {
    [f64::from(p[0]), f64::from(p[1]), f64::from(p[2])]
}

/// `a - b`.
pub(crate) fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// `a + b`.
pub(crate) fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// `a * s`.
pub(crate) fn scale(a: V3, s: f64) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

/// Dot product.
pub(crate) fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Cross product.
pub(crate) fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Euclidean length.
pub(crate) fn length(a: V3) -> f64 {
    dot(a, a).sqrt()
}

/// Unit vector, or `None` for a zero or non-finite vector.
pub(crate) fn normalize(a: V3) -> Option<V3> {
    let len = length(a);
    (len > 0.0 && len.is_finite()).then(|| scale(a, 1.0 / len))
}

/// Twice the signed area of the 2D triangle `a b c`.
pub(crate) fn signed_area2(a: V2, b: V2, c: V2) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// An orthonormal basis `(t, b)` spanning the plane orthogonal to the unit vector `n`.
pub(crate) fn plane_basis(n: V3) -> (V3, V3) {
    let helper = if n[0].abs() <= n[1].abs() && n[0].abs() <= n[2].abs() {
        [1.0, 0.0, 0.0]
    } else if n[1].abs() <= n[2].abs() {
        [0.0, 1.0, 0.0]
    } else {
        [0.0, 0.0, 1.0]
    };
    let t = normalize(cross(n, helper)).unwrap_or([1.0, 0.0, 0.0]);
    (t, cross(n, t))
}

/// Counter-clockwise convex hull (Andrew's monotone chain), without collinear points.
pub(crate) fn convex_hull(points: &[V2]) -> Vec<V2> {
    let mut sorted = points.to_vec();
    sorted.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    sorted.dedup();
    if sorted.len() < 3 {
        return sorted;
    }
    let mut hull: Vec<V2> = Vec::with_capacity(sorted.len() * 2);
    for pass in [
        &sorted[..],
        &sorted.iter().rev().copied().collect::<Vec<_>>()[..],
    ] {
        let start = hull.len();
        for &p in pass {
            while hull.len() >= start + 2
                && signed_area2(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.0
            {
                hull.pop();
            }
            hull.push(p);
        }
        hull.pop();
    }
    hull
}

/// Twice the area of a counter-clockwise simple polygon (shoelace, in vertex order).
pub(crate) fn polygon_area2(points: &[V2]) -> f64 {
    let mut sum = 0.0;
    for i in 0..points.len() {
        let (a, b) = (points[i], points[(i + 1) % points.len()]);
        sum += a[0] * b[1] - b[0] * a[1];
    }
    sum
}

/// The axis (0, 1 or 2) along which the points spread most.
pub(crate) fn longest_axis(points: &[V3]) -> usize {
    let spread = |k: usize| {
        let (lo, hi) = points
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
                (lo.min(p[k]), hi.max(p[k]))
            });
        hi - lo
    };
    let s = [spread(0), spread(1), spread(2)];
    if s[0] >= s[1] && s[0] >= s[2] {
        0
    } else if s[1] >= s[2] {
        1
    } else {
        2
    }
}

/// FNV-1a over `words` (little-endian bytes): a dependency-free pin for test outputs.
#[cfg(test)]
pub(crate) fn fnv1a(words: impl IntoIterator<Item = u64>) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for w in words {
        for b in w.to_le_bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plane_basis_is_orthonormal_and_right_handed() {
        let n = normalize([0.3, -0.5, 0.8]).unwrap();
        let (t, b) = plane_basis(n);
        assert!(dot(t, n).abs() < 1e-12 && dot(b, n).abs() < 1e-12 && dot(t, b).abs() < 1e-12);
        assert!((length(t) - 1.0).abs() < 1e-12 && (length(b) - 1.0).abs() < 1e-12);
        assert!(dot(cross(t, b), n) > 0.999);
    }

    #[test]
    fn signed_area_is_positive_counter_clockwise() {
        assert_eq!(signed_area2([0.0, 0.0], [1.0, 0.0], [0.0, 1.0]), 1.0);
        assert_eq!(signed_area2([0.0, 0.0], [0.0, 1.0], [1.0, 0.0]), -1.0);
    }

    #[test]
    fn hull_of_a_square_with_inner_points_is_its_corners() {
        let pts = [
            [0.0, 0.0],
            [2.0, 0.0],
            [1.0, 1.0],
            [2.0, 2.0],
            [0.0, 2.0],
            [1.0, 0.0],
        ];
        let hull = convex_hull(&pts);
        assert_eq!(hull.len(), 4);
        assert_eq!(polygon_area2(&hull), 8.0);
    }
}
