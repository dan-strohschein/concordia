//! The global distance field's clipmap (M9 9.2a): levels round the camera that scroll by whole
//! bricks, rebuilding only what enters them or what changed, and the CPU union it is composed to.

use std::collections::BTreeSet;
use std::num::NonZeroU32;

use concordia_assets::shapes;
use concordia_core::math::{IVec3, Mat4, Vec3};
use concordia_photon::clipmap::{Clipmap, ClipmapSettings, union_distance};
use concordia_sdf::{MeshSdf, SdfSettings, analytic};

fn settings() -> ClipmapSettings {
    ClipmapSettings {
        levels: 3,
        bricks: NonZeroU32::new(8).unwrap(),
        brick_voxels: NonZeroU32::new(8).unwrap(),
        voxel: 0.25,
    }
}

/// Everything dirty in every level, taken.
fn drain(map: &mut Clipmap) -> Vec<usize> {
    (0..map.levels())
        .map(|k| map.take_dirty(k, usize::MAX).len())
        .collect()
}

#[test]
fn clipmap_scrolls_without_full_rebuild() {
    let mut map = Clipmap::new(settings()).unwrap();
    // Level 0's bricks are 2 m: the camera sits mid-brick so small moves cross nothing.
    let at = Vec3::new(1.0, 1.0, 1.0);
    map.follow(at);
    assert_eq!(
        drain(&mut map),
        [512, 512, 512],
        "the first frame fills every brick"
    );
    map.follow(at + Vec3::new(0.4, -0.3, 0.2));
    assert_eq!(
        drain(&mut map),
        [0, 0, 0],
        "a move within a brick rebuilds nothing"
    );
    map.follow(at + Vec3::new(2.0, 0.0, 0.0));
    let moved = drain(&mut map);
    assert_eq!(
        moved[0], 64,
        "one brick along x: level 0 rebuilds the slab that entered"
    );
    assert!(
        moved.iter().all(|&n| n <= 64),
        "no level rebuilds more: {moved:?}"
    );
    let far = Vec3::new(500.0, 0.0, 0.0);
    map.follow(far);
    assert_eq!(
        drain(&mut map),
        [512, 512, 512],
        "a jump past a level refills it"
    );
}

#[test]
fn moving_one_instance_updates_only_its_bricks() {
    let mut map = Clipmap::new(settings()).unwrap();
    map.follow(Vec3::ZERO);
    drain(&mut map);
    let (lo, hi) = (Vec3::new(1.0, 0.0, 1.0), Vec3::new(1.5, 2.0, 1.5));
    map.mark_changed(lo, hi);
    for k in 0..map.levels() {
        let dirty: BTreeSet<[i32; 3]> = map
            .take_dirty(k, usize::MAX)
            .into_iter()
            .map(|b| b.to_array())
            .collect();
        let brick = map.brick_size(k);
        let margin = map.margin(k);
        let (glo, ghi) = (lo - Vec3::splat(margin), hi + Vec3::splat(margin));
        let want: BTreeSet<[i32; 3]> = map
            .bricks_in(k)
            .filter(|b| {
                let (blo, bhi) = (b.as_vec3() * brick, (b.as_vec3() + Vec3::ONE) * brick);
                blo.cmplt(ghi).all() && bhi.cmpgt(glo).all()
            })
            .map(|b| b.to_array())
            .collect();
        assert!(!want.is_empty(), "level {k} has bricks round the change");
        assert_eq!(
            dirty, want,
            "level {k}: exactly the bricks the change touches"
        );
    }
    map.mark_changed(Vec3::splat(1000.0), Vec3::splat(1001.0));
    assert_eq!(
        drain(&mut map),
        [0, 0, 0],
        "a change outside every level touches nothing"
    );
}

#[test]
fn rebuilds_are_spread_by_a_budget_nearest_first() {
    let mut map = Clipmap::new(settings()).unwrap();
    map.follow(Vec3::ZERO);
    let first = map.take_dirty(0, 10);
    assert_eq!(first.len(), 10);
    assert_eq!(map.dirty_count(0), 502, "the rest wait");
    let centre = map.camera_brick(0);
    let dist = |b: &IVec3| (*b - centre).length_squared();
    let worst = first.iter().map(dist).max().unwrap();
    let rest = map.take_dirty(0, usize::MAX);
    assert!(
        rest.iter().all(|b| dist(b) >= worst),
        "the nearest bricks go first"
    );
    let mut again = Clipmap::new(settings()).unwrap();
    again.follow(Vec3::ZERO);
    assert_eq!(again.take_dirty(0, 10), first, "deterministic");
}

