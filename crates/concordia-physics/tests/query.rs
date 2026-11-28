//! Raycasts and pointer picking (M1 phase 1.7b).

mod common;

use common::Sim;
use concordia_core::math::camera::rh::{proj::directx, view::look_at_mat4};
use concordia_core::math::{Ray, Vec2, Vec3};
use concordia_physics::{Collider, ColliderShape, LayerMask, PhysicsLayer, RigidBody};

#[test]
fn raycast_hits_nearest_body_with_correct_normal_and_entity() {
    let mut sim = Sim::new();
    let sphere = || Collider::new(ColliderShape::Sphere { radius: 1.0 });
    let near = sim.spawn(Vec3::new(0.0, 0.0, -5.0), RigidBody::fixed(), sphere());
    sim.spawn(Vec3::new(0.0, 0.0, -10.0), RigidBody::fixed(), sphere());
    sim.step(1);
    let ray = Ray::new(Vec3::new(0.0, 0.0, 0.0), Vec3::NEG_Z).unwrap();
    let hit = sim
        .physics
        .raycast(&ray, 100.0, LayerMask::ALL)
        .expect("hit");
    assert_eq!(hit.entity, near);
    assert!((hit.distance - 4.0).abs() < 0.05, "{hit:?}");
    assert!(hit.normal.abs_diff_eq(Vec3::Z, 1e-3), "{hit:?}");
    assert!(
        hit.point.abs_diff_eq(Vec3::new(0.0, 0.0, -4.0), 0.05),
        "{hit:?}"
    );
}

#[test]
fn raycast_misses_beyond_max_distance() {
    let mut sim = Sim::new();
    sim.ball(Vec3::new(0.0, 0.0, -50.0), 1.0);
    sim.step(1);
    let ray = Ray::new(Vec3::ZERO, Vec3::NEG_Z).unwrap();
    assert!(sim.physics.raycast(&ray, 10.0, LayerMask::ALL).is_none());
}

#[test]
fn raycast_respects_layer_filter() {
    let mut sim = Sim::new();
    let mut hidden = Collider::new(ColliderShape::Sphere { radius: 1.0 });
    hidden.layer = PhysicsLayer::new(3).unwrap();
    sim.spawn(Vec3::new(0.0, 0.0, -5.0), RigidBody::fixed(), hidden);
    let behind = sim.ball(Vec3::new(0.0, 0.0, -10.0), 1.0);
    sim.step(1);
    let ray = Ray::new(Vec3::ZERO, Vec3::NEG_Z).unwrap();
    let mask = LayerMask::ALL.without(PhysicsLayer::new(3).unwrap());
    assert_eq!(
        sim.physics.raycast(&ray, 100.0, mask).unwrap().entity,
        behind
    );
}

/// Sensors are trigger volumes, not surfaces: rays pass through them (found by the Snuffer in
/// M4 4.13a, whose sight was blocked by a lamp's light).
#[test]
fn raycasts_pass_through_sensors() {
    let mut sim = Sim::new();
    let mut trigger = Collider::new(ColliderShape::Sphere { radius: 3.0 });
    trigger.is_sensor = true;
    sim.spawn(Vec3::new(0.0, 0.0, -5.0), RigidBody::fixed(), trigger);
    let behind = sim.ball(Vec3::new(0.0, 0.0, -12.0), 1.0);
    sim.step(1);
    let ray = Ray::new(Vec3::ZERO, Vec3::NEG_Z).unwrap();
    let hit = sim
        .physics
        .raycast(&ray, 100.0, LayerMask::ALL)
        .expect("hit");
    assert_eq!(hit.entity, behind, "{hit:?}");
}

