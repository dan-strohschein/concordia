//! Shared fixtures: a skinned cape.
#![allow(dead_code)]

use concordia_assets::MeshData;
use concordia_cloth::SimSpec;

/// A 1 m square cape in the xy plane, hanging from y = 0 down to y = -1, `n` × `n` quads. The
/// left and right halves don't share vertices along x = 0.5 (a UV seam). Joint 0 holds the top,
/// joint 1 the bottom, blended by height.
pub fn cape(n: u32) -> MeshData {
    let mut mesh = MeshData::default();
    let half = n / 2;
    for side in [0..=half, half..=n] {
        let first = mesh.positions.len() as u32;
        let cols = side.end() - side.start() + 1;
        for row in 0..=n {
            for col in side.clone() {
                let (x, y) = (col as f32 / n as f32, -(row as f32) / n as f32);
                mesh.positions.push([x, y, 0.0]);
                mesh.normals.push([0.0, 0.0, 1.0]);
                mesh.tangents.push([1.0, 0.0, 0.0, 1.0]);
                mesh.uv0.push([x, -y]);
                mesh.joints.push([0, 1, 0, 0]);
                mesh.weights.push([1.0 + y, -y, 0.0, 0.0]);
            }
        }
        for row in 0..n {
            for c in 0..cols - 1 {
                let at = |r: u32, c: u32| first + r * cols + c;
                let (a, b, d, e) = (
                    at(row, c),
                    at(row, c + 1),
                    at(row + 1, c),
                    at(row + 1, c + 1),
                );
                mesh.indices.extend([a, d, b, b, d, e]);
            }
        }
    }
    mesh.aabb = MeshData::compute_aabb(&mesh.positions);
    mesh
}

/// A simulation mesh of about 64 triangles.
pub fn spec() -> SimSpec {
    SimSpec {
        triangles: 64,
        max_error: 0.01,
    }
}
