//! The inactive state (M21 21.6, ADR-0442): `Hidden` and `Inactive` through the hierarchy,
//! `scene.activity` and the default schedule.

use std::num::NonZeroUsize;
use std::time::Instant;

use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::jobs::JobSystem;
use concordia_core::math::Vec3;
use concordia_core::time::TickRate;
use concordia_reflect::TypeRegistry;
use concordia_scene::builtin::{
    self, Activity, Hidden, Inactive, Parent, Transform, Velocity, is_drawn, is_simulated,
    propagate_activity,
};
use concordia_terra::{
    InactiveInHierarchy, Phase, Schedule, SimLoop, World, component_from_json, system,
};
use serde_json::json;

fn jobs() -> JobSystem {
    JobSystem::new(NonZeroUsize::new(2).unwrap()).unwrap()
}

/// A moving entity under `parent`.
fn mover(world: &mut World, ids: &mut DeterministicIdGen, parent: Option<EntityId>) -> EntityId {
    let id = world.spawn(ids).unwrap();
    world.insert(id, Transform::default()).unwrap();
    let speed = Velocity {
        linear: Vec3::new(60.0, 0.0, 0.0),
        angular: Vec3::ZERO,
    };
    world.insert(id, speed).unwrap();
    if let Some(p) = parent {
        world.insert(id, Parent(p)).unwrap();
    }
    id
}

/// root → child → grandchild, plus an unrelated sibling root.
fn family(world: &mut World) -> [EntityId; 4] {
    let mut ids = DeterministicIdGen::new(1);
    let root = mover(world, &mut ids, None);
    let child = mover(world, &mut ids, Some(root));
    let grandchild = mover(world, &mut ids, Some(child));
    let other = mover(world, &mut ids, None);
    [root, child, grandchild, other]
}

fn x(world: &World, id: EntityId) -> f32 {
    world.get::<Transform>(id).unwrap().translation.x
}

#[test]
fn hidden_and_inactive_are_inherited_by_the_whole_subtree() {
    let mut world = World::new();
    let [root, child, grandchild, other] = family(&mut world);
    world.insert(child, Hidden {}).unwrap();
    let a = Activity::of(&world);
    assert!(a.is_drawn(root) && a.is_drawn(other));
    assert!(!a.is_drawn(child) && !a.is_drawn(grandchild));
    assert!(
        [root, child, grandchild, other]
            .iter()
            .all(|&e| a.is_simulated(e))
    );
    world.insert(root, Inactive {}).unwrap();
    let a = Activity::of(&world);
    let mut want = vec![root, child, grandchild];
    want.sort();
    assert_eq!(a.inactive(), want);
    assert!(!a.is_drawn(root), "inactive implies hidden");
    assert!(a.is_drawn(other) && a.is_simulated(other));
    for e in [root, child, grandchild, other] {
        assert_eq!(
            is_drawn(&world, e),
            a.is_drawn(e),
            "{e}: one rule, two walks"
        );
        assert_eq!(is_simulated(&world, e), a.is_simulated(e), "{e}");
    }
}

#[test]
fn an_unmarked_world_has_an_empty_activity() {
    let mut world = World::new();
    family(&mut world);
    assert!(Activity::of(&world).is_empty());
}

#[test]
fn a_parent_cycle_ends_the_walk() {
    let mut world = World::new();
    let [root, child, ..] = family(&mut world);
    world.insert(root, Parent(child)).unwrap();
    world.insert(child, Inactive {}).unwrap();
    assert!(!is_simulated(&world, root));
    let a = Activity::of(&world);
    assert!(!a.is_simulated(root) && !a.is_simulated(child));
}

#[test]
fn an_inactive_subtree_stops_moving_and_resumes_exactly() {
    let mut world = World::new();
    let [root, child, grandchild, other] = family(&mut world);
    let mut sim = SimLoop::new(TickRate::HZ_60, builtin::headless_schedule(), &mut world).unwrap();
    world.insert(child, Inactive {}).unwrap();
    sim.step(&mut world, &jobs(), 3);
    assert!((x(&world, root) - 3.0).abs() < 1e-4 && (x(&world, other) - 3.0).abs() < 1e-4);
    assert_eq!((x(&world, child), x(&world, grandchild)), (0.0, 0.0));
    assert!(world.get::<InactiveInHierarchy>(grandchild).is_some());
    world.remove::<Inactive>(child).unwrap();
    sim.step(&mut world, &jobs(), 2);
    assert!(world.get::<InactiveInHierarchy>(grandchild).is_none());
    assert!(
        (x(&world, child) - 2.0).abs() < 1e-4,
        "resumes where it stopped"
    );
    assert!((x(&world, grandchild) - 2.0).abs() < 1e-4);
}

#[test]
fn hidden_entities_keep_moving() {
    let mut world = World::new();
    let [root, child, ..] = family(&mut world);
    world.insert(root, Hidden {}).unwrap();
    let mut sim = SimLoop::new(TickRate::HZ_60, builtin::headless_schedule(), &mut world).unwrap();
    sim.step(&mut world, &jobs(), 1);
    assert!((x(&world, child) - 1.0).abs() < 1e-4);
    assert!(world.get::<InactiveInHierarchy>(child).is_none());
}