#[test]
fn levels_double_and_the_last_reaches_far() {
    let map = Clipmap::new(ClipmapSettings {
        levels: 5,
        ..settings()
    })
    .unwrap();
    for k in 1..5 {
        assert!((map.voxel(k) - 2.0 * map.voxel(k - 1)).abs() < 1e-6);
    }
    let mut map = map;
    map.follow(Vec3::new(3.0, 2.0, -7.0));
    let (lo, hi) = map.level_bounds(4).unwrap();
    assert!(
        (hi - lo).min_element() >= 255.0,
        "the far level spans {}",
        hi - lo
    );
    let toroidal = map.slot(IVec3::new(-1, 9, 17));
    assert_eq!(
        toroidal.to_array(),
        [7, 1, 1],
        "slots wrap the world brick by the count"
    );
}

#[test]
fn union_distance_is_the_nearest_instance() {
    let ball = shapes::sphere(1.0, 64, 32);
    let field = MeshSdf::build(
        &ball.positions,
        &ball.indices,
        &SdfSettings {
            resolution: NonZeroU32::new(32).unwrap(),
            ..SdfSettings::default()
        },
    )
    .unwrap();
    let a = Mat4::from_translation(Vec3::new(-2.0, 0.0, 0.0));
    let b = Mat4::from_scale_rotation_translation(
        Vec3::splat(0.5),
        Default::default(),
        Vec3::new(2.0, 0.0, 0.0),
    );
    let instances = [(&field, a), (&field, b)];
    let tolerance = field.voxel(0) * 0.5 + 0.01;
    for p in [
        Vec3::new(-2.0, 1.2, 0.0),
        Vec3::new(2.0, 0.7, 0.0),
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(-0.8, 0.0, 0.0),
    ] {
        let exact = analytic::sphere(p, Vec3::new(-2.0, 0.0, 0.0), 1.0).min(analytic::sphere(
            p,
            Vec3::new(2.0, 0.0, 0.0),
            0.5,
        ));
        let got = union_distance(&instances, p);
        if exact.abs() < field.band_width() * 0.5 {
            assert!((got - exact).abs() <= tolerance, "at {p}: {got} vs {exact}");
        } else {
            assert!(
                got > 0.0 && got <= exact + tolerance,
                "at {p}: {got} is a safe step under {exact}"
            );
        }
    }
    assert!(
        union_distance(&[], Vec3::ZERO).is_infinite(),
        "nothing is infinitely far"
    );
}

#[test]
fn bad_settings_are_refused() {
    for bad in [
        ClipmapSettings {
            levels: 0,
            ..settings()
        },
        ClipmapSettings {
            levels: 9,
            ..settings()
        },
        ClipmapSettings {
            voxel: 0.0,
            ..settings()
        },
        ClipmapSettings {
            voxel: f32::NAN,
            ..settings()
        },
        ClipmapSettings {
            bricks: NonZeroU32::new(300).unwrap(),
            ..settings()
        },
    ] {
        assert!(Clipmap::new(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn dirty_bricks_can_be_seen_without_taking_them() {
    let mut map = Clipmap::new(settings()).unwrap();
    map.follow(Vec3::ZERO);
    let seen = map.dirty(1);
    assert_eq!(seen.len(), 512);
    assert_eq!(map.dirty_count(1), 512, "still dirty");
    assert!(map.dirty(9).is_empty(), "no such level");
}

#[test]
fn union_distance_follows_a_stretched_instance_along_each_axis() {
    // A floor slab: the unit cube stretched to 8 × 0.2 × 8 m, its top at y = 0.
    let cube = shapes::cube([1.0, 1.0, 1.0]);
    let field = MeshSdf::build(&cube.positions, &cube.indices, &SdfSettings::default()).unwrap();
    let world = Mat4::from_scale_rotation_translation(
        Vec3::new(8.0, 0.2, 8.0),
        Default::default(),
        Vec3::new(0.0, -0.1, 0.0),
    );
    let slab = [(&field, world)];
    // Past the edge along x (stretched 8×), above the top along y (squashed to 0.2×), and past
    // a corner: each near its true distance, never over it.
    for (p, exact) in [
        (Vec3::new(4.35, -0.1, 0.0), 0.35),
        (Vec3::new(1.0, 0.05, 1.0), 0.05),
        (Vec3::new(4.2, -0.1, 4.2), (0.2f32 * 0.2 * 2.0).sqrt()),
        // Past the end and a little above: outside the field's bounds, where the local nearest
        // direction (up, in the slab's squashed y) isn't the world's (along x).
        (
            Vec3::new(-4.6, 0.06, 0.0),
            (0.6f32 * 0.6 + 0.06 * 0.06).sqrt(),
        ),
    ] {
        let got = union_distance(&slab, p);
        assert!(
            got <= exact * 1.05 + 0.01 && got >= exact * 0.6,
            "at {p}: {got}, the slab is {exact} away"
        );
    }
}
