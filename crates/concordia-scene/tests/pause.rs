//! Pause modes through the hierarchy (M21 21.27): the nearest `PauseMode` decides, as Godot's
//! inherited `process_mode`; `scene.activity` derives the tags and the default schedule's
//! velocity integration honours them.

use std::num::NonZeroUsize;

use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::jobs::JobSystem;
use concordia_core::math::Vec3;
use concordia_core::time::TickRate;
use concordia_reflect::TypeRegistry;
use concordia_scene::builtin::{
    self, Parent, PauseMode, PauseTick, Transform, Velocity, asleep, derive_pause,
};
use concordia_terra::{
    GamePause, SimLoop, TicksNever, TicksOnlyWhenPaused, TicksWhenPaused, World,
    component_from_json,
};
use serde_json::json;

fn jobs() -> JobSystem {
    JobSystem::new(NonZeroUsize::new(2).unwrap()).unwrap()
}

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

/// menu → button → label, plus a separate player root.
fn scene(world: &mut World) -> [EntityId; 4] {
    let mut ids = DeterministicIdGen::new(3);
    let menu = mover(world, &mut ids, None);
    let button = mover(world, &mut ids, Some(menu));
    let label = mover(world, &mut ids, Some(button));
    let player = mover(world, &mut ids, None);
    [menu, button, label, player]
}

fn mode(world: &mut World, id: EntityId, mode: PauseTick) {
    world.insert(id, PauseMode { mode }).unwrap();
}

fn always(world: &World, id: EntityId) -> bool {
    world.get::<TicksWhenPaused>(id).is_some()
}

fn only(world: &World, id: EntityId) -> bool {
    world.get::<TicksOnlyWhenPaused>(id).is_some()
}

fn x(world: &World, id: EntityId) -> f32 {
    world.get::<Transform>(id).unwrap().translation.x
}

#[test]
fn the_nearest_pause_mode_is_inherited_by_the_subtree() {
    let mut world = World::new();
    let [menu, button, label, player] = scene(&mut world);
    mode(&mut world, menu, PauseTick::Always);
    derive_pause(&mut world);
    assert!(always(&world, menu) && always(&world, button) && always(&world, label));
    assert!(!always(&world, player) && !only(&world, player));
    mode(&mut world, button, PauseTick::Pausable);
    derive_pause(&mut world);
    assert!(always(&world, menu));
    assert!(
        !always(&world, button) && !always(&world, label),
        "overridden below"
    );
    mode(&mut world, label, PauseTick::WhenPaused);
    derive_pause(&mut world);
    assert!(only(&world, label) && !always(&world, label));
    world.remove::<PauseMode>(menu).unwrap();
    world.remove::<PauseMode>(button).unwrap();
    world.remove::<PauseMode>(label).unwrap();
    derive_pause(&mut world);
    assert!(
        [menu, button, label]
            .iter()
            .all(|&e| !always(&world, e) && !only(&world, e))
    );
}

#[test]
fn a_paused_world_moves_only_what_ticks_while_paused() {
    let mut world = World::new();
    let [menu, button, label, player] = scene(&mut world);
    mode(&mut world, menu, PauseTick::Always);
    mode(&mut world, label, PauseTick::WhenPaused);
    let mut sim = SimLoop::new(TickRate::HZ_60, builtin::headless_schedule(), &mut world).unwrap();
    sim.step(&mut world, &jobs(), 2);
    assert!((x(&world, player) - 2.0).abs() < 1e-4);
    assert!((x(&world, menu) - 2.0).abs() < 1e-4);
    assert_eq!(x(&world, label), 0.0, "only while paused");
    world.insert_resource(GamePause { paused: true });
    assert_eq!(asleep(&world), {
        let mut v = vec![player];
        v.sort();
        v
    });
    sim.step(&mut world, &jobs(), 3);
    assert!((x(&world, player) - 2.0).abs() < 1e-4, "the player holds");
    assert!((x(&world, menu) - 5.0).abs() < 1e-4, "the menu runs");
    assert!((x(&world, button) - 5.0).abs() < 1e-4, "inherited");
    assert!((x(&world, label) - 3.0).abs() < 1e-4, "runs while paused");
    world.insert_resource(GamePause { paused: false });
    sim.step(&mut world, &jobs(), 1);
    assert!((x(&world, player) - 3.0).abs() < 1e-4, "resumes");
    assert!((x(&world, label) - 3.0).abs() < 1e-4, "stops again");
}

