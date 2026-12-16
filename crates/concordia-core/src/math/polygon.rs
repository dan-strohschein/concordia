//! Simple polygons in the plane: signed area and ear-clipping triangulation (shared by the
//! procedural sweep and the UI's custom painting).

/// Twice the signed area of `poly` (positive: counter-clockwise in a y-up frame).
pub fn signed_area2(poly: &[[f32; 2]]) -> f32 {
    (0..poly.len())
        .map(|i| {
            let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
            p[0] * q[1] - q[0] * p[1]
        })
        .sum()
}

/// Ear clipping of a counter-clockwise simple polygon into triangles (indices into it); `None`
/// when it has under three points or isn't simple.
pub fn ear_clip(poly: &[[f32; 2]]) -> Option<Vec<[usize; 3]>> {
    if poly.len() < 3 {
        return None;
    }
    let mut left: Vec<usize> = (0..poly.len()).collect();
    let mut out = Vec::with_capacity(poly.len() - 2);
    let turn = |a: [f32; 2], b: [f32; 2], c: [f32; 2]| {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    while left.len() > 3 {
        let n = left.len();
        let ear = (0..n).find(|&i| {
            let (a, b, c) = (left[(i + n - 1) % n], left[i], left[(i + 1) % n]);
            let (pa, pb, pc) = (poly[a], poly[b], poly[c]);
            turn(pa, pb, pc) > 0.0
                && left.iter().all(|&o| {
                    o == a || o == b || o == c || {
                        let p = poly[o];
                        !(turn(pa, pb, p) >= 0.0
                            && turn(pb, pc, p) >= 0.0
                            && turn(pc, pa, p) >= 0.0)
                    }
                })
        })?;
        out.push([left[(ear + n - 1) % n], left[ear], left[(ear + 1) % n]]);
        left.remove(ear);
    }
    out.push([left[0], left[1], left[2]]);
    Some(out)
}

/// Triangulates a simple polygon of either winding (indices into it, each triangle wound as
/// `poly` is); `None` when it encloses no area or isn't simple.
pub fn triangulate(poly: &[[f32; 2]]) -> Option<Vec<[usize; 3]>> {
    let area = signed_area2(poly);
    if !area.is_finite() || area.abs() < 1e-12 {
        return None;
    }
    if area > 0.0 {
        return ear_clip(poly);
    }
    let reversed: Vec<[f32; 2]> = poly.iter().rev().copied().collect();
    let last = poly.len() - 1;
    let tris = ear_clip(&reversed)?;
    Some(
        tris.into_iter()
            .map(|[a, b, c]| [last - c, last - b, last - a])
            .collect(),
    )
}
