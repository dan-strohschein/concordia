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

/// A unit box at `x` on engine layer 0 with these groups (none: ungrouped).
fn post(sim: &mut Sim, x: f32, groups: Option<CollisionGroups>) -> EntityId {
    sim.spawn(
        Vec3::new(x, 0.0, 0.0),
        RigidBody::fixed(),
        Collider {
            groups,
            ..Collider::new(ColliderShape::Box {
                half_extents: Vec3::splat(0.5),
            })
        },
    )
}

/// M21 21.97: Godot's query `collision_mask` is a 32-bit set, and a ray, shape cast or overlap
/// hits any object whose `collision_layer` has one of its bits. The reference port's chest (layer
/// 0b101), enemy (0b1) and pickup (0) as boxes at x = 0, 3, 6, and an object without groups at 9.
/// Godot: mask 0b100 (layer 3) hits the chest only; mask 0b1 hits the chest and the enemy; no mask
/// hits the pickup. Before 21.97 the mask was the query's engine `layers` (the translation map),
/// checked against each object's one engine layer (its lowest bit, 0 for all here): mask 0b100
/// hit nothing, and every default query hit the pickup.
#[test]
fn queries_see_every_layer_an_object_is_in() {
    use concordia_physics::{LayerMask, QueryFilter, QueryShape, Trace};
    let mut sim = Sim::with(no_gravity(), 1);
    let chest = post(&mut sim, 0.0, groups(0b101, 0));
    let enemy = post(&mut sim, 3.0, groups(0b1, 0b1));
    let pickup = post(&mut sim, 6.0, groups(0, 0b1));
    let plain = post(&mut sim, 9.0, None);
    sim.step(1);
    let down = |x: f32, filter: QueryFilter| -> Option<EntityId> {
        let trace = Trace {
            filter,
            ..Trace::line(Vec3::new(x, 10.0, 0.0), Vec3::new(x, -10.0, 0.0))
        };
        sim.physics.trace(&trace).unwrap().first().map(|h| h.entity)
    };
    let mask = |groups: u32| QueryFilter {
        groups,
        ..QueryFilter::default()
    };
    let seen = |filter: QueryFilter| -> Vec<EntityId> {
        [(0.0, chest), (3.0, enemy), (6.0, pickup), (9.0, plain)]
            .into_iter()
            .filter(|(x, id)| down(*x, filter.clone()) == Some(*id))
            .map(|(_, id)| id)
            .collect()
    };
    assert_eq!(seen(mask(0b100)), [chest, plain]);
    assert_eq!(seen(mask(0b1)), [chest, enemy, plain]);
    assert_eq!(seen(mask(0b10)), [plain]);
    assert_eq!(seen(QueryFilter::default()), [chest, enemy, plain]);
    assert_eq!(seen(mask(0)), Vec::<EntityId>::new());
    // The old route: a Godot mask given as engine layers sees only each object's lowest layer.
    let as_layers = QueryFilter {
        layers: LayerMask(0b100),
        ..QueryFilter::default()
    };
    assert_eq!(seen(as_layers), Vec::<EntityId>::new());
    // Shape casts and overlaps filter the same way.
    let ball = QueryShape::Sphere { radius: 0.25 };
    let swept = Trace {
        shape: ball,
        filter: mask(0b100),
        multi: true,
        ..Trace::line(Vec3::new(-2.0, 0.0, 0.0), Vec3::new(12.0, 0.0, 0.0))
    };
    let hits: Vec<EntityId> = sim
        .physics
        .trace(&swept)
        .unwrap()
        .iter()
        .map(|h| h.entity)
        .collect();
    assert_eq!(hits, [chest, plain]);
    let over = |x: f32, groups: u32| {
        sim.physics
            .overlap(
                QueryShape::Box {
                    half_extents: Vec3::splat(0.6),
                },
                Vec3::new(x, 0.0, 0.0),
                concordia_core::math::Quat::IDENTITY,
                &mask(groups),
            )
            .unwrap()
    };
    assert_eq!(over(0.0, 0b100), [chest]);
    assert_eq!(over(3.0, 0b100), Vec::<EntityId>::new());
    assert_eq!(over(6.0, u32::MAX), Vec::<EntityId>::new());
}
