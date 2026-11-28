//! Self-collision (M8 8.9; CPU reference only for now): vertex–triangle tests found through a
//! spatial hash, keeping each vertex `gap` away from the triangles around it, on the side it was
//! on when the substep began (Bridson, Fedkiw and Anderson, SIGGRAPH 2002; Teschner et al.,
//! "Optimized Spatial Hashing for Collision Detection of Deformable Objects", VMV 2003).

use std::collections::HashMap;

use concordia_core::math::Vec3;

use crate::embed::closest_on_triangle;
use concordia_assets::triangle_normal as normal;

/// A grid cell's integer coordinates.
type Cell = [i32; 3];

/// The triangles touching each cell (each triangle's box grown by the gap).
struct Grid {
    size: f32,
    cells: HashMap<Cell, Vec<u32>>,
}

impl Grid {
    fn build(p: &[Vec3], faces: &[[u32; 3]], size: f32, gap: f32) -> Self {
        let mut cells: HashMap<Cell, Vec<u32>> = HashMap::new();
        for (t, face) in faces.iter().enumerate() {
            let corners = face.map(|v| p[v as usize]);
            let lo = corners.iter().fold(Vec3::INFINITY, |m, c| m.min(*c)) - Vec3::splat(gap);
            let hi = corners.iter().fold(Vec3::NEG_INFINITY, |m, c| m.max(*c)) + Vec3::splat(gap);
            let (lo, hi) = (cell_of(lo, size), cell_of(hi, size));
            for x in lo[0]..=hi[0] {
                for y in lo[1]..=hi[1] {
                    for z in lo[2]..=hi[2] {
                        cells.entry([x, y, z]).or_default().push(t as u32);
                    }
                }
            }
        }
        Self { size, cells }
    }

    /// The triangles near `p` (in triangle order).
    fn near(&self, p: Vec3) -> &[u32] {
        self.cells
            .get(&cell_of(p, self.size))
            .map_or(&[], Vec::as_slice)
    }
}

fn cell_of(p: Vec3, size: f32) -> Cell {
    (p / size).floor().as_ivec3().to_array()
}

/// The mean rest length of the triangles' edges.
fn mean_edge(rest: &[Vec3], faces: &[[u32; 3]]) -> f32 {
    let sum: f32 = faces
        .iter()
        .flat_map(|&[a, b, c]| [(a, b), (b, c), (c, a)])
        .map(|(a, b)| rest[a as usize].distance(rest[b as usize]))
        .sum();
    sum / (3 * faces.len()).max(1) as f32
}

/// Keeps every vertex at least `gap` from the triangles near it, one Gauss–Seidel pass in vertex
/// then triangle order. `from` is where the vertices were when the substep began (it decides
/// each pair's side); pairs already closer than `gap` at rest (neighbours) are left alone.
pub(crate) fn self_collide(
    p: &mut [Vec3],
    from: &[Vec3],
    rest: &[Vec3],
    faces: &[[u32; 3]],
    w: &[f32],
    gap: f32,
) {
    debug_assert!(p.len() == from.len() && p.len() == rest.len() && p.len() == w.len());
    let size = mean_edge(rest, faces).max(2.0 * gap);
    let grid = Grid::build(p, faces, size, gap);
    for v in 0..p.len() {
        for &t in grid.near(p[v]) {
            let face = faces[t as usize];
            if !face.contains(&(v as u32)) && apart_at_rest(rest, face, v, gap) {
                separate(p, from, w, face, v, gap);
            }
        }
    }
}

/// Vertex `v` is at least `gap` from triangle `face` at rest.
fn apart_at_rest(rest: &[Vec3], face: [u32; 3], v: usize, gap: f32) -> bool {
    let corners = face.map(|i| rest[i as usize]);
    closest_on_triangle(rest[v], &corners).0.distance(rest[v]) >= gap
}

/// One vertex–triangle constraint: `v` stays `gap` in front of the triangle, on its side at
/// `from`, when it is near the triangle or has crossed it inside its edges.
fn separate(p: &mut [Vec3], from: &[Vec3], w: &[f32], face: [u32; 3], v: usize, gap: f32) {
    let corners = face.map(|i| p[i as usize]);
    let n = normal(&corners);
    if n == Vec3::ZERO {
        return;
    }
    let before = face.map(|i| from[i as usize]);
    let side = if (from[v] - before[0]).dot(normal(&before).try_normalize().unwrap_or(n)) < 0.0 {
        -n
    } else {
        n
    };
    let (q, bary) = closest_on_triangle(p[v], &corners);
    let ahead = (p[v] - q).dot(side);
    let near = p[v].distance(q) < gap;
    let crossed = ahead < 0.0 && bary.iter().all(|&b| b > 0.0);
    if ahead >= gap || !(near || crossed) {
        return;
    }
    let weights = face.map(|i| w[i as usize]);
    let denom = w[v] + (0..3).map(|k| bary[k] * bary[k] * weights[k]).sum::<f32>();
    if denom <= 0.0 {
        return;
    }
    let lambda = (gap - ahead) / denom;
    p[v] += side * (lambda * w[v]);
    for k in 0..3 {
        p[face[k] as usize] -= side * (lambda * bary[k] * weights[k]);
    }
}