#[test]
fn ortho_pointer_ray_picks_ground_point() {
    let mut sim = Sim::new();
    let ground = sim.ground();
    sim.step(1);
    let viewport = Vec2::new(1280.0, 720.0);
    let target = Vec3::new(2.0, 0.0, -3.0);
    let view = look_at_mat4(target + Vec3::new(10.0, 10.0, 10.0), target, Vec3::Y);
    let (h, w) = (9.0, 9.0 * viewport.x / viewport.y);
    let proj = directx::orthographic(-w, w, -h, h, 100.0, 0.1);
    let ray =
        concordia_input::pointer_ray(viewport / 2.0, viewport, (proj * view).inverse()).unwrap();
    let hit = sim
        .physics
        .raycast(&ray, 200.0, LayerMask::ALL)
        .expect("ground hit");
    assert_eq!(hit.entity, ground);
    assert!(hit.point.abs_diff_eq(target, 0.01), "{}", hit.point);
}

/// A character's inner body (2.10a, S2b) is for sensors only: a ray straight down through a
/// character standing at the origin still hits the floor at y = 0, 10 m below its start, not the
/// capsule's top. Passes before the fix by design (a guard: characters had no body then).
#[test]
fn raycasts_ignore_a_characters_inner_body() {
    let mut sim = Sim::new();
    let floor = sim.ground();
    let id = sim.ball(Vec3::new(5.0, 0.0, 0.0), 0.1);
    sim.world.remove::<RigidBody>(id).unwrap();
    sim.world.remove::<Collider>(id).unwrap();
    sim.world
        .get_mut::<concordia_scene::builtin::Transform>(id)
        .unwrap()
        .translation = Vec3::ZERO;
    sim.world
        .insert(id, concordia_physics::CharacterController::default())
        .unwrap();
    sim.step(1);
    let ray = Ray::new(Vec3::new(0.0, 10.0, 0.0), Vec3::NEG_Y).unwrap();
    let hit = sim
        .physics
        .raycast(&ray, 100.0, LayerMask::ALL)
        .expect("hit");
    assert_eq!(hit.entity, floor, "{hit:?}");
    assert!((hit.distance - 10.0).abs() < 0.01, "{hit:?}");
}

/// Bodies near a box (M8 8.9: the shapes cloth collides with), from Jolt's broad phase: bodies
/// whose bounds overlap it, with their collider and current pose, in entity order. Sensors,
/// characters' inner bodies and masked layers are left out.
#[test]
fn bodies_overlapping_a_box_come_with_their_shape_and_pose() {
    let mut sim = Sim::new();
    let ground = sim.ground();
    let ball = sim.ball(Vec3::new(0.0, 2.0, 0.0), 0.5);
    sim.ball(Vec3::new(20.0, 2.0, 0.0), 0.5);
    let mut trigger = Collider::new(ColliderShape::Sphere { radius: 1.0 });
    trigger.is_sensor = true;
    sim.spawn(Vec3::new(0.0, 1.0, 0.0), RigidBody::fixed(), trigger);
    let mut hidden = Collider::new(ColliderShape::Sphere { radius: 1.0 });
    hidden.layer = PhysicsLayer::new(3).unwrap();
    sim.spawn(Vec3::new(1.0, 1.0, 0.0), RigidBody::fixed(), hidden);
    sim.step(10);
    let (lo, hi) = (Vec3::new(-2.0, -0.5, -2.0), Vec3::new(2.0, 3.0, 2.0));
    let mask = LayerMask::ALL.without(PhysicsLayer::new(3).unwrap());
    let near = sim.physics.bodies_in_box(lo, hi, mask).unwrap();
    let entities: Vec<_> = near.iter().map(|b| b.entity).collect();
    let mut want = vec![ground, ball];
    want.sort();
    assert_eq!(entities, want, "{near:?}");
    let found = near.iter().find(|b| b.entity == ball).unwrap();
    assert_eq!(found.collider.shape, ColliderShape::Sphere { radius: 0.5 });
    assert!(found.position.abs_diff_eq(sim.pos(ball), 1e-6), "{found:?}");
    assert!(
        found.position.y < 2.0,
        "the pose is the current one: {found:?}"
    );
    assert!(
        sim.physics.bodies_in_box(hi, lo, mask).is_err(),
        "min above max"
    );
    let nan = Vec3::splat(f32::NAN);
    assert!(
        sim.physics.bodies_in_box(nan, hi, mask).is_err(),
        "not finite"
    );
}
