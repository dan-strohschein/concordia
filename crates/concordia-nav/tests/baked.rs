//! Baked navmeshes (M21 21.100, ADR-0535): a volume's own polygons are its navmesh, as they are
//! (Unreal's Runtime Generation Static; a Godot `NavigationMesh`'s baked polygons).

mod common;

use common::{Level, volume_settings};
use concordia_core::math::{Quat, Vec3};
use concordia_nav::{NavBakedMesh, NavError, NavMeshVolume};

/// An L of three quads around an 8 × 8 m hole: (0..8, 0..2), (8..10, 0..2), (8..10, 2..10).
fn l_baked() -> NavBakedMesh {
    let v = |x: f32, z: f32| Vec3::new(x, 0.0, z);
    NavBakedMesh {
        vertices: vec![
            v(0.0, 0.0),
            v(8.0, 0.0),
            v(10.0, 0.0),
            v(0.0, 2.0),
            v(8.0, 2.0),
            v(10.0, 2.0),
            v(8.0, 10.0),
            v(10.0, 10.0),
        ],
        polygons: vec![vec![0, 1, 4, 3], vec![1, 2, 5, 4], vec![4, 5, 7, 6]],
    }
}

/// The L as static floors (what Recast rebuilt from before), one slab per quad.
fn l_floors(level: &mut Level) {
    level.slab(4.0, 1.0, 4.0, 1.0, 0.0);
    level.slab(9.0, 1.0, 1.0, 1.0, 0.0);
    level.slab(9.0, 6.0, 1.0, 4.0, 0.0);
}

fn baked_volume(level: &mut Level, at: Vec3, baked: NavBakedMesh) {
    level.volume(
        at,
        NavMeshVolume {
            baked: Some(baked),
            ..volume_settings(Vec3::new(20.0, 3.0, 20.0))
        },
    );
}

/// M21 21.100 fidelity. Godot walks a region's baked polygons as they are: from (1, 1) to (9, 9)
/// across the L the path bends at the inner corner (8, 2), 2√50 = 14.142 m. Before, Recast
/// rebuilt the floor from the colliders and kept the agent's radius off its edges: the corner is
/// rounded 0.25 m inside, so the path is longer (measured 14.516 m). With the baked polygons it is
/// the polygons' own 14.142 m, and the colliders aren't read.
#[test]
fn a_baked_volume_walks_its_own_polygons() {
    let (from, to) = (Vec3::new(1.0, 0.0, 1.0), Vec3::new(9.0, 0.0, 9.0));
    let want = 2.0 * 50f32.sqrt();
    let mut rebuilt = Level::new();
    l_floors(&mut rebuilt);
    rebuilt.standard_volume(12.0);
    let before = rebuilt.build().path(from, to).expect("a rebuilt path");
    assert!(!before.partial);
    assert!(before.length > want + 0.2, "rebuilt: {}", before.length);
    let mut level = Level::new();
    l_floors(&mut level);
    baked_volume(&mut level, Vec3::ZERO, l_baked());
    let mesh = level.build();
    assert_eq!(mesh.stats().polygons, 3);
    let after = mesh.path(from, to).expect("a baked path");
    assert!(!after.partial);
    assert!(
        (after.length - want).abs() < 1e-2,
        "baked: {}",
        after.length
    );
    println!(
        "rebuilt {:.3} m, baked {:.3} m, want {want:.3} m",
        before.length, after.length
    );
}

/// The volume's transform places the polygons (a region moved 100 m east).
#[test]
fn baked_polygons_follow_the_volume() {
    let mut level = Level::new();
    baked_volume(&mut level, Vec3::new(100.0, 0.0, 0.0), l_baked());
    let mesh = level.build();
    let path = mesh
        .path(Vec3::new(101.0, 0.0, 1.0), Vec3::new(109.0, 0.0, 9.0))
        .expect("moved");
    assert!((path.length - 2.0 * 50f32.sqrt()).abs() < 1e-2, "{path:?}");
    assert!(mesh.nearest_point(Vec3::new(1.0, 0.0, 1.0)).is_none());
}

/// A polygon longer than Detour's six vertices is fanned, and still walked whole; bad polygons
/// are descriptive errors.
#[test]
fn long_and_bad_baked_polygons() {
    let ring: Vec<Vec3> = (0..8)
        .map(|i| {
            let a = -(i as f32) * std::f32::consts::TAU / 8.0;
            Vec3::new(5.0 * a.cos(), 0.0, 5.0 * a.sin())
        })
        .collect();
    let mut level = Level::new();
    let octagon = NavBakedMesh {
        vertices: ring,
        polygons: vec![(0..8).collect()],
    };
    baked_volume(&mut level, Vec3::ZERO, octagon);
    let mesh = level.build();
    assert_eq!(mesh.stats().polygons, 2);
    let path = mesh
        .path(Vec3::new(-4.0, 0.0, 0.0), Vec3::new(4.0, 0.0, 0.0))
        .expect("across");
    assert!((path.length - 8.0).abs() < 1e-2, "{path:?}");
    let mut bad = Level::new();
    let mut broken = l_baked();
    broken.polygons.push(vec![0, 1, 42]);
    let id = bad.entity(Vec3::ZERO, Quat::IDENTITY);
    bad.world
        .insert(
            id,
            NavMeshVolume {
                baked: Some(broken),
                ..NavMeshVolume::default()
            },
        )
        .unwrap();
    let err = concordia_nav::NavInput::gather(&bad.world, id).unwrap_err();
    assert!(
        matches!(&err, NavError::Invalid { message, .. } if message.contains("polygon 3")),
        "{err}"
    );
}
