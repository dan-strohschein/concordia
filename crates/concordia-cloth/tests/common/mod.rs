//! Shared fixtures: a skinned cape and a hanging sheet.
#![allow(dead_code)]

use concordia_assets::MeshData;
use concordia_cloth::{Cloth, SimSpec, SolverSettings, TetherMode};
use concordia_core::math::{Quat, Vec3};
use concordia_physics::SoftSheet;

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

/// Vertices along each side of the sheet.
pub const N: usize = 11;
/// Metres between the sheet's neighbouring vertices.
pub const SPACING: f32 = 0.1;

/// An n × n sheet hanging in the XY plane from its top row (the oracle's own fixture).
pub fn sheet() -> SoftSheet {
    let mut s = SoftSheet::default();
    for row in 0..N {
        for col in 0..N {
            s.positions.push(Vec3::new(
                col as f32 * SPACING,
                5.0 - row as f32 * SPACING,
                0.0,
            ));
            s.inv_masses.push(if row == 0 { 0.0 } else { 1.0 });
        }
    }
    for row in 0..N - 1 {
        for col in 0..N - 1 {
            let i = (row * N + col) as u32;
            let n = N as u32;
            s.faces.push([i, i + n, i + 1]);
            s.faces.push([i + 1, i + n, i + n + 1]);
        }
    }
    s
}

/// The same sheet held out level (in the XZ plane) from its pinned first row, to swing down.
pub fn level_sheet() -> SoftSheet {
    let mut s = sheet();
    for (v, p) in s.positions.iter_mut().enumerate() {
        let (row, col) = (v / N, v % N);
        *p = Vec3::new(col as f32 * SPACING, 5.0, row as f32 * SPACING);
    }
    s
}

/// The cape's simulation mesh as cloth: the top row skinned, the rest free within 5 cm of the
/// skin, with geodesic tethers. Returns the cloth and its max distances.
pub fn cape_cloth(settings: &SolverSettings) -> (Cloth, Vec<f32>) {
    let sim = concordia_cloth::sim_mesh(&cape(16), &spec()).unwrap();
    let max_distance: Vec<f32> = sim
        .positions
        .iter()
        .map(|p| if p[1] > -1e-4 { 0.0 } else { 0.05 })
        .collect();
    let mass = vec![1.0; sim.positions.len()];
    let cloth = Cloth::from_sim(
        &sim,
        &max_distance,
        &mass,
        settings,
        Some(TetherMode::Geodesic),
    )
    .unwrap();
    (cloth, max_distance)
}

/// The wearer turning and walking: the skinned pose of `rest` at `tick`.
pub fn walking(rest: &[Vec3], tick: u32, dt: f32) -> Vec<Vec3> {
    let t = tick as f32 * dt;
    rest.iter()
        .map(|p| Quat::from_rotation_y(t) * *p + Vec3::new(t, 0.0, 0.0))
        .collect()
}

/// The GPU backend when this machine has one (required with CONCORDIA_REQUIRE_GPU=1).
pub fn gpu() -> Option<concordia_cloth::Backend> {
    use concordia_shaders::{SlangToolchain, SlangcCompiler};
    match concordia_rhi_metal::new_headless() {
        Ok(device) => {
            let compiler =
                SlangcCompiler::new(SlangToolchain::locate().expect("run `just slang-fetch`"));
            let solver = concordia_cloth::GpuSolver::new(std::sync::Arc::from(device), &compiler)
                .expect("the GPU solver builds");
            Some(concordia_cloth::Backend::Gpu(std::sync::Arc::new(solver)))
        }
        Err(e) => {
            assert!(
                !concordia_testkit::gpu_required(),
                "CONCORDIA_REQUIRE_GPU=1 but {e}"
            );
            None
        }
    }
}
