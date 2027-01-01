//! Mesh distance fields (M9 9.1a): what a built field holds against exact distances, signs and
//! triangle ray casts.

use std::num::NonZeroU32;

use concordia_assets::{MeshData, shapes};
use concordia_bvh::{Bvh, Ray, Triangle};
use concordia_core::math::Vec3;
use concordia_sdf::{MeshSdf, SdfSettings, analytic};

fn settings(resolution: u32) -> SdfSettings {
    SdfSettings {
        resolution: NonZeroU32::new(resolution).unwrap(),
        ..SdfSettings::default()
    }
}

fn build(mesh: &MeshData, resolution: u32) -> MeshSdf {
    MeshSdf::build(&mesh.positions, &mesh.indices, &settings(resolution)).expect("a field")
}

/// A torus in the XZ plane round the origin (`major` to the tube's centre, `minor` its radius).
fn torus(major: f32, minor: f32, rings: u32, sides: u32) -> MeshData {
    let mut positions = Vec::new();
    for i in 0..rings {
        let u = i as f32 / rings as f32 * std::f32::consts::TAU;
        for j in 0..sides {
            let v = j as f32 / sides as f32 * std::f32::consts::TAU;
            let r = major + minor * v.cos();
            positions.push([r * u.cos(), minor * v.sin(), r * u.sin()]);
        }
    }
    let mut indices = Vec::new();
    for i in 0..rings {
        for j in 0..sides {
            let at = |a: u32, b: u32| (a % rings) * sides + (b % sides);
            let (p, q, r, s) = (at(i, j), at(i + 1, j), at(i + 1, j + 1), at(i, j + 1));
            indices.extend([p, r, q, p, s, r]);
        }
    }
    MeshData {
        positions,
        indices,
        ..Default::default()
    }
}

fn triangles(mesh: &MeshData) -> Vec<Triangle> {
    mesh.indices
        .chunks(3)
        .map(|t| Triangle {
            v: [0, 1, 2].map(|k| Vec3::from(mesh.positions[t[k] as usize])),
        })
        .collect()
}

/// Points on a grid through `lo..hi`, `n` per axis.
fn grid(lo: Vec3, hi: Vec3, n: u32) -> Vec<Vec3> {
    let mut points = Vec::new();
    for i in 0..n {
        for j in 0..n {
            for k in 0..n {
                let t = Vec3::new(i as f32, j as f32, k as f32) / (n - 1) as f32;
                points.push(lo + (hi - lo) * t);
            }
        }
    }
    points
}

