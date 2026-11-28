//! The render mesh embedded in the simulation mesh: each render vertex as a point on a
//! simulation triangle (barycentric) plus an offset along its normal.

use concordia_assets::MeshData;
use concordia_core::math::Vec3;

use crate::ClothError;

/// Where one render vertex sits on the simulation mesh.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Embedded {
    /// The simulation triangle.
    pub triangle: u32,
    /// Barycentric weights of its corners.
    pub weights: [f32; 3],
    /// Metres along the triangle's normal.
    pub offset: f32,
}

/// Every render vertex's place on the simulation mesh.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct Embedding(pub Vec<Embedded>);

impl Embedding {
    /// The render positions for simulation positions `sim` (triangles `indices`); a vertex on a
    /// triangle that isn't there stays at the origin.
    pub fn apply(&self, sim: &[Vec3], indices: &[u32]) -> Vec<Vec3> {
        self.0
            .iter()
            .map(|e| {
                let Some(t) = corners(sim, indices, e.triangle) else {
                    return Vec3::ZERO;
                };
                let on = t[0] * e.weights[0] + t[1] * e.weights[1] + t[2] * e.weights[2];
                on + normal(&t) * e.offset
            })
            .collect()
    }
}

/// Embeds `render` in `sim`: each render vertex at the closest point of the closest simulation
/// triangle (ties: the lower triangle). Exhaustive, for authoring time.
pub fn embed(render: &MeshData, sim: &MeshData) -> Result<Embedding, ClothError> {
    let points: Vec<Vec3> = sim.positions.iter().map(|p| Vec3::from_array(*p)).collect();
    let triangles = sim.indices.len() / 3;
    if triangles == 0 || sim.indices.iter().any(|&i| i as usize >= points.len()) {
        return Err(ClothError::Mesh(
            "the simulation mesh needs valid triangles".into(),
        ));
    }
    let placed = render
        .positions
        .iter()
        .map(|p| {
            let p = Vec3::from_array(*p);
            (0..triangles as u32)
                .filter_map(|t| corners(&points, &sim.indices, t).map(|c| (t, c)))
                .map(|(t, c)| {
                    let (closest, weights) = closest_on_triangle(p, &c);
                    (
                        p.distance_squared(closest),
                        t,
                        weights,
                        (p - closest).dot(normal(&c)),
                    )
                })
                .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)))
                .map(|(_, triangle, weights, offset)| Embedded {
                    triangle,
                    weights,
                    offset,
                })
                .unwrap_or(Embedded {
                    triangle: 0,
                    weights: [1.0, 0.0, 0.0],
                    offset: 0.0,
                })
        })
        .collect();
    Ok(Embedding(placed))
}

/// Triangle `t`'s corners.
fn corners(points: &[Vec3], indices: &[u32], t: u32) -> Option<[Vec3; 3]> {
    let at = |k: usize| {
        points
            .get(*indices.get(t as usize * 3 + k)? as usize)
            .copied()
    };
    Some([at(0)?, at(1)?, at(2)?])
}

/// A triangle's unit normal (zero when degenerate).
pub(crate) fn normal(t: &[Vec3; 3]) -> Vec3 {
    (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero()
}

/// The point of triangle `t` closest to `p`, and its barycentric weights (Ericson, Real-Time
/// Collision Detection, 5.1.5).
pub(crate) fn closest_on_triangle(p: Vec3, t: &[Vec3; 3]) -> (Vec3, [f32; 3]) {
    let [a, b, c] = *t;
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, [1.0, 0.0, 0.0]);
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return (b, [0.0, 1.0, 0.0]);
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        return (a + ab * v, [1.0 - v, v, 0.0]);
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return (c, [0.0, 0.0, 1.0]);
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        return (a + ac * w, [1.0 - w, 0.0, w]);
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        return (b + (c - b) * w, [0.0, 1.0 - w, w]);
    }
    let denom = va + vb + vc;
    if denom.abs() < f32::MIN_POSITIVE {
        return (a, [1.0, 0.0, 0.0]);
    }
    let (v, w) = (vb / denom, vc / denom);
    (a + ab * v + ac * w, [1.0 - v - w, v, w])
}
