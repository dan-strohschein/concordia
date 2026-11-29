//! Shared fixtures: a skinned cape and a hanging sheet.
#![allow(dead_code)]

use concordia_assets::MeshData;
use concordia_cloth::{Cloth, Map, Maps, SimSpec, SolverSettings, TetherMode};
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
    let maps = Maps {
        max_distance: Map::PerVertex(max_distance.clone()),
        mass: Map::Uniform(1.0),
        damping: Map::Uniform(settings.damping),
        ..Maps::default()
    };
    let maps = maps.resolve(sim.positions.len()).unwrap();
    let cloth = Cloth::from_sim(&sim, &maps, settings, Some(TetherMode::Geodesic)).unwrap();
    (cloth, max_distance)
}

/// [`cape_cloth`] painted (8.16): stiffness from 0.3 at the left edge to 1 at the right, damping
/// growing down the cape, and a 2 cm backstop behind every free vertex.
pub fn painted_cape(settings: &SolverSettings) -> Cloth {
    let sim = concordia_cloth::sim_mesh(&cape(16), &spec()).unwrap();
    let per =
        |f: fn([f32; 3]) -> f32| Map::PerVertex(sim.positions.iter().map(|&p| f(p)).collect());
    let maps = Maps {
        max_distance: per(|p| if p[1] > -1e-4 { 0.0 } else { 0.05 }),
        stiffness: per(|p| 0.3 + 0.7 * p[0]),
        damping: per(|p| 0.1 - 2.0 * p[1]),
        backstop_radius: Map::Uniform(0.02),
        mass: Map::Uniform(1.0),
        ..Maps::default()
    };
    let maps = maps.resolve(sim.positions.len()).unwrap();
    Cloth::from_sim(&sim, &maps, settings, Some(TetherMode::Geodesic)).unwrap()
}

/// The wearer turning and walking: the skinned pose of `rest` at `tick`.
pub fn walking(rest: &[Vec3], tick: u32, dt: f32) -> Vec<Vec3> {
    let t = tick as f32 * dt;
    rest.iter()
        .map(|p| Quat::from_rotation_y(t) * *p + Vec3::new(t, 0.0, 0.0))
        .collect()
}

/// The GPU backend on `CONCORDIA_BACKEND`'s device (else this platform's) when this machine has
/// one; required by `CONCORDIA_REQUIRE_GPU=1` (Metal) or `CONCORDIA_REQUIRE_VULKAN=1`.
pub fn gpu() -> Option<concordia_cloth::Backend> {
    use concordia_shaders::{SlangToolchain, SlangcCompiler};
    let choice = concordia_rhi_select::BackendChoice::Auto;
    let backend = concordia_rhi_select::choose_from_env(choice).expect("a backend");
    match concordia_rhi_select::new_headless(backend) {
        Ok(device) => {
            let compiler =
                SlangcCompiler::new(SlangToolchain::locate().expect("run `just slang-fetch`"));
            let solver = concordia_cloth::GpuSolver::new(std::sync::Arc::from(device), &compiler)
                .expect("the GPU solver builds");
            Some(concordia_cloth::Backend::Gpu(std::sync::Arc::new(solver)))
        }
        Err(e) => {
            assert!(
                !concordia_testkit::device_required(backend),
                "no {backend:?} device: {e}"
            );
            None
        }
    }
}

/// Joints of the arm, along +x: the shoulder at 0, the elbow at [`ELBOW`], the hand at
/// [`HAND`] (a leaf).
pub const ELBOW: f32 = 0.5;
/// Where the hand joint is.
pub const HAND: f32 = 1.0;
/// Where the arm's tube ends.
pub const ARM_END: f32 = 1.2;

/// The arm's tube radius at `x`: 12 cm at the shoulder, tapering to 8 cm at the hand, then even.
pub fn arm_radius(x: f32) -> f32 {
    0.12 - 0.04 * x.min(HAND)
}