#[test]
fn pausing_replays_to_the_same_hash() {
    let run = || {
        let mut world = World::new();
        let [menu, ..] = scene(&mut world);
        mode(&mut world, menu, PauseTick::Always);
        let mut sim =
            SimLoop::new(TickRate::HZ_60, builtin::headless_schedule(), &mut world).unwrap();
        for tick in 0..9 {
            world.insert_resource(GamePause {
                paused: tick % 3 == 1,
            });
            sim.step(&mut world, &jobs(), 1);
        }
        world.state_hash().unwrap()
    };
    assert_eq!(run(), run());
}

#[test]
fn pause_mode_and_its_tags_are_registered() {
    let mut reg = TypeRegistry::new();
    builtin::register(&mut reg).unwrap();
    for (name, value) in [
        ("PauseMode", json!({ "mode": "Always" })),
        ("PauseMode", json!({ "mode": "WhenPaused" })),
        ("PauseMode", json!({})),
        ("TicksWhenPaused", json!({})),
        ("TicksOnlyWhenPaused", json!({})),
        ("PauseMode", json!({ "mode": "Disabled" })),
        ("TicksNever", json!({})),
    ] {
        assert!(
            component_from_json(&reg, name, value.clone()).is_ok(),
            "{name} {value}"
        );
    }
    assert!(component_from_json(&reg, "PauseMode", json!({ "mode": "Sometimes" })).is_err());
}

/// M21 21.48 (Unreal's `SetActorTickEnabled(false)`, Godot's `PROCESS_MODE_DISABLED`):
/// `PauseTick::Disabled` stops the subtree's ticks, paused or not, until a descendant sets its
/// own mode, without hiding or deactivating anything; removing it resumes them.
#[test]
fn a_disabled_subtree_stops_ticking_and_stays_visible() {
    let mut world = World::new();
    let [menu, button, label, player] = scene(&mut world);
    mode(&mut world, menu, PauseTick::Disabled);
    mode(&mut world, label, PauseTick::Pausable);
    let mut sim = SimLoop::new(TickRate::HZ_60, builtin::headless_schedule(), &mut world).unwrap();
    sim.step(&mut world, &jobs(), 2);
    let never = |w: &World, id| w.get::<TicksNever>(id).is_some();
    assert!(never(&world, menu) && never(&world, button));
    assert!(!never(&world, label) && !never(&world, player));
    assert_eq!(x(&world, menu), 0.0, "disabled");
    assert_eq!(x(&world, button), 0.0, "inherited");
    assert!((x(&world, label) - 2.0).abs() < 1e-4, "its own mode ticks");
    assert!((x(&world, player) - 2.0).abs() < 1e-4);
    let mut expected = vec![menu, button];
    expected.sort();
    assert_eq!(asleep(&world), expected);
    for id in [menu, button] {
        assert!(world.get::<builtin::Hidden>(id).is_none());
        assert!(world.get::<builtin::Inactive>(id).is_none());
        assert!(
            world
                .get::<concordia_terra::InactiveInHierarchy>(id)
                .is_none()
        );
    }
    world.insert_resource(GamePause { paused: true });
    mode(&mut world, player, PauseTick::Always);
    sim.step(&mut world, &jobs(), 1);
    assert_eq!(x(&world, menu), 0.0, "still disabled while paused");
    assert!((x(&world, player) - 3.0).abs() < 1e-4);
    world.insert_resource(GamePause { paused: false });
    world.remove::<PauseMode>(menu).unwrap();
    sim.step(&mut world, &jobs(), 1);
    assert!(!never(&world, menu), "re-enabled");
    assert!((x(&world, menu) - 1.0).abs() < 1e-4, "resumes");
    assert!((x(&world, button) - 1.0).abs() < 1e-4);
}