#[test]
fn toggling_inactive_replays_to_the_same_hash() {
    let run = || {
        let mut world = World::new();
        let [root, child, ..] = family(&mut world);
        let mut sim =
            SimLoop::new(TickRate::HZ_60, builtin::headless_schedule(), &mut world).unwrap();
        for tick in 0..8 {
            match tick % 3 {
                0 => assert!(world.insert(root, Inactive {}).is_ok()),
                1 => assert!(world.remove::<Inactive>(root).is_ok()),
                _ => assert!(world.insert(child, Hidden {}).is_ok()),
            }
            sim.step(&mut world, &jobs(), 1);
        }
        world.state_hash().unwrap()
    };
    assert_eq!(run(), run());
}

#[test]
fn the_markers_are_registered_and_refuse_bad_values() {
    let mut reg = TypeRegistry::new();
    builtin::register(&mut reg).unwrap();
    for name in ["Hidden", "Inactive", "InactiveInHierarchy"] {
        assert!(
            !reg.schema_for(name).unwrap()["description"]
                .as_str()
                .unwrap_or("")
                .is_empty()
        );
        assert!(component_from_json(&reg, name, json!({})).is_ok(), "{name}");
        assert!(
            component_from_json(&reg, name, json!({ "on": true })).is_err(),
            "{name} has no fields"
        );
        assert!(component_from_json(&reg, name, json!(3)).is_err(), "{name}");
    }
}

/// 100k entities in 1,000 parented chains: no marker costs nothing; a marked root costs one pass.
#[test]
fn activity_over_100k_entities_is_cheap() {
    let mut world = World::new();
    let mut ids = DeterministicIdGen::new(7);
    let mut roots = Vec::new();
    for _ in 0..1_000 {
        let mut parent = None;
        for _ in 0..100 {
            let id = world.spawn(&mut ids).unwrap();
            world.insert(id, Transform::default()).unwrap();
            if let Some(p) = parent {
                world.insert(id, Parent(p)).unwrap();
            } else {
                roots.push(id);
            }
            parent = Some(id);
        }
    }
    let start = Instant::now();
    assert!(Activity::of(&world).is_empty());
    let unmarked = start.elapsed();
    for root in roots.iter().step_by(2) {
        world.insert(*root, Inactive {}).unwrap();
    }
    let start = Instant::now();
    let a = Activity::of(&world);
    let marked = start.elapsed();
    assert_eq!(a.inactive().len(), 50_000);
    eprintln!("Activity::of over 100k: {unmarked:?} unmarked, {marked:?} with 500 inactive roots");
    assert!(unmarked.as_millis() < 5, "{unmarked:?}");
    assert!(marked.as_millis() < 1_000, "{marked:?}");

    let mut empty = SimLoop::new(TickRate::HZ_60, Schedule::new(), &mut world).unwrap();
    let start = Instant::now();
    empty.step(&mut world, &jobs(), 10);
    eprintln!("an empty tick over 100k: {:?}", start.elapsed() / 10);
    let mut schedule = Schedule::new();
    schedule.add_in(
        Phase::PrePhysics,
        system(builtin::ACTIVITY, propagate_activity),
    );
    let mut sim = SimLoop::new(TickRate::HZ_60, schedule, &mut world).unwrap();
    let start = Instant::now();
    sim.step(&mut world, &jobs(), 1);
    let first = start.elapsed();
    assert_eq!(world.entities_with::<InactiveInHierarchy>().count(), 50_000);
    let start = Instant::now();
    sim.step(&mut world, &jobs(), 10);
    let steady = start.elapsed() / 10;
    eprintln!("scene.activity over 100k: {first:?} the first tick, {steady:?} a tick after");
    assert!(steady < first, "an unchanged hierarchy isn't walked again");
    assert!(steady.as_millis() < 250, "{steady:?}");
}

#[test]
fn hidden_and_inactive_round_trip_through_scene_text() {
    use concordia_core::id::IdSource;
    let mut reg = TypeRegistry::new();
    builtin::register(&mut reg).unwrap();
    let mut world = World::new();
    let [root, child, ..] = family(&mut world);
    world.insert(root, Inactive {}).unwrap();
    world.insert(child, Hidden {}).unwrap();
    let meta = concordia_scene::SceneMeta {
        id: DeterministicIdGen::new(5).next_id().unwrap(),
        name: "S".into(),
    };
    let doc = concordia_scene::snapshot_world(&meta, &world).unwrap();
    let text = concordia_scene::write_scene(&doc).unwrap();
    assert!(
        text.contains("\"Hidden\": ()") && text.contains("\"Inactive\": ()"),
        "{text}"
    );
    let doc = concordia_scene::read_scene(&text, &reg).unwrap();
    let mut back = World::new();
    concordia_scene::load_into_world(&doc, &mut back, &reg).unwrap();
    assert!(back.get::<Inactive>(root).is_some() && back.get::<Hidden>(child).is_some());
    assert_eq!(
        concordia_scene::write_scene(&doc).unwrap(),
        text,
        "canonical"
    );
}
