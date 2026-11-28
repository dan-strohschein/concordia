//! Collision (M8 8.9): primitives, world shapes from Jolt, friction and self-collision.

mod common;

use concordia_cloth::world::primitives;
use concordia_cloth::{
    Cloth, ClothState, ColliderSource, Plane, Primitive, SolverSettings, Surroundings,
    WorldColliders,
};
use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::math::{Quat, Ray, Vec3};
use concordia_physics::{
    Collider, ColliderShape, LayerMask, PhysicsRuntime, PhysicsSettings, RigidBody,
};
use concordia_scene::builtin::Transform;
use concordia_terra::World;

const DT: f32 = 1.0 / 60.0;

/// Points around a shape, none on its axis or surface.
fn probes() -> Vec<Vec3> {
    let mut out = Vec::new();
    for i in 0..7 {
        for j in 0..7 {
            for k in 0..7 {
                let f = |n: i32| (n - 3) as f32 * 0.37 + 0.011 * n as f32;
                out.push(Vec3::new(f(i), f(j), f(k)));
            }
        }
    }
    out
}

#[test]
fn round_primitives_measure_distance_exactly() {
    let (a, b) = (Vec3::new(-0.3, 0.1, 0.0), Vec3::new(0.4, -0.2, 0.3));
    let cases = [
        (Primitive::sphere(a, 0.25).unwrap(), a, a, 0.25, 0.25),
        (Primitive::capsule(a, b, 0.2).unwrap(), a, b, 0.2, 0.2),
        (
            Primitive::tapered_capsule(a, b, 0.3, 0.1).unwrap(),
            a,
            b,
            0.3,
            0.1,
        ),
        // One sphere inside the other: the bigger one.
        (
            Primitive::tapered_capsule(a, a + Vec3::X * 0.05, 0.3, 0.1).unwrap(),
            a,
            a,
            0.3,
            0.3,
        ),
    ];
    for (i, (shape, a, b, ra, rb)) in cases.iter().enumerate() {
        for p in probes() {
            let want = common::round_distance(p, *a, *b, *ra, *rb);
            let got = shape.distance(p);
            if want > 0.0 {
                assert!(
                    (got - want).abs() < 1e-4,
                    "case {i} at {p}: {got} vs {want}"
                );
            } else {
                assert!(got <= 1e-6, "case {i} at {p}: inside, but {got}");
            }
        }
    }
}

#[test]
fn convex_primitives_are_inside_every_plane() {
    let planes = [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ]
    .map(|n| Plane::through(n * 0.5, n).unwrap())
    .to_vec();
    let cube = Primitive::convex(planes).unwrap();
    assert!((cube.distance(Vec3::ZERO) + 0.5).abs() < 1e-6);
    assert!((cube.distance(Vec3::new(0.0, 0.8, 0.1)) - 0.3).abs() < 1e-6);
    assert!((cube.distance(Vec3::new(0.4, 0.1, -0.2)) + 0.1).abs() < 1e-6);
    let floor = Primitive::half_space(Vec3::new(0.0, 1.0, 0.0), Vec3::Y * 3.0).unwrap();
    assert!((floor.distance(Vec3::new(5.0, 1.25, -7.0)) - 0.25).abs() < 1e-6);
}

/// A world of static bodies and its physics snapshot.
struct Scene {
    world: World,
    ids: DeterministicIdGen,
}

impl Scene {
    fn new() -> Self {
        Self {
            world: World::new(),
            ids: DeterministicIdGen::new(3),
        }
    }

    fn spawn(&mut self, at: Vec3, rotation: Quat, collider: Collider) -> EntityId {
        let id = self.world.spawn(&mut self.ids).unwrap();
        let t = Transform {
            translation: at,
            rotation,
            ..Transform::default()
        };
        self.world.insert(id, t).unwrap();
        self.world.insert(id, RigidBody::fixed()).unwrap();
        self.world.insert(id, collider).unwrap();
        id
    }

    fn physics(&self) -> PhysicsRuntime {
        let (physics, report) =
            PhysicsRuntime::snapshot(&self.world, PhysicsSettings::default()).unwrap();
        assert!(report.rejected.is_empty(), "{report:?}");
        physics
    }
}

