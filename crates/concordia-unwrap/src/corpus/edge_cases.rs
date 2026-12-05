//! Small hand-built meshes for the cases unwrappers get wrong (`libm` trigonometry, so they are
//! the same on every platform).

use std::f32::consts::TAU;

use super::CorpusError;

type Mesh = (Vec<[f32; 3]>, Vec<u32>);

/// The edge case named `name`.
pub(super) fn build(name: &'static str) -> Result<Mesh, CorpusError> {
    match name {
        "one_triangle" => Ok((
            vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            vec![0, 1, 2],
        )),
        "plane_grid" => Ok(plane_grid(16)),
        "open_cylinder" => Ok(open_cylinder(32, 8)),
        "non_manifold_edge" => Ok(non_manifold_edge()),
        "zero_area_triangles" => Ok(zero_area_triangles()),
        other => Err(CorpusError::UnknownName(other.to_owned())),
    }
}

/// An `n`×`n` quad grid over [0,1]² in XZ (open boundary).
fn plane_grid(n: u32) -> Mesh {
    let side = n + 1;
    let positions = (0..side * side)
        .map(|k| {
            [
                (k % side) as f32 / n as f32,
                0.0,
                (k / side) as f32 / n as f32,
            ]
        })
        .collect();
    (positions, quads(n, n, side, false))
}

/// A unit cylinder along Y without caps: `around` segments (closed), `rings` rows.
fn open_cylinder(around: u32, rings: u32) -> Mesh {
    let positions = (0..=rings)
        .flat_map(|r| {
            (0..around).map(move |s| {
                let a = TAU * s as f32 / around as f32;
                [libm::cosf(a), r as f32 / rings as f32 * 2.0, libm::sinf(a)]
            })
        })
        .collect();
    (positions, quads(around, rings, around, true))
}

/// Triangles for a `w`×`h` grid of quads over rows of `stride` vertices; `wrap` closes each row.
fn quads(w: u32, h: u32, stride: u32, wrap: bool) -> Vec<u32> {
    let mut idx = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let x1 = if wrap { (x + 1) % stride } else { x + 1 };
            let (a, b) = (y * stride + x, y * stride + x1);
            let (c, d) = (a + stride, b + stride);
            idx.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    idx
}

/// Three quads ("pages") sharing one edge along Y.
fn non_manifold_edge() -> Mesh {
    let mut positions = vec![[0.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    let mut indices = Vec::new();
    for k in 0..3u32 {
        let a = TAU * k as f32 / 3.0;
        let (x, z) = (libm::cosf(a), libm::sinf(a));
        let base = positions.len() as u32;
        positions.extend([[x, 0.0, z], [x, 1.0, z]]);
        indices.extend_from_slice(&[0, base, 1, 1, base, base + 1]);
    }
    (positions, indices)
}

/// A 4×4 grid plus a triangle with a repeated vertex and one with three collinear vertices.
fn zero_area_triangles() -> Mesh {
    let (mut positions, mut indices) = plane_grid(4);
    let mid = positions.len() as u32;
    positions.push([0.5, 0.0, 0.0]);
    indices.extend_from_slice(&[0, 0, 1, 0, mid, 4]);
    (positions, indices)
}
