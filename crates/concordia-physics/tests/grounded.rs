//! A character's grounded state (M21 21.27; Unreal's `IsMovingOnGround`/`IsFalling`, Godot's
//! `is_on_floor`/`get_floor_normal`/`is_on_wall`): flat ground, walkable and steep slopes,
//! walking off a ledge, jumping with `CharacterLaunch`, and walls.

mod common;

use common::Sim;
use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use concordia_physics::{
    CharacterController, CharacterLaunch, CharacterMotion, CharacterState, Collider, ColliderShape,
    GroundState, RigidBody,
};
use concordia_scene::builtin::Transform;

fn character(sim: &mut Sim, at: Vec3) -> EntityId {
    let id = sim.ball(Vec3::ZERO, 0.1);
    sim.world.remove::<RigidBody>(id).unwrap();
    sim.world.remove::<Collider>(id).unwrap();
    sim.world.get_mut::<Transform>(id).unwrap().translation = at;
    sim.world
        .insert(id, CharacterController::default())
        .unwrap();
    sim.world.insert(id, CharacterMotion::default()).unwrap();
    id
}

fn block(sim: &mut Sim, center: Vec3, half: Vec3, rotation: Quat) -> EntityId {
    let id = sim.spawn(
        center,
        RigidBody::fixed(),
        Collider::new(ColliderShape::Box { half_extents: half }),
    );
    sim.world.get_mut::<Transform>(id).unwrap().rotation = rotation;
    id
}

fn state(sim: &Sim, id: EntityId) -> CharacterState {
    *sim.world
        .get::<CharacterState>(id)
        .expect("written by the step")
}

fn walk(sim: &mut Sim, id: EntityId, velocity: Vec3) {
    sim.world.get_mut::<CharacterMotion>(id).unwrap().velocity = velocity;
}

/// A slope of `degrees` about Z, its top surface through the origin region, 20 m long.
fn slope(sim: &mut Sim, degrees: f32) -> EntityId {
    let r = Quat::from_rotation_z(degrees.to_radians());
    // The box's top face passes through the world origin: centre half a thickness below it.
    block(
        sim,
        r * Vec3::new(0.0, -0.5, 0.0),
        Vec3::new(10.0, 0.5, 4.0),
        r,
    )
}

#[test]
fn standing_on_flat_ground_is_on_the_floor_with_an_up_normal() {
    let mut sim = Sim::new();
    let ground = sim.ground();
    let c = character(&mut sim, Vec3::new(0.0, 0.05, 0.0));
    sim.step(30);
    let s = state(&sim, c);
    assert!(s.on_floor, "{s:?}");
    assert_eq!(s.ground, GroundState::OnGround);
    assert!(s.floor_normal.abs_diff_eq(Vec3::Y, 1e-3), "{s:?}");
    assert_eq!(s.floor, Some(ground));
    assert!(!s.on_wall && !s.on_ceiling, "{s:?}");
}

#[test]
fn a_walkable_slope_is_floor_and_a_steep_one_is_not() {
    let mut sim = Sim::new();
    let gentle = slope(&mut sim, 25.0);
    let c = character(&mut sim, Vec3::new(0.0, 0.3, 0.0));
    sim.step(40);
    let s = state(&sim, c);
    assert!(s.on_floor, "25 degrees is walkable: {s:?}");
    assert_eq!(s.floor, Some(gentle));
    let tilt = s.floor_normal.angle_between(Vec3::Y).to_degrees();
    assert!(
        (tilt - 25.0).abs() < 1.0,
        "the normal follows the slope: {tilt}"
    );

    let mut sim = Sim::new();
    slope(&mut sim, 60.0);
    let c = character(&mut sim, Vec3::new(0.0, 0.3, 0.0));
    let mut seen_steep = false;
    for _ in 0..40 {
        sim.step(1);
        let s = state(&sim, c);
        assert!(!s.on_floor, "60 degrees is too steep: {s:?}");
        seen_steep |= s.ground == GroundState::OnSteepGround;
    }
    assert!(seen_steep, "it touches the steep ground while sliding");
}