/// Every Jolt shape becomes primitives with the same surface: Jolt's own raycasts land on it.
#[test]
fn jolt_shapes_become_matching_primitives() {
    let tilt = Quat::from_rotation_z(0.3) * Quat::from_rotation_y(0.7);
    let hull = vec![
        Vec3::new(-0.4, -0.3, -0.35),
        Vec3::new(0.45, -0.3, -0.4),
        Vec3::new(0.4, -0.3, 0.42),
        Vec3::new(-0.38, -0.3, 0.4),
        Vec3::new(-0.3, 0.35, -0.25),
        Vec3::new(0.3, 0.3, -0.3),
        Vec3::new(0.25, 0.4, 0.3),
        Vec3::new(-0.3, 0.3, 0.28),
    ];
    let shifted: Vec<Vec3> = hull.iter().map(|p| *p + Vec3::new(0.0, 1.0, 0.0)).collect();
    let mut offset = Collider::new(ColliderShape::Sphere { radius: 0.4 });
    offset.offset = Vec3::new(0.2, 0.1, -0.1);
    let shapes = [
        Collider::new(ColliderShape::Box {
            half_extents: Vec3::new(0.5, 0.3, 0.4),
        }),
        Collider::new(ColliderShape::Sphere { radius: 0.45 }),
        offset,
        Collider::new(ColliderShape::Capsule {
            half_height: 0.3,
            radius: 0.3,
        }),
        Collider::new(ColliderShape::Cylinder {
            half_height: 0.3,
            radius: 0.45,
        }),
        Collider::new(ColliderShape::ConvexHull {
            points: hull.clone(),
        }),
        Collider::new(ColliderShape::Compound {
            parts: vec![hull, shifted],
        }),
    ];
    let mut scene = Scene::new();
    let mut placed = Vec::new();
    for (i, collider) in shapes.iter().enumerate() {
        let at = Vec3::new(i as f32 * 3.0, 0.0, 0.0);
        let rotation = if i == 1 { Quat::IDENTITY } else { tilt };
        placed.push((scene.spawn(at, rotation, collider.clone()), at, collider));
    }
    let physics = scene.physics();
    let all = physics
        .bodies_in_box(Vec3::splat(-10.0), Vec3::splat(30.0), LayerMask::ALL)
        .unwrap();
    assert_eq!(all.len(), shapes.len());
    for (entity, at, collider) in placed {
        let body = all.iter().find(|b| b.entity == entity).unwrap();
        let prims = primitives(body).unwrap();
        assert!(!prims.is_empty(), "{collider:?}");
        let nearest = |p: Vec3| {
            prims
                .iter()
                .map(|s| s.distance(p))
                .fold(f32::INFINITY, f32::min)
        };
        for (dx, dz) in [(0.0, 0.0), (0.1, 0.05), (-0.06, 0.12), (0.12, -0.1)] {
            let from = at + Vec3::new(dx, 10.0, dz);
            let ray = Ray::new(from, Vec3::NEG_Y).unwrap();
            let hit = physics.raycast(&ray, 20.0, LayerMask::ALL).unwrap();
            assert_eq!(hit.entity, entity);
            let on = nearest(hit.point);
            assert!(
                on.abs() < 5e-3,
                "{collider:?}: Jolt's surface is {on} m off"
            );
            assert!(
                nearest(hit.point - Vec3::Y * 0.05) < 0.0,
                "{collider:?}: inside"
            );
            assert!(
                nearest(hit.point + Vec3::Y * 0.05) > 0.0,
                "{collider:?}: outside"
            );
        }
    }
}

/// The box around `state`'s vertices, `margin` bigger on every side.
fn bounds(state: &ClothState, margin: f32) -> (Vec3, Vec3) {
    let lo = state
        .positions
        .iter()
        .fold(Vec3::INFINITY, |m, p| m.min(*p));
    let hi = state
        .positions
        .iter()
        .fold(Vec3::NEG_INFINITY, |m, p| m.max(*p));
    (lo - Vec3::splat(margin), hi + Vec3::splat(margin))
}

#[test]
fn world_collider_from_jolt_stops_a_falling_sheet() {
    let mut scene = Scene::new();
    scene.spawn(
        Vec3::new(0.0, -0.5, 0.0),
        Quat::IDENTITY,
        Collider::new(ColliderShape::Box {
            half_extents: Vec3::new(30.0, 0.5, 30.0),
        }),
    );
    scene.spawn(
        Vec3::new(0.0, 0.25, 0.0),
        Quat::from_rotation_y(0.5),
        Collider::new(ColliderShape::Box {
            half_extents: Vec3::new(0.2, 0.25, 0.2),
        }),
    );
    let physics = scene.physics();
    let source = WorldColliders {
        physics: &physics,
        layers: LayerMask::ALL,
    };
    let settings = SolverSettings::default();
    let s = common::free_sheet(11, 0.1, Vec3::new(0.0, 1.0, 0.0));
    let cloth = Cloth::from_sheet(&s.positions, &s.faces, &s.inv_masses, &settings, None).unwrap();
    let mut state = cloth.rest_state();
    let skinned = cloth.rest().to_vec();
    let mut found = 0;
    for tick in 0..150 {
        let (lo, hi) = bounds(&state, 0.2);
        let around = Surroundings {
            colliders: source.colliders_near(lo, hi).unwrap(),
            ..Surroundings::default()
        };
        assert!(
            around.colliders.len() <= 2,
            "tick {tick}: the floor and the post at most"
        );
        found = found.max(around.colliders.len());
        cloth
            .step_in(&mut state, &skinned, DT, &settings, &around)
            .unwrap();
        let lowest = state
            .positions
            .iter()
            .map(|p| p.y)
            .fold(f32::INFINITY, f32::min);
        assert!(
            lowest >= settings.thickness - 1e-4,
            "tick {tick}: through the floor ({lowest})"
        );
        let centre = state.positions[60].y;
        assert!(centre >= 0.5, "tick {tick}: through the post ({centre})");
    }
    assert_eq!(found, 2, "near the ground, both are found");
    let lowest = state
        .positions
        .iter()
        .map(|p| p.y)
        .fold(f32::INFINITY, f32::min);
    assert!(
        lowest < 0.05,
        "the sheet's edges reach the floor ({lowest})"
    );
}

