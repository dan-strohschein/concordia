//! Per-object collision groups (M21 21.95, ADR-0528): Godot's `collision_layer` and
//! `collision_mask` per object. Godot's class reference (`CollisionObject3D.collision_mask`): a
//! contact is detected if A is in any layer B scans, or B in any layer A scans.
//!
//! The reference port's five physics objects, by (layer, mask): a chest (0b101, 0), the player
//! (0b11, 0b1), an enemy (0b1, 0b1), a pickup (0, 0b1) and the pickup's area (0, 0b10). By the rule
//! the chest and the enemy never touch the area, nor does the pickup; every other pair does. Before
//! 21.95 every object took its lowest layer (all engine layer 0) and the masks merged into the
//! layer pairs, so all ten pairs collided: three were wrong.

mod common;

use common::{Sim, body};
use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_physics::{
    BodyKind, CharacterController, Collider, ColliderShape, CollisionGroups, ContactBegan,
    PhysicsLayer, PhysicsSettings, RigidBody,
};
use concordia_scene::builtin::Transform;

/// The port's objects: name, groups, and whether it is an area (a sensor).
const OBJECTS: [(&str, u32, u32, bool); 5] = [
    ("chest", 0b101, 0, false),
    ("player", 0b11, 0b1, false),
    ("enemy", 0b1, 0b1, false),
    ("pickup", 0, 0b1, false),
    ("area", 0, 0b10, true),
];

fn no_gravity() -> PhysicsSettings {
    let mut settings = PhysicsSettings::default();
    settings.gravity = Vec3::ZERO;
    settings
}

fn groups(member: u32, mask: u32) -> Option<CollisionGroups> {
    Some(CollisionGroups { member, mask })
}

/// Whether two overlapping bodies with these groups report a contact: `a` a solid static box,
/// `b` a dynamic sphere (or, when `b_area`, a kinematic sensor) at the same place.
fn contact(a: Option<CollisionGroups>, b: Option<CollisionGroups>, b_area: bool) -> bool {
    let mut sim = Sim::with(no_gravity(), 1);
    let (a_kind, b_kind) = match b_area {
        true => (BodyKind::Dynamic, BodyKind::Kinematic),
        false => (BodyKind::Static, BodyKind::Dynamic),
    };
    let solid = Collider {
        groups: a,
        ..Collider::new(ColliderShape::Box {
            half_extents: Vec3::splat(0.5),
        })
    };
    let other = Collider {
        groups: b,
        is_sensor: b_area,
        ..Collider::new(ColliderShape::Sphere { radius: 0.4 })
    };
    sim.spawn(Vec3::ZERO, body(a_kind), solid);
    sim.spawn(Vec3::new(0.3, 0.0, 0.0), body(b_kind), other);
    sim.step(3);
    !sim.world.pending_signals::<ContactBegan>().is_empty()
}

#[test]
fn the_reference_ports_pairs_follow_godots_mask_rule() {
    let mut got = Vec::new();
    for (i, &(a, am, ak, a_area)) in OBJECTS.iter().enumerate() {
        for &(b, bm, bk, b_area) in &OBJECTS[i + 1..] {
            // The area is always `b` (it comes last), so `a` is never one.
            assert!(!a_area);
            let expected = am & bk != 0 || bm & ak != 0;
            let measured = contact(groups(am, ak), groups(bm, bk), b_area);
            assert_eq!(
                CollisionGroups::interact(groups(am, ak), groups(bm, bk)),
                expected
            );
            got.push((a, b, measured, expected));
        }
    }
    let wrong: Vec<_> = got.iter().filter(|(_, _, m, e)| m != e).collect();
    assert!(wrong.is_empty(), "pairs differing from Godot: {wrong:?}");
    let apart: Vec<_> = got
        .iter()
        .filter(|(_, _, m, _)| !m)
        .map(|(a, b, ..)| (*a, *b))
        .collect();
    assert_eq!(
        apart,
        [("chest", "area"), ("enemy", "area"), ("pickup", "area")]
    );
}

#[test]
fn bodies_without_groups_still_follow_the_layer_pairs() {
    assert!(contact(None, None, false));
    assert!(contact(groups(0b1, 0), None, false));
    // An object without groups is in every group and scans every group: it meets anything that
    // is in a group or scans one, never an object with neither.
    assert!(contact(None, groups(0, 0b1), true));
    assert!(!contact(None, groups(0, 0), true));
    assert!(!contact(groups(0b1, 0), groups(0b10, 0), false));
    // Layer pairs still apply under groups.
    let mut settings = no_gravity();
    settings.set_collides(PhysicsLayer(0), PhysicsLayer(1), false);
    let mut sim = Sim::with(settings, 1);
    let both = groups(u32::MAX, u32::MAX);
    sim.spawn(
        Vec3::ZERO,
        RigidBody::fixed(),
        Collider {
            groups: both,
            ..Collider::new(ColliderShape::Box {
                half_extents: Vec3::splat(0.5),
            })
        },
    );
    sim.spawn(
        Vec3::new(0.3, 0.0, 0.0),
        RigidBody::dynamic(),
        Collider {
            groups: both,
            layer: PhysicsLayer(1),
            ..Collider::new(ColliderShape::Sphere { radius: 0.4 })
        },
    );
    sim.step(3);
    assert!(sim.world.pending_signals::<ContactBegan>().is_empty());
}

/// A character walks into a wall only when their groups interact.
fn walks_through(wall: Option<CollisionGroups>, walker: Option<CollisionGroups>) -> bool {
    let mut sim = Sim::new();
    sim.ground();
    sim.spawn(
        Vec3::new(2.0, 1.0, 0.0),
        RigidBody::fixed(),
        Collider {
            groups: wall,
            ..Collider::new(ColliderShape::Box {
                half_extents: Vec3::new(0.2, 1.0, 3.0),
            })
        },
    );
    let id: EntityId = character(&mut sim, walker);
    for _ in 0..90 {
        sim.world
            .insert(
                id,
                concordia_physics::CharacterMotion {
                    velocity: Vec3::new(3.0, 0.0, 0.0),
                },
            )
            .unwrap();
        sim.step(1);
    }
    sim.pos(id).x > 2.5
}

fn character(sim: &mut Sim, groups: Option<CollisionGroups>) -> EntityId {
    let id = sim.cube(Vec3::ZERO);
    sim.world.remove::<RigidBody>(id).unwrap();
    sim.world.remove::<Collider>(id).unwrap();
    sim.world
        .insert(
            id,
            CharacterController {
                groups,
                ..CharacterController::default()
            },
        )
        .unwrap();
    sim.world
        .insert(
            id,
            Transform {
                translation: Vec3::new(0.0, 0.05, 0.0),
                ..Transform::default()
            },
        )
        .unwrap();
    id
}

#[test]
fn a_characters_moves_honour_groups() {
    // The player (0b11, 0b1) stops at the chest (0b101, 0); an object only scanning layer 2 and
    // on none lets it pass, as does one the player neither is in nor scans.
    assert!(!walks_through(groups(0b101, 0), groups(0b11, 0b1)));
    assert!(walks_through(groups(0b100, 0), groups(0b11, 0b1)));
    assert!(!walks_through(None, groups(0b11, 0b1)));
    assert!(!walks_through(groups(0b100, 0), None));
}