/// A mesh named for messages, and the exact distance to the shape it approximates.
type Case = (&'static str, MeshData, fn(Vec3) -> f32);

#[test]
fn sdf_of_analytic_shapes_matches_exact_distance() {
    let cases: [Case; 3] = [
        ("sphere", shapes::sphere(1.0, 96, 48), |p| {
            analytic::sphere(p, Vec3::ZERO, 1.0)
        }),
        ("box", shapes::cube([1.6, 1.0, 0.6]), |p| {
            analytic::cuboid(p, Vec3::ZERO, Vec3::new(0.8, 0.5, 0.3))
        }),
        ("torus", torus(1.0, 0.35, 96, 48), |p| {
            analytic::torus(p, Vec3::ZERO, 1.0, 0.35)
        }),
    ];
    for (name, mesh, exact) in cases {
        let field = build(&mesh, 48);
        let half = field.voxel(0) * 0.5;
        let band = field.band_width();
        let (lo, hi) = field.bounds();
        let mut checked = 0;
        for p in grid(lo, hi, 21) {
            let want = exact(p);
            if want.abs() >= band - half {
                continue; // outside the narrow band the field only keeps the sign
            }
            let got = field.distance(p);
            // Half a voxel, plus the tessellation's chord error.
            assert!(
                (got - want).abs() <= half + 0.004,
                "{name} at {p}: {got} vs {want}"
            );
            checked += 1;
        }
        assert!(checked > 100, "{name}: {checked} points in the band");
    }
}

#[test]
fn analytic_shapes_are_exact_distances() {
    assert_eq!(
        analytic::sphere(Vec3::new(3.0, 0.0, 0.0), Vec3::ZERO, 1.0),
        2.0
    );
    assert_eq!(
        analytic::cuboid(Vec3::new(0.0, 2.0, 0.0), Vec3::ZERO, Vec3::ONE),
        1.0
    );
    assert_eq!(analytic::cuboid(Vec3::ZERO, Vec3::ZERO, Vec3::ONE), -1.0);
    assert!((analytic::torus(Vec3::new(2.0, 0.0, 0.0), Vec3::ZERO, 1.5, 0.25) - 0.25).abs() < 1e-6);
    assert_eq!(analytic::smooth_min(1.0, 2.0, 0.0), 1.0);
    assert!(
        analytic::smooth_min(1.0, 1.0, 0.5) < 1.0,
        "blended below both"
    );
}

#[test]
fn sdf_sign_is_correct_for_closed_and_reports_open_meshes() {
    let cube = shapes::cube([2.0, 2.0, 2.0]);
    let field = build(&cube, 32);
    assert!(!field.open(), "a cube is closed");
    assert!(field.distance(Vec3::ZERO) < 0.0, "inside");
    assert!(field.distance(Vec3::new(0.5, -0.3, 0.2)) < 0.0, "inside");
    assert!(field.distance(Vec3::new(1.4, 0.0, 0.0)) > 0.0, "outside");
    assert!(
        field.distance(Vec3::new(5.0, 5.0, 5.0)) > 0.0,
        "far outside"
    );
    // The cube without its top face: reported open, not guessed closed.
    let mut open = cube.clone();
    let top = triangles(&cube)
        .iter()
        .position(|t| t.v.iter().all(|v| v.y > 0.99))
        .expect("a top triangle");
    open.indices.drain(top * 3..top * 3 + 3);
    assert!(build(&open, 32).open(), "a missing triangle opens it");
}

/// A valley along z (its cross-section's corners), facing up.
fn valley() -> MeshData {
    let section = [(-4.0, 6.0), (-2.0, 0.0), (2.0, 0.0), (4.0, 6.0)];
    let positions: Vec<[f32; 3]> = section
        .iter()
        .flat_map(|&(x, y)| [[x, y, -10.0], [x, y, 10.0]])
        .collect();
    let indices = (0..3u32).flat_map(|k| [0, 1, 2, 2, 1, 3].map(|i| 2 * k + i));
    MeshData {
        indices: indices.collect(),
        normals: vec![[0.0, 1.0, 0.0]; positions.len()],
        positions,
        ..MeshData::default()
    }
}

/// An open sheet's sides are its surface's: the air in a valley is outside however much of it the
/// valley surrounds, and the ground under it inside.
#[test]
fn the_air_over_an_open_sheet_is_outside() {
    let field = build(&valley(), 48);
    assert!(field.open());
    for z in [-7.0, 0.0, 7.0] {
        for (x, y) in [(0.0, 0.5), (0.0, 2.0), (1.8, 1.0), (-2.5, 3.0), (0.0, 5.5)] {
            let d = field.distance(Vec3::new(x, y, z));
            assert!(d > 0.0, "air at {x}, {y}, {z}: {d}");
        }
        for (x, y) in [(0.0, -0.5), (1.9, -0.6), (3.5, 2.0), (-3.5, 2.0)] {
            let d = field.distance(Vec3::new(x, y, z));
            assert!(d < 0.0, "ground at {x}, {y}, {z}: {d}");
        }
    }
}

/// Past an open mesh's rim nothing is inside: under a cube without its bottom, unlike in it.
#[test]
fn a_rim_has_no_behind() {
    let mut cube = shapes::cube([2.0, 2.0, 2.0]);
    let under = |t: &Triangle| t.v.iter().all(|v| v.y < -0.99);
    let kept = triangles(&cube).into_iter().zip(cube.indices.chunks(3));
    cube.indices = kept
        .filter(|(t, _)| !under(t))
        .flat_map(|(_, i)| i.to_vec())
        .collect();
    let field = build(&cube, 32);
    assert!(field.distance(Vec3::new(0.0, 0.5, 0.0)) < 0.0, "in it");
    for p in [
        Vec3::new(0.0, -1.1, 0.0),
        Vec3::new(0.9, -1.1, 0.3),
        Vec3::new(1.1, 0.0, 0.0),
    ] {
        assert!(field.distance(p) > 0.0, "{p} is outside");
    }
}

#[test]
fn sdf_build_is_deterministic_and_cached() {
    let mesh = torus(1.0, 0.3, 48, 24);
    let a = build(&mesh, 32);
    let b = build(&mesh, 32);
    assert_eq!(a.encode(), b.encode(), "the same bytes every build");
    let dir = tempfile::tempdir().unwrap();
    let ddc = concordia_core::ddc::Ddc::new(dir.path().to_path_buf());
    let (first, cached) =
        MeshSdf::build_cached(&ddc, &mesh.positions, &mesh.indices, &settings(32)).unwrap();
    assert!(!cached, "built the first time");
    let (second, cached) =
        MeshSdf::build_cached(&ddc, &mesh.positions, &mesh.indices, &settings(32)).unwrap();
    assert!(cached, "read back the second time");
    assert_eq!(first.encode(), second.encode());
    assert_eq!(first.encode(), a.encode());
    let (_, cached) =
        MeshSdf::build_cached(&ddc, &mesh.positions, &mesh.indices, &settings(24)).unwrap();
    assert!(!cached, "other settings are another field");
}

#[test]
fn sphere_trace_hits_match_triangle_raycast() {
    let mesh = torus(1.0, 0.35, 64, 32);
    let field = build(&mesh, 48);
    let bvh = Bvh::build(&triangles(&mesh));
    let voxel = field.voxel(0);
    let (mut hits, mut grazes) = (0, 0);
    // A ray passing within half a voxel of the surface stops there (the minimum thickness that
    // keeps thin walls solid): it must really be that close.
    let grazed = |ray: &Ray, t: f32| {
        let p = ray.origin + ray.dir * t;
        bvh.closest(p, voxel).is_some()
    };
    for i in 0..400 {
        let a = i as f32 * 2.399_963; // golden angle
        let y = 1.0 - 2.0 * (i as f32 + 0.5) / 400.0;
        let origin = Vec3::new(
            a.cos() * (1.0 - y * y).sqrt(),
            y,
            a.sin() * (1.0 - y * y).sqrt(),
        ) * 4.0;
        let target = Vec3::new(
            (a * 3.1).cos() * 1.0,
            0.1 * (a * 7.0).sin(),
            (a * 3.1).sin(),
        );
        let ray = Ray {
            origin,
            dir: (target - origin).normalize(),
            t_min: 0.0,
            t_max: 20.0,
        };
        let exact = bvh.intersect(&ray).map(|h| h.t);
        let traced = field.trace(&ray);
        match (exact, traced) {
            (Some(e), Some(t)) if (e - t).abs() <= voxel => hits += 1,
            (Some(e), Some(t)) => {
                assert!(t < e && grazed(&ray, t), "ray {i}: traced {t}, cast {e}");
                grazes += 1;
            }
            (None, None) => {}
            (None, Some(t)) => {
                assert!(
                    grazed(&ray, t),
                    "ray {i}: a hit at {t} far from any triangle"
                );
                grazes += 1;
            }
            (Some(e), None) => panic!("ray {i}: the field missed a hit at {e}"),
        }
    }
    assert!(hits > 100, "{hits} rays hit");
    assert!(grazes * 20 < hits, "{grazes} grazes in {hits} hits");
}

#[test]
fn thin_walls_keep_a_minimum_thickness() {
    // A 10 cm wall in a field whose voxels are 25 cm: no ray straight at it passes through.
    let wall = shapes::cube([0.1, 4.0, 4.0]);
    let field = MeshSdf::build(
        &wall.positions,
        &wall.indices,
        &SdfSettings {
            resolution: NonZeroU32::new(16).unwrap(),
            ..SdfSettings::default()
        },
    )
    .unwrap();
    assert!(
        field.voxel(0) > 0.2,
        "voxels coarser than the wall: {}",
        field.voxel(0)
    );
    for k in 0..49 {
        let (y, z) = ((k / 7) as f32 * 0.4 - 1.2, (k % 7) as f32 * 0.4 - 1.2);
        for side in [-1.0f32, 1.0] {
            let ray = Ray {
                origin: Vec3::new(3.0 * side, y, z),
                dir: Vec3::new(-side, 0.0, 0.0),
                t_min: 0.0,
                t_max: 10.0,
            };
            let t = field
                .trace(&ray)
                .unwrap_or_else(|| panic!("passed through at {y}, {z}"));
            assert!(
                (t - 2.95).abs() <= field.voxel(0),
                "hit at {t}, the wall's face is at 2.95"
            );
        }
    }
}

#[test]
fn settings_and_meshes_are_validated() {
    let cube = shapes::cube([1.0; 3]);
    let bad_band = SdfSettings {
        band: 0,
        ..settings(16)
    };
    assert!(MeshSdf::build(&cube.positions, &cube.indices, &bad_band).is_err());
    let too_fine = settings(2048);
    assert!(MeshSdf::build(&cube.positions, &cube.indices, &too_fine).is_err());
    assert!(
        MeshSdf::build(&cube.positions, &[0, 1], &settings(16)).is_err(),
        "not triangles"
    );
    assert!(
        MeshSdf::build(&cube.positions, &[0, 1, 999], &settings(16)).is_err(),
        "a bad index"
    );
    assert!(MeshSdf::build(&[], &[], &settings(16)).is_err(), "nothing");
    let nan = [[f32::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
    assert!(
        MeshSdf::build(&nan, &[0, 1, 2], &settings(16)).is_err(),
        "not finite"
    );
}

#[test]
fn coarser_mips_halve_the_voxels() {
    let mesh = shapes::sphere(1.0, 48, 24);
    let field = MeshSdf::build(
        &mesh.positions,
        &mesh.indices,
        &SdfSettings {
            mips: 3,
            ..settings(32)
        },
    )
    .unwrap();
    assert_eq!(field.levels(), 3);
    assert!((field.voxel(1) - 2.0 * field.voxel(0)).abs() < 1e-6);
    assert!((field.voxel(2) - 4.0 * field.voxel(0)).abs() < 1e-6);
    let p = Vec3::new(0.0, 1.2, 0.0);
    let coarse = field.distance_at(2, p);
    assert!(
        (coarse - 0.2).abs() <= field.voxel(2) * 0.5 + 0.01,
        "{coarse}"
    );
}
