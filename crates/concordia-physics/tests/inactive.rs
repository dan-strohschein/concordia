//! The inactive state in physics (M21 21.6, ADR-0442): an inactive entity, or one under an
//! inactive parent, has no body (no simulation, collisions or raycast hits) and comes back
//! where it was; a hidden one is still simulated.

mod common;

use std::num::NonZeroUsize;

use common::Sim;
use concordia_core::jobs::JobSystem;
use concordia_core::math::{Ray, Vec3};
use concordia_core::time::Tick;
use concordia_physics::{
    CharacterController, CharacterMotion, Collider, ColliderShape, LayerMask, PhysicsDisabled,
    RigidBody,
};
use concordia_scene::builtin::{Hidden, Inactive, Parent, Transform, propagate_activity};
use concordia_terra::{NetRunRole, PredictedRun, SystemCtx};

/// One tick: `scene.activity` first (as the core schedule runs it), then physics.
fn tick(sim: &mut Sim, ticks: u32) {
    let jobs = JobSystem::new(NonZeroUsize::MIN).unwrap();
    for t in 0..ticks {
        let ctx = SystemCtx {
            jobs: &jobs,
            tick: Tick(u64::from(t)),
            dt: common::DT,
            dt_exact: f64::from(common::DT),
            role: NetRunRole::Standalone,
            predicted: PredictedRun::No,
        };
        propagate_activity(&mut sim.world, &ctx);
        sim.step(1);
    }
}

#[test]
fn an_inactive_body_leaves_the_world_and_comes_back_where_it_was() {
    let mut sim = Sim::new();
    let ball = sim.ball(Vec3::new(0.0, 5.0, 0.0), 0.5);
    tick(&mut sim, 1);
    let bodies = sim.physics.body_count();
    sim.world.insert(ball, Inactive {}).unwrap();
    tick(&mut sim, 1);
    assert_eq!(sim.physics.body_count(), bodies - 1);
    let at = sim.pos(ball);
    tick(&mut sim, 30);
    assert_eq!(sim.pos(ball), at, "no gravity while inactive");
    sim.world.remove::<Inactive>(ball).unwrap();
    tick(&mut sim, 30);
    assert_eq!(sim.physics.body_count(), bodies);
    assert!(sim.pos(ball).y < at.y, "back, and falling");
}

#[test]
fn an_inactive_parent_takes_its_childs_collider_and_raycast_hits_away() {
    let mut sim = Sim::new();
    let sphere = || Collider::new(ColliderShape::Sphere { radius: 1.0 });
    let target = sim.spawn(Vec3::new(0.0, 0.0, -5.0), RigidBody::fixed(), sphere());
    let holder = sim
        .world
        .spawn(&mut concordia_core::id::DeterministicIdGen::new(99))
        .unwrap();
    sim.world.insert(holder, Transform::default()).unwrap();
    sim.world.insert(target, Parent(holder)).unwrap();
    let ray = Ray::new(Vec3::ZERO, Vec3::NEG_Z).unwrap();
    tick(&mut sim, 1);
    assert_eq!(
        sim.physics
            .raycast(&ray, 100.0, LayerMask::ALL)
            .map(|h| h.entity),
        Some(target)
    );
    sim.world.insert(holder, Inactive {}).unwrap();
    tick(&mut sim, 1);
    assert!(
        sim.physics.raycast(&ray, 100.0, LayerMask::ALL).is_none(),
        "not picked"
    );
    sim.world.insert(holder, Hidden {}).unwrap();
    sim.world.remove::<Inactive>(holder).unwrap();
    tick(&mut sim, 1);
    assert!(
        sim.physics.raycast(&ray, 100.0, LayerMask::ALL).is_some(),
        "a hidden body still collides"
    );
}

#[test]
fn an_inactive_character_has_no_controller() {
    let mut sim = Sim::new();
    let id = sim.ball(Vec3::ZERO, 0.1);
    sim.world.remove::<RigidBody>(id).unwrap();
    sim.world.remove::<Collider>(id).unwrap();
    sim.world
        .insert(id, CharacterController::default())
        .unwrap();
    let walking = CharacterMotion {
        velocity: Vec3::new(3.0, 0.0, 0.0),
    };
    sim.world.insert(id, walking).unwrap();
    sim.world.insert(id, Inactive {}).unwrap();
    tick(&mut sim, 20);
    assert_eq!(sim.pos(id), Vec3::ZERO, "no controller moves it");
    sim.world.remove::<Inactive>(id).unwrap();
    tick(&mut sim, 20);
    assert!(sim.pos(id).x > 0.5, "walking again: {}", sim.pos(id));
}

#[test]
fn physics_disabled_and_inactive_compose() {
    let mut sim = Sim::new();
    let ball = sim.ball(Vec3::new(0.0, 5.0, 0.0), 0.5);
    tick(&mut sim, 1);
    let bodies = sim.physics.body_count();
    sim.world.insert(ball, Inactive {}).unwrap();
    sim.world.insert(ball, PhysicsDisabled {}).unwrap();
    tick(&mut sim, 1);
    sim.world.remove::<Inactive>(ball).unwrap();
    tick(&mut sim, 1);
    assert_eq!(
        sim.physics.body_count(),
        bodies - 1,
        "still physics-disabled"
    );
    sim.world.remove::<PhysicsDisabled>(ball).unwrap();
    tick(&mut sim, 1);
    assert_eq!(sim.physics.body_count(), bodies);
}
