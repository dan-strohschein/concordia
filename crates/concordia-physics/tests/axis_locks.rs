//! Axis locks, an inertia override and turned collider shapes (M21 21.78): Unreal's BodyInstance
//! Lock Rotation and inertia tensor override, its shape elements' rotation; Godot's
//! `lock_rotation`, `axis_lock_*`, `inertia` and a turned `CollisionShape3D`.

mod common;

use common::Sim;
use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Ray, Vec3};
use concordia_physics::{AxisLocks, Collider, ColliderShape, LayerMask, RigidBody};
use concordia_scene::builtin::Velocity;

/// A 1 m cube spinning at `spin` rad/s about every axis and moving at 2 m/s along x.
fn spinning(sim: &mut Sim, at: Vec3, body: RigidBody) -> EntityId {
    let id = sim.spawn(
        at,
        body,
        Collider::new(ColliderShape::Box {
            half_extents: Vec3::splat(0.5),
        }),
    );
    let v = Velocity {
        linear: Vec3::new(2.0, 0.0, 0.0),
        angular: Vec3::new(3.0, 2.0, 1.0),
    };
    sim.world.insert(id, v).unwrap();
    id
}

fn turned_by(q: Quat) -> f32 {
    q.angle_between(Quat::IDENTITY)
}

#[test]
fn a_rotation_locked_body_flies_upright() {
    let mut sim = Sim::new();
    let free = spinning(&mut sim, Vec3::new(0.0, 20.0, 0.0), RigidBody::dynamic());
    let locked = spinning(
        &mut sim,
        Vec3::new(0.0, 20.0, 5.0),
        RigidBody {
            locks: AxisLocks::ROTATION,
            ..RigidBody::dynamic()
        },
    );
    sim.step(30);
    assert!(turned_by(sim.rot(free)) > 0.5, "the free cube tumbles");
    assert!(
        turned_by(sim.rot(locked)) < 1e-3,
        "the locked cube stays upright: {:?}",
        sim.rot(locked)
    );
    assert!(
        sim.pos(locked).x > 0.9 && sim.pos(locked).y < 20.0,
        "it still moves and falls: {}",
        sim.pos(locked)
    );
}

#[test]
fn a_translation_lock_holds_the_body_on_its_axis() {
    let mut sim = Sim::new();
    let held = spinning(
        &mut sim,
        Vec3::new(0.0, 20.0, 0.0),
        RigidBody {
            locks: AxisLocks {
                translation_y: true,
                ..AxisLocks::default()
            },
            ..RigidBody::dynamic()
        },
    );
    sim.step(30);
    let p = sim.pos(held);
    assert!((p.y - 20.0).abs() < 1e-3, "no fall along a locked Y: {p}");
    assert!(p.x > 0.9, "free along X: {p}");
}

#[test]
fn a_larger_inertia_slows_the_same_spin_less() {
    // The same pushes turn a body of greater inertia less: drop two cubes on one corner of a
    // ledge, one with ten times the shape's inertia.
    let mut sim = Sim::new();
    sim.ground();
    let tip = |sim: &mut Sim, z: f32, inertia: Option<Vec3>| {
        sim.spawn(
            Vec3::new(0.0, 0.25, z),
            RigidBody::fixed(),
            Collider::new(ColliderShape::Box {
                half_extents: Vec3::new(0.25, 0.25, 0.25),
            }),
        );
        sim.spawn(
            Vec3::new(1.0, 1.0, z),
            RigidBody {
                mass: Some(10.0),
                inertia,
                ..RigidBody::dynamic()
            },
            Collider::new(ColliderShape::Box {
                half_extents: Vec3::new(1.0, 0.1, 0.25),
            }),
        )
    };
    let light = tip(&mut sim, 0.0, None);
    let heavy = tip(&mut sim, 3.0, Some(Vec3::splat(100.0)));
    sim.step(20);
    let (l, h) = (turned_by(sim.rot(light)), turned_by(sim.rot(heavy)));
    assert!(l > 0.05, "the plank tips over the ledge: {l}");
    assert!(h < l * 0.5, "ten times the inertia tips slower: {h} vs {l}");
}

#[test]
fn a_turned_collider_shape_stands_as_turned() {
    // A thin 4 m slab turned 90 degrees about Z stands 4 m tall: a ball dropped beside its
    // centre at 3 m hits it, and the same slab unturned lies flat below the ball.
    let mut sim = Sim::new();
    let slab = |rotation: Quat| Collider {
        rotation,
        ..Collider::new(ColliderShape::Box {
            half_extents: Vec3::new(2.0, 0.1, 1.0),
        })
    };
    let standing = sim.spawn(
        Vec3::new(0.0, 2.0, 0.0),
        RigidBody::fixed(),
        slab(Quat::from_rotation_z(std::f32::consts::FRAC_PI_2)),
    );
    let lying = sim.spawn(
        Vec3::new(0.0, 2.0, 10.0),
        RigidBody::fixed(),
        slab(Quat::IDENTITY),
    );
    sim.step(1);
    let hits = |sim: &Sim, origin: Vec3| {
        let ray = Ray::new(origin, Vec3::NEG_X).unwrap();
        sim.physics
            .raycast(&ray, 5.0, LayerMask::ALL)
            .map(|h| h.entity)
    };
    assert_eq!(hits(&sim, Vec3::new(2.0, 3.5, 0.0)), Some(standing));
    assert_eq!(hits(&sim, Vec3::new(2.0, 3.5, 10.0)), None);
    // Flat, the slab is hit only at its own height.
    assert_eq!(hits(&sim, Vec3::new(3.0, 2.0, 10.0)), Some(lying));
}
