//! Teleports (M21 21.43; Unreal's `SetActorLocation(.., bTeleport)` / `TeleportTo`, Godot's
//! `global_position = …` on a body): a `Transform` changed from outside the step moves a dynamic
//! body or a character there at the next step, keeping its velocity; `Teleport` also moves a
//! kinematic body without sweeping and can drop the velocity; the step removes it. The same at 1
//! and 8 threads.

mod common;

use common::{DT, Sim, body};
use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use concordia_physics::{
    BodyKind, CharacterController, CharacterMotion, Collider, ColliderShape, Impulse, RigidBody,
    Teleport,
};
use concordia_scene::builtin::{Transform, Velocity};

fn sliding(sim: &mut Sim, at: Vec3, speed: f32) -> EntityId {
    let id = sim.spawn(
        at,
        RigidBody {
            gravity_scale: 0.0,
            ..RigidBody::dynamic()
        },
        Collider::new(ColliderShape::Sphere { radius: 0.5 }),
    );
    let push = Impulse {
        linear: Vec3::new(speed, 0.0, 0.0),
        angular: Vec3::ZERO,
    };
    sim.world.insert(id, push).unwrap();
    id
}

fn character(sim: &mut Sim, at: Vec3) -> EntityId {
    let id = sim.ball(at, 0.1);
    sim.world.remove::<RigidBody>(id).unwrap();
    sim.world.remove::<Collider>(id).unwrap();
    sim.world.get_mut::<Transform>(id).unwrap().translation = at;
    sim.world
        .insert(id, CharacterController::default())
        .unwrap();
    sim.world.insert(id, CharacterMotion::default()).unwrap();
    id
}

fn place(sim: &mut Sim, id: EntityId, to: Vec3) {
    sim.world.get_mut::<Transform>(id).unwrap().translation = to;
}

#[test]
fn a_dynamic_body_moved_from_outside_teleports_and_keeps_its_velocity() {
    let mut sim = Sim::new();
    let b = sliding(&mut sim, Vec3::new(0.0, 5.0, 0.0), 1.0);
    sim.step(5);
    let (x, speed) = (sim.pos(b).x, sim.speed(b));
    assert!(speed > 0.0);
    place(&mut sim, b, Vec3::new(x, 5.0, 20.0));
    sim.step(1);
    let p = sim.pos(b);
    assert!((p.z - 20.0).abs() < 1e-5, "{p:?}");
    assert!((p.x - (x + speed * DT)).abs() < 1e-5, "kept sliding: {p:?}");
    assert!(
        (sim.speed(b) - speed).abs() < 1e-5,
        "{} vs {speed}",
        sim.speed(b)
    );
    // Untouched, it never jumps again.
    sim.step(1);
    assert!((sim.pos(b).z - 20.0).abs() < 1e-5);
}

#[test]
fn a_rotation_set_from_outside_turns_the_body() {
    let mut sim = Sim::new();
    let b = sim.spawn(
        Vec3::new(0.0, 5.0, 0.0),
        RigidBody {
            gravity_scale: 0.0,
            ..RigidBody::dynamic()
        },
        Collider::new(ColliderShape::Box {
            half_extents: Vec3::splat(0.5),
        }),
    );
    sim.step(2);
    let turned = Quat::from_rotation_y(1.0);
    sim.world.get_mut::<Transform>(b).unwrap().rotation = turned;
    sim.step(1);
    assert!(sim.rot(b).abs_diff_eq(turned, 1e-5), "{:?}", sim.rot(b));
}

#[test]
fn teleport_can_drop_the_velocity_and_is_removed() {
    let mut sim = Sim::new();
    let b = sliding(&mut sim, Vec3::new(0.0, 5.0, 0.0), 3.0);
    sim.step(3);
    place(&mut sim, b, Vec3::new(-4.0, 5.0, 0.0));
    let stop = Teleport {
        reset_velocity: true,
    };
    sim.world.insert(b, stop).unwrap();
    sim.step(1);
    assert!(
        sim.pos(b).abs_diff_eq(Vec3::new(-4.0, 5.0, 0.0), 1e-5),
        "{:?}",
        sim.pos(b)
    );
    assert!(sim.speed(b) < 1e-5, "{}", sim.speed(b));
    assert!(sim.world.get::<Teleport>(b).is_none());
}