/// A three-joint arm along +x (shoulder, elbow, hand), bound at rest.
pub fn arm_skeleton() -> concordia_anim::Skeleton {
    use concordia_anim::{Joint, Skeleton};
    use concordia_core::math::Mat4;
    use concordia_scene::builtin::Transform;
    let joint = |name: &str, parent: Option<usize>, local: f32, at: f32| Joint {
        name: name.into(),
        parent,
        offset: Mat4::IDENTITY,
        rest: Transform {
            translation: Vec3::new(local, 0.0, 0.0),
            ..Transform::default()
        },
        inverse_bind: Mat4::from_translation(Vec3::new(-at, 0.0, 0.0)),
    };
    Skeleton::new(vec![
        joint("shoulder", None, 0.0, 0.0),
        joint("elbow", Some(0), ELBOW, ELBOW),
        joint("hand", Some(1), HAND - ELBOW, HAND),
    ])
    .unwrap()
}

/// The arm's skinned tube: rings every 5 cm, 16 vertices each. Each vertex is held 70% by the
/// joint of its own bone and 30% by the next one (the hand's are the hand's alone).
pub fn arm_mesh() -> MeshData {
    let mut mesh = MeshData::default();
    let (rings, around) = (25u32, 16u32);
    for ring in 0..rings {
        let x = ring as f32 * ARM_END / (rings - 1) as f32;
        let bone = if x < ELBOW {
            0
        } else if x < HAND {
            1
        } else {
            2
        };
        let (joints, weights) = match bone {
            2 => ([2, 0, 0, 0], [1.0, 0.0, 0.0, 0.0]),
            b => ([b, b + 1, 0, 0], [0.7, 0.3, 0.0, 0.0]),
        };
        for k in 0..around {
            let a = k as f32 * std::f32::consts::TAU / around as f32;
            let (y, z) = (a.cos(), a.sin());
            let r = arm_radius(x);
            mesh.positions.push([x, r * y, r * z]);
            mesh.normals.push([0.0, y, z]);
            mesh.tangents.push([1.0, 0.0, 0.0, 1.0]);
            mesh.uv0.push([x, k as f32 / around as f32]);
            mesh.joints.push(joints);
            mesh.weights.push(weights);
        }
    }
    for ring in 0..rings - 1 {
        for k in 0..around {
            let at = |r: u32, k: u32| r * around + k % around;
            let (a, b, c, d) = (
                at(ring, k),
                at(ring, k + 1),
                at(ring + 1, k),
                at(ring + 1, k + 1),
            );
            mesh.indices.extend([a, c, b, b, c, d]);
        }
    }
    mesh.aabb = MeshData::compute_aabb(&mesh.positions);
    mesh
}

/// The arm's skinning matrices with the elbow bent by `bend` radians about z (up) and the
/// shoulder moved by `shift`.
pub fn arm_palette(bend: f32, shift: Vec3) -> Vec<concordia_core::math::Mat4> {
    let skeleton = arm_skeleton();
    let mut pose = skeleton.rest_pose();
    pose.bones[0].translation += shift;
    pose.bones[1].rotation = Quat::from_rotation_z(bend);
    skeleton.palette(&pose).unwrap()
}

/// A free n × n sheet (no pins) lying flat in the XZ plane, centred on `centre`.
pub fn free_sheet(n: usize, spacing: f32, centre: Vec3) -> SoftSheet {
    let mut s = SoftSheet::default();
    let half = (n - 1) as f32 * spacing / 2.0;
    for row in 0..n {
        for col in 0..n {
            let (x, z) = (col as f32 * spacing - half, row as f32 * spacing - half);
            s.positions.push(centre + Vec3::new(x, 0.0, z));
            s.inv_masses.push(1.0);
        }
    }
    for row in 0..n - 1 {
        for col in 0..n - 1 {
            let i = (row * n + col) as u32;
            let n = n as u32;
            s.faces.push([i, i + n, i + 1]);
            s.faces.push([i + 1, i + n, i + n + 1]);
        }
    }
    s
}

/// The signed distance from `p` to the convex hull of the spheres at `a` (radius `ra`) and `b`
/// (radius `rb`), by brute force: that hull is the union of the spheres between them, so outside
/// it the distance is the least over many of them (an independent oracle for the solver's).
pub fn round_distance(p: Vec3, a: Vec3, b: Vec3, ra: f32, rb: f32) -> f32 {
    (0..=2000)
        .map(|k| {
            let t = k as f32 / 2000.0;
            p.distance(a.lerp(b, t)) - (ra + (rb - ra) * t)
        })
        .fold(f32::INFINITY, f32::min)
}
