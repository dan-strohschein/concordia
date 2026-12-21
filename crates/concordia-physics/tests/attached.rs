//! Bodies under a parent (M21 21.95, ADR-0528): a static or kinematic body that is a child follows
//! its parent's world transform, as Unreal's attached components and Godot's bodies under a
//! moving `Node3D` do; a dynamic body simulates in world space from its own `Transform`.

mod common;

use common::{Sim, body};
use concordia_core::id::EntityId;
use concordia_core::math::{Ray, Vec3};
use concordia_physics::{BodyKind, Collider, ColliderShape, ContactBegan, LayerMask, RigidBody};
use concordia_scene::builtin::{Parent, Transform};

/// Whether a ray straight down at `x` hits `id`.
fn hit_at(sim: &Sim, x: f32, id: EntityId) -> bool {
    let ray = Ray::new(Vec3::new(x, 10.0, 0.0), Vec3::NEG_Y).unwrap();
    sim.physics
        .raycast(&ray, 20.0, LayerMask::ALL)
        .is_some_and(|h| h.entity == id)
}

/// A root at x = 5 with a child box `kind` 1 m further along x.
fn attached(kind: BodyKind, sensor: bool) -> (Sim, EntityId, EntityId) {
    let mut sim = Sim::new();
    let parent = sim.cube(Vec3::new(5.0, 0.0, 0.0));
    sim.world.remove::<RigidBody>(parent).unwrap();
    sim.world.remove::<Collider>(parent).unwrap();
    let child = sim.spawn(
        Vec3::new(1.0, 0.0, 0.0),
        body(kind),
        Collider {
            is_sensor: sensor,
            ..Collider::new(ColliderShape::Box {
                half_extents: Vec3::splat(0.25),
            })
        },
    );
    sim.world.insert(child, Parent(parent)).unwrap();
    (sim, parent, child)
}

#[test]
fn kinematic_and_static_children_follow_their_parent() {
    for kind in [BodyKind::Kinematic, BodyKind::Static] {
        let (mut sim, parent, child) = attached(kind, false);
        sim.step(1);
        assert!(hit_at(&sim, 6.0, child), "{kind:?} at its world place");
        assert!(!hit_at(&sim, 1.0, child), "{kind:?} not at its local place");
        sim.world
            .get_mut::<Transform>(parent)
            .unwrap()
            .translation
            .x = -5.0;
        sim.step(2);
        assert!(hit_at(&sim, -4.0, child), "{kind:?} followed its parent");
        assert!(!hit_at(&sim, 6.0, child), "{kind:?} left its old place");
    }
}

#[test]
fn an_attached_area_reports_what_its_parent_carries_it_to() {
    let (mut sim, parent, area) = attached(BodyKind::Kinematic, true);
    let target = sim.spawn(
        Vec3::new(-4.0, 0.0, 0.0),
        RigidBody::fixed(),
        Collider::new(ColliderShape::Box {
            half_extents: Vec3::splat(0.25),
        }),
    );
    sim.step(2);
    let began = |sim: &Sim| {
        sim.world
            .pending_signals::<ContactBegan>()
            .iter()
            .any(|(id, c)| *id == area && c.other == target)
    };
    assert!(!began(&sim));
    sim.world
        .get_mut::<Transform>(parent)
        .unwrap()
        .translation
        .x = -5.0;
    sim.step(3);
    assert!(
        began(&sim),
        "the area moved onto the target with its parent"
    );
}

#[test]
fn a_dynamic_child_simulates_from_its_own_transform() {
    let (mut sim, _, child) = attached(BodyKind::Dynamic, false);
    sim.step(1);
    assert!(hit_at(&sim, 1.0, child));
}