/// How far a sheet slides along a floor in half a second after being thrown along it at 2 m/s.
fn slide(friction: f32) -> f32 {
    let settings = SolverSettings {
        friction,
        ..SolverSettings::default()
    };
    let start = Vec3::new(0.0, settings.thickness, 0.0);
    let s = common::free_sheet(5, 0.1, start);
    let cloth = Cloth::from_sheet(&s.positions, &s.faces, &s.inv_masses, &settings, None).unwrap();
    let mut state = cloth.rest_state();
    state.velocities.fill(Vec3::new(2.0, 0.0, 0.0));
    let around = Surroundings {
        colliders: vec![Primitive::half_space(Vec3::ZERO, Vec3::Y).unwrap()],
        ..Surroundings::default()
    };
    let skinned = cloth.rest().to_vec();
    for _ in 0..30 {
        cloth
            .step_in(&mut state, &skinned, DT, &settings, &around)
            .unwrap();
    }
    let mean = state.positions.iter().sum::<Vec3>() / state.positions.len() as f32;
    assert!(mean.y > 0.0 && mean.y < 0.02, "on the floor: {mean}");
    mean.x
}

#[test]
fn friction_slows_cloth_sliding_on_a_collider() {
    let free = slide(0.0);
    let rough = slide(1.0);
    assert!(free > 0.8, "without friction it slides on ({free} m)");
    assert!(
        rough < 0.5 * free,
        "friction stops it sooner ({rough} m vs {free} m)"
    );
}

/// Rows of the folded sheet: the bottom layer lies on the floor up to the fold, the top layer
/// (from the fold on) is folded back over it, 10 cm higher and a little to the side.
const FOLD: usize = 5;

/// An 11 × 11 sheet folded in half over itself, above a floor: the top layer is a flap hinged
/// at the fold, which falls onto the bottom layer. Its rest shape is the fold itself, so only
/// gravity moves it (a flat rest shape would yank both layers straight).
fn folded() -> (Cloth, ClothState, SolverSettings) {
    let settings = SolverSettings {
        bend_compliance: None,
        self_collision: Some(0.01),
        ..SolverSettings::default()
    };
    let mut s = common::free_sheet(11, 0.1, Vec3::ZERO);
    for (v, p) in s.positions.iter_mut().enumerate() {
        let (row, col) = (v / 11, v % 11);
        let x = col as f32 * 0.1;
        *p = match row <= FOLD {
            true => Vec3::new(x, 0.02, row as f32 * 0.1),
            false => Vec3::new(x + 0.037, 0.12, (2 * FOLD - row) as f32 * 0.1),
        };
    }
    let cloth = Cloth::from_sheet(&s.positions, &s.faces, &s.inv_masses, &settings, None).unwrap();
    let state = cloth.rest_state();
    (cloth, state, settings)
}

#[test]
fn self_collision_prevents_pass_through_on_a_folded_sheet() {
    let (cloth, mut state, settings) = folded();
    let floor = Primitive::half_space(Vec3::ZERO, Vec3::Y).unwrap();
    let around = Surroundings {
        colliders: vec![floor],
        ..Surroundings::default()
    };
    let skinned = cloth.rest().to_vec();
    let layer = |rows: std::ops::RangeInclusive<usize>, cols: std::ops::RangeInclusive<usize>| {
        move |state: &ClothState| -> Vec<f32> {
            rows.clone()
                .flat_map(|r| cols.clone().map(move |c| r * 11 + c))
                .map(|v| state.positions[v].y)
                .collect()
        }
    };
    let top = layer(FOLD + 2..=9, 1..=9);
    let bottom = layer(0..=FOLD - 1, 0..=10);
    let gap = settings.self_collision.unwrap();
    for tick in 0..120 {
        cloth
            .step_in(&mut state, &skinned, DT, &settings, &around)
            .unwrap();
        let low_top = top(&state).into_iter().fold(f32::INFINITY, f32::min);
        let high_bottom = bottom(&state).into_iter().fold(f32::NEG_INFINITY, f32::max);
        let low_bottom = bottom(&state).into_iter().fold(f32::INFINITY, f32::min);
        assert!(
            low_bottom >= 0.0,
            "tick {tick}: the floor holds the bottom layer ({low_bottom})"
        );
        assert!(
            low_top - high_bottom >= 0.5 * gap,
            "tick {tick}: the top layer ({low_top}) is not above the bottom ({high_bottom})"
        );
    }
    let high_top = top(&state).into_iter().fold(f32::NEG_INFINITY, f32::max);
    assert!(high_top < 0.05, "the top layer has landed ({high_top})");
}