#[test]
fn walking_off_a_ledge_leaves_the_floor_then_lands() {
    let mut sim = Sim::new();
    sim.ground();
    // A 2 m high platform ending at x = 2.
    block(
        &mut sim,
        Vec3::new(-3.0, 1.0, 0.0),
        Vec3::new(5.0, 1.0, 3.0),
        Quat::IDENTITY,
    );
    let c = character(&mut sim, Vec3::new(0.0, 2.05, 0.0));
    sim.step(20);
    assert!(state(&sim, c).on_floor, "on the platform");
    walk(&mut sim, c, Vec3::new(3.0, 0.0, 0.0));
    let mut airborne = 0;
    let mut landed = false;
    for _ in 0..120 {
        sim.step(1);
        let s = state(&sim, c);
        if s.ground == GroundState::InAir {
            airborne += 1;
            assert!(!s.on_floor);
            assert!(s.velocity.y < 0.1, "falling: {s:?}");
        } else if airborne > 0 && s.on_floor {
            landed = true;
            break;
        }
    }
    assert!(airborne > 5, "it fell for a while: {airborne}");
    assert!(landed, "and landed on the ground");
    assert!(sim.pos(c).y.abs() < 0.1, "{}", sim.pos(c));
}

#[test]
fn a_launch_jumps_and_the_character_lands_again() {
    let mut sim = Sim::new();
    sim.ground();
    let c = character(&mut sim, Vec3::new(0.0, 0.05, 0.0));
    sim.step(20);
    assert!(state(&sim, c).on_floor);
    sim.world.insert(c, CharacterLaunch { speed: 5.0 }).unwrap();
    sim.step(1);
    assert!(
        sim.world.get::<CharacterLaunch>(c).is_none(),
        "a launch is used once"
    );
    let s = state(&sim, c);
    assert_eq!(s.ground, GroundState::InAir, "it left the ground: {s:?}");
    assert!(s.velocity.y > 4.0, "{s:?}");
    let mut peak: f32 = 0.0;
    let mut ticks = 1;
    while !state(&sim, c).on_floor && ticks < 200 {
        sim.step(1);
        peak = peak.max(sim.pos(c).y);
        ticks += 1;
    }
    // v^2 / 2g with g = 9.81: about 1.27 m; the flight about 2 v / g = 1.02 s.
    assert!((peak - 1.27).abs() < 0.1, "peak {peak}");
    assert!((50..75).contains(&ticks), "landed after {ticks} ticks");
    assert!(sim.pos(c).y.abs() < 0.05, "{}", sim.pos(c));
}

#[test]
fn a_wall_ahead_is_a_wall_and_not_floor() {
    let mut sim = Sim::new();
    sim.ground();
    let wall = block(
        &mut sim,
        Vec3::new(2.0, 2.0, 0.0),
        Vec3::new(0.5, 2.0, 4.0),
        Quat::IDENTITY,
    );
    let c = character(&mut sim, Vec3::new(0.0, 0.05, 0.0));
    walk(&mut sim, c, Vec3::new(2.0, 0.0, 0.0));
    sim.step(60);
    let s = state(&sim, c);
    assert!(s.on_floor, "still standing: {s:?}");
    assert!(s.on_wall, "pressed against the wall: {s:?}");
    assert!(s.wall_normal.abs_diff_eq(Vec3::NEG_X, 1e-2), "{s:?}");
    assert!(
        sim.pos(c).x < 1.5 - 0.29,
        "stopped by {wall}: {}",
        sim.pos(c)
    );
}

#[test]
fn grounded_state_is_the_same_at_1_and_8_threads() {
    let run = |threads: usize| {
        let mut sim = Sim::with(Default::default(), threads);
        sim.ground();
        slope(&mut sim, 30.0);
        let c = character(&mut sim, Vec3::new(-6.0, 0.05, 0.0));
        walk(&mut sim, c, Vec3::new(2.0, 0.0, 0.5));
        let mut out = Vec::new();
        for tick in 0..120 {
            if tick == 30 {
                sim.world.insert(c, CharacterLaunch { speed: 4.0 }).unwrap();
            }
            sim.step(1);
            let s = state(&sim, c);
            out.push(format!(
                "{s:?} {:?}",
                sim.pos(c).to_array().map(f32::to_bits)
            ));
        }
        out
    };
    assert_eq!(run(1), run(8));
}