#[test]
fn a_kinematic_body_sweeps_unless_teleported() {
    let run = |teleport: bool| {
        let mut sim = Sim::new();
        let k = sim.spawn(
            Vec3::new(0.0, 1.0, 0.0),
            body(BodyKind::Kinematic),
            Collider::new(ColliderShape::Sphere { radius: 0.5 }),
        );
        // A ball in the kinematic body's way: a sweep pushes it, a teleport doesn't.
        let ball = sim.ball(Vec3::new(5.0, 1.0, 0.0), 0.5);
        sim.world.get_mut::<RigidBody>(ball).unwrap().gravity_scale = 0.0;
        sim.step(1);
        place(&mut sim, k, Vec3::new(10.0, 1.0, 0.0));
        if teleport {
            sim.world.insert(k, Teleport::default()).unwrap();
        }
        sim.step(1);
        let after_jump = sim.speed(ball);
        sim.step(1);
        (
            sim.pos(k),
            after_jump,
            sim.world.get::<Teleport>(k).is_some(),
        )
    };
    let (at, ball_speed, left) = run(true);
    assert!(at.abs_diff_eq(Vec3::new(10.0, 1.0, 0.0), 1e-5), "{at:?}");
    assert_eq!(ball_speed, 0.0, "a teleport doesn't sweep through the ball");
    assert!(!left, "the step removes Teleport");
    let (at, _, _) = run(false);
    assert!(at.abs_diff_eq(Vec3::new(10.0, 1.0, 0.0), 1e-4), "{at:?}");
}

#[test]
fn a_character_moved_from_outside_teleports() {
    let mut sim = Sim::new();
    sim.ground();
    let c = character(&mut sim, Vec3::new(0.0, 0.05, 0.0));
    sim.step(20);
    let y = sim.pos(c).y;
    place(&mut sim, c, Vec3::new(7.0, y, -3.0));
    sim.step(1);
    let p = sim.pos(c);
    assert!(
        (p.x - 7.0).abs() < 1e-4 && (p.z + 3.0).abs() < 1e-4,
        "{p:?}"
    );
    sim.step(10);
    let p = sim.pos(c);
    assert!(
        (p.x - 7.0).abs() < 1e-4 && (p.z + 3.0).abs() < 1e-4,
        "stays: {p:?}"
    );
}

#[test]
fn a_characters_velocity_is_never_integrated_as_a_teleport() {
    let mut sim = Sim::new();
    sim.ground();
    let c = character(&mut sim, Vec3::new(0.0, 0.05, 0.0));
    let v = Velocity {
        linear: Vec3::new(5.0, 0.0, 0.0),
        angular: Vec3::ZERO,
    };
    sim.world.insert(c, v).unwrap();
    sim.step(10);
    let driven = sim
        .world
        .resource::<concordia_scene::builtin::Driven>()
        .unwrap();
    assert!(driven.contains(c), "the step drives characters' transforms");
}

#[test]
fn teleports_are_the_same_at_1_and_8_threads() {
    let run = |threads: usize| {
        let mut sim = Sim::with(Default::default(), threads);
        sim.ground();
        let c = character(&mut sim, Vec3::new(0.0, 0.05, 0.0));
        let b = sliding(&mut sim, Vec3::new(0.0, 3.0, 0.0), 2.0);
        let mut trail = Vec::new();
        for tick in 0..30 {
            if tick == 10 {
                place(&mut sim, c, Vec3::new(4.0, 0.05, 4.0));
                place(&mut sim, b, Vec3::new(-3.0, 3.0, 2.0));
            }
            sim.step(1);
            trail.push((sim.pos(c), sim.pos(b), sim.speed(b)));
        }
        trail
    };
    assert_eq!(run(1), run(8));
}
