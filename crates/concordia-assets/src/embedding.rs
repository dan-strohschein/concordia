//! A render mesh embedded in a simulation mesh (M8 8.7a, shared with the renderer in 8.10a):
//! each render vertex as a point on a simulation triangle (barycentric) plus an offset along its
//! normal, and the render surface it gives for moved simulation vertices (`Embedding::deform`, the
//! CPU reference of the renderer's GPU pass).

use concordia_core::math::Vec3;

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

/// The render surface for one set of simulation positions.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Deformed {
    /// Render positions.
    pub positions: Vec<Vec3>,
    /// Unit render normals.
    pub normals: Vec<Vec3>,
    /// Render tangents (xyz unit, at right angles to the normal) with the bitangent sign (w).
    pub tangents: Vec<[f32; 4]>,
}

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
                on + triangle_normal(&t) * e.offset
            })
            .collect()
    }

    /// The render surface for `sim`: positions as [`Embedding::apply`]; normals blended from the
    /// simulation's area-weighted vertex normals by the same weights (else the triangle's normal,
    /// else +y); each of `tangents` (the render mesh's) made square to its new normal.
    pub fn deform(&self, sim: &[Vec3], indices: &[u32], tangents: &[[f32; 4]]) -> Deformed {
        let points: Vec<[f32; 3]> = sim.iter().map(|p| p.to_array()).collect();
        let smooth: Vec<Vec3> = vertex_normals(&points, indices)
            .into_iter()
            .map(Vec3::from_array)
            .collect();
        let normals: Vec<Vec3> = self
            .0
            .iter()
            .map(|e| embedded_normal(e, sim, &smooth, indices))
            .collect();
        let tangents = normals
            .iter()
            .enumerate()
            .map(|(v, n)| square_tangent(tangents.get(v).copied().unwrap_or_default(), *n))
            .collect();
        Deformed {
            positions: self.apply(sim, indices),
            normals,
            tangents,
        }
    }

    /// The largest distance a render vertex sits off its triangle (m).
    pub fn reach(&self) -> f32 {
        self.0.iter().map(|e| e.offset.abs()).fold(0.0, f32::max)
    }
}

/// One render vertex's normal: its corners' smooth normals blended by its weights.
fn embedded_normal(e: &Embedded, sim: &[Vec3], smooth: &[Vec3], indices: &[u32]) -> Vec3 {
    let (Some(t), Some(n)) = (
        corners(sim, indices, e.triangle),
        corners(smooth, indices, e.triangle),
    ) else {
        return Vec3::Y;
    };
    let blend = n[0] * e.weights[0] + n[1] * e.weights[1] + n[2] * e.weights[2];
    let flat = triangle_normal(&t);
    blend
        .try_normalize()
        .unwrap_or(if flat == Vec3::ZERO { Vec3::Y } else { flat })
}

/// `tangent` with its part along `normal` removed, then normalized (kept when nothing is left).
fn square_tangent(tangent: [f32; 4], normal: Vec3) -> [f32; 4] {
    let t = Vec3::new(tangent[0], tangent[1], tangent[2]);
    let square = (t - normal * normal.dot(t)).try_normalize().unwrap_or(t);
    [square.x, square.y, square.z, tangent[3]]
}

/// Triangle `t`'s corners (none when it or a corner is out of range).
pub fn corners(points: &[Vec3], indices: &[u32], t: u32) -> Option<[Vec3; 3]> {
    let at = |k: usize| {
        points
            .get(*indices.get(t as usize * 3 + k)? as usize)
            .copied()
    };
    Some([at(0)?, at(1)?, at(2)?])
}

/// A triangle's unit normal (zero when degenerate).
pub fn triangle_normal(t: &[Vec3; 3]) -> Vec3 {
    (t[1] - t[0]).cross(t[2] - t[0]).normalize_or_zero()
}

/// Area-weighted vertex normals: each vertex sums its triangles' cross products in triangle
/// order, then normalizes (+y when they cancel; triangles with out-of-range indices are skipped).
pub fn vertex_normals(positions: &[[f32; 3]], indices: &[u32]) -> Vec<[f32; 3]> {
    let mut sums = vec![[0.0f32; 3]; positions.len()];
    for tri in indices.as_chunks::<3>().0 {
        if tri.iter().any(|i| *i as usize >= positions.len()) {
            continue;
        }
        let [a, b, c] = tri.map(|i| positions[i as usize]);
        let face = cross(sub(b, a), sub(c, a));
        for i in tri {
            let s = &mut sums[*i as usize];
            (0..3).for_each(|k| s[k] += face[k]);
        }
    }
    sums.into_iter()
        .map(|s| normalize(s).unwrap_or([0.0, 1.0, 0.0]))
        .collect()
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize(v: [f32; 3]) -> Option<[f32; 3]> {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (len > 1e-12).then(|| v.map(|c| c / len))
}
