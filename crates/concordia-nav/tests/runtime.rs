//! Runtime navmesh generation (M21 21.46, ADR-0481): ground raised, removed or moved in play and
//! volumes added in play rebuild the affected tiles within the per-tick budget; queries keep
//! the last navmesh until a volume's rebuild is complete; `RebuildNavigation` and `nav.rebuild`
//! rebuild every tile.
//!
//! Fixture: floor A spans x ∈ [−9.95, −0.05] (top y = 0) in the default 24 m volume (0.25 m
//! cells, 16 m tiles, 2 × 2 tiles with seams at x = 4 and z = 4). Slab B, raised in play, spans
//! x ∈ [−1, 9] at the same height, so it overlaps A and touches all four tiles (its z extent is
//! the floor's ±10.1). Nothing is walkable near x = 6 until B exists: the navmesh's search box
//! is 2 m sideways, and A's walkable edge is at about x = −0.35.

mod common;

use std::num::{NonZeroU32, NonZeroUsize};
use std::sync::Arc;

use common::engine::Rig;
use concordia_api::{ApiErrorKind, WorldSel};
use concordia_core::id::{DeterministicIdGen, EntityId};
use concordia_core::math::{Quat, Vec3};
use concordia_nav::{NavInput, NavMesh, NavMeshes, NavModule, NavRuntime, build_tiles};
use concordia_physics::{BodyKind, Collider, ColliderShape, RigidBody};
use concordia_scene::builtin::Transform;
use concordia_script_protocol::nav::RebuildNavigation;
use serde_json::json;

const EAST: Vec3 = Vec3::new(6.0, 0.2, 1.0);

fn rig(tiles_per_tick: u32) -> (Rig, EntityId) {
    let nav =
        NavModule::new().with_rebuild_tiles_per_tick(NonZeroU32::new(tiles_per_tick).unwrap());
    let mut rig = Rig::with_nav(1, None, Vec::new(), nav);
    rig.spawn(json!({
        "Transform": Rig::at(-5.0, -0.5, 0.0),
        "RigidBody": {"kind": "Static"},
        "Collider": {"shape": {"Box": {"half_extents": [4.95, 0.5, 10.1]}}},
    }));
    let volume = rig.spawn(json!({
        "Transform": Rig::at(0.0, 0.0, 0.0),
        "NavMeshVolume": {"half_extents": [12.0, 3.0, 12.0]},
    }));
    rig.step(1);
    (rig, volume.parse().unwrap())
}

fn mesh(rig: &Rig, volume: EntityId) -> Arc<NavMesh> {
    let world = rig.engine.world(WorldSel::play).unwrap();
    world
        .resource::<NavMeshes>()
        .and_then(|m| m.get(volume).cloned())
        .expect("the volume has a navmesh")
}

fn dirty(rig: &Rig) -> usize {
    let world = rig.engine.world(WorldSel::play).unwrap();
    world.resource::<NavRuntime>().unwrap().dirty_tiles()
}

/// Raises slab B in the play world, as a script's spawn would; returns it.
fn raise_slab(rig: &mut Rig) -> EntityId {
    let world = rig.engine.play_world_mut().unwrap();
    let id = world.spawn(&mut DeterministicIdGen::new(99)).unwrap();
    let t = Transform {
        translation: Vec3::new(4.0, -0.5, 0.0),
        rotation: Quat::IDENTITY,
        ..Transform::default()
    };
    world.insert(id, t).unwrap();
    let body = RigidBody {
        kind: BodyKind::Static,
        ..RigidBody::default()
    };
    world.insert(id, body).unwrap();
    let shape = ColliderShape::Box {
        half_extents: Vec3::new(5.0, 0.5, 10.1),
    };
    world.insert(id, Collider::new(shape)).unwrap();
    id
}

/// The play navmesh equals a fresh build of the play world's current input.
fn matches_a_fresh_build(rig: &Rig, volume: EntityId) {
    let world = rig.engine.world(WorldSel::play).unwrap();
    let input = NavInput::gather(world, volume).unwrap();
    let fresh = build_tiles(&input, NonZeroUsize::new(3).unwrap()).unwrap();
    assert_eq!(
        *mesh(rig, volume).data(),
        fresh,
        "byte-identical to a full build"
    );
}

#[test]
fn ground_raised_in_play_rebuilds_its_tiles_within_the_budget() {
    let (mut rig, volume) = rig(1);
    let before = mesh(&rig, volume);
    assert!(before.nearest_point(EAST).is_none(), "nothing east yet");
    assert_eq!(dirty(&rig), 0);
    raise_slab(&mut rig);
    // Four dirty tiles at one a tick: queries keep the last navmesh for three ticks.
    for left in [3, 2, 1] {
        rig.step(1);
        assert_eq!(dirty(&rig), left);
        assert!(
            Arc::ptr_eq(&mesh(&rig, volume), &before),
            "{left} left: the old navmesh"
        );
    }
    rig.step(1);
    assert_eq!(dirty(&rig), 0);
    let after = mesh(&rig, volume);
    assert!(!Arc::ptr_eq(&after, &before));
    let east = after.nearest_point(EAST).expect("the slab is walkable");
    assert!((east.position.y - 0.2).abs() < 0.05, "{east:?}");
    let path = after
        .path(Vec3::new(-6.0, 0.2, 1.0), Vec3::new(6.0, 0.2, 1.0))
        .unwrap();
    assert!(!path.partial, "{path:?}");
    assert!((path.length - 12.0).abs() < 0.1, "{path:?}");
    matches_a_fresh_build(&rig, volume);
    // Scripts query the new navmesh too.
    let served = rig.ok(
        "nav.path",
        json!({"from": [-6.0, 0.0, 1.0], "to": [6.0, 0.0, 1.0], "world": "play"}),
    );
    assert_eq!(served["partial"], false, "{served}");
    // Nothing changed since: nothing rebuilds.
    rig.step(3);
    assert!(Arc::ptr_eq(&mesh(&rig, volume), &after));
}

#[test]
fn ground_removed_or_moved_in_play_rebuilds() {
    let (mut rig, volume) = rig(4);
    let slab = raise_slab(&mut rig);
    rig.step(1);
    assert!(mesh(&rig, volume).nearest_point(EAST).is_some());
    // Moved 30 m away (outside the volume): the east side goes again.
    let world = rig.engine.play_world_mut().unwrap();
    world.get_mut::<Transform>(slab).unwrap().translation.x = 40.0;
    rig.step(1);
    assert!(
        mesh(&rig, volume).nearest_point(EAST).is_none(),
        "moved away"
    );
    matches_a_fresh_build(&rig, volume);
    // Moved back, then despawned.
    let world = rig.engine.play_world_mut().unwrap();
    world.get_mut::<Transform>(slab).unwrap().translation.x = 4.0;
    rig.step(1);
    assert!(mesh(&rig, volume).nearest_point(EAST).is_some(), "back");
    rig.engine.play_world_mut().unwrap().despawn(slab).unwrap();
    rig.step(1);
    assert!(
        mesh(&rig, volume).nearest_point(EAST).is_none(),
        "despawned"
    );
    matches_a_fresh_build(&rig, volume);
}

#[test]
fn ground_that_loses_its_collider_in_play_rebuilds() {
    let (mut rig, volume) = rig(4);
    let slab = raise_slab(&mut rig);
    rig.step(1);
    assert!(mesh(&rig, volume).nearest_point(EAST).is_some());
    let world = rig.engine.play_world_mut().unwrap();
    world.remove::<Collider>(slab).unwrap();
    rig.step(1);
    assert!(mesh(&rig, volume).nearest_point(EAST).is_none());
    matches_a_fresh_build(&rig, volume);
}

#[test]
fn a_volume_added_in_play_gets_a_navmesh() {
    let (mut rig, first) = rig(4);
    let world = rig.engine.play_world_mut().unwrap();
    let id = world.spawn(&mut DeterministicIdGen::new(98)).unwrap();
    world
        .insert(
            id,
            Transform {
                translation: Vec3::new(-5.0, 0.0, 0.0),
                ..Transform::default()
            },
        )
        .unwrap();
    let volume = concordia_nav::NavMeshVolume {
        half_extents: Vec3::new(6.0, 3.0, 6.0),
        ..Default::default()
    };
    world.insert(id, volume).unwrap();
    rig.step(1);
    let added = mesh(&rig, id);
    assert!(added.nearest_point(Vec3::new(-5.0, 0.2, 0.0)).is_some());
    matches_a_fresh_build(&rig, id);
    matches_a_fresh_build(&rig, first);
    // Resized: its tile grid changes and it starts over.
    let world = rig.engine.play_world_mut().unwrap();
    world
        .get_mut::<concordia_nav::NavMeshVolume>(id)
        .unwrap()
        .half_extents = Vec3::new(12.0, 3.0, 12.0);
    rig.step(2);
    matches_a_fresh_build(&rig, id);
    // Removed: its navmesh goes.
    rig.engine.play_world_mut().unwrap().despawn(id).unwrap();
    rig.step(1);
    let world = rig.engine.world(WorldSel::play).unwrap();
    assert!(world.resource::<NavMeshes>().unwrap().get(id).is_none());
}

#[test]
fn rebuild_requests_rebuild_every_tile() {
    let (mut rig, volume) = rig(1);
    let before = mesh(&rig, volume);
    // A script's `ctx.rebuild_navigation(volume)`: the signal arrives next tick.
    rig.engine
        .play_world_mut()
        .unwrap()
        .signal(volume, RebuildNavigation::default());
    rig.step(1);
    assert_eq!(dirty(&rig), 3, "every tile, budgeted");
    assert!(Arc::ptr_eq(&mesh(&rig, volume), &before));
    rig.step(3);
    let rebuilt = mesh(&rig, volume);
    assert!(!Arc::ptr_eq(&rebuilt, &before));
    assert_eq!(rebuilt.data(), before.data(), "same input, same bytes");

    // `nav.rebuild` does it all at once.
    let report = rig.ok("nav.rebuild", json!({"volume": volume}));
    // Floor A lies in the two western tiles; the eastern two build empty.
    assert_eq!(report["navmeshes"][0]["tiles"], 2, "{report}");
    assert_eq!(report["navmeshes"][0]["cached"], false);
    let now = mesh(&rig, volume);
    assert!(!Arc::ptr_eq(&now, &rebuilt));
    assert_eq!(now.data(), before.data());
    let e = rig
        .call("nav.rebuild", json!({"volume": "nope"}))
        .unwrap_err();
    assert!(
        matches!(
            e.kind,
            ApiErrorKind::EntityNotFound | ApiErrorKind::InvalidParams
        ),
        "{e:?}"
    );
    rig.ok("sim.stop", json!({}));
    let e = rig.call("nav.rebuild", json!({})).unwrap_err();
    assert_eq!(e.kind, ApiErrorKind::NotPlaying, "{e:?}");
}

#[test]
fn runtime_rebuilds_are_the_same_on_every_thread_count() {
    let run = |threads: usize| {
        let nav = NavModule::new().with_rebuild_tiles_per_tick(NonZeroU32::new(2).unwrap());
        let mut rig = Rig::with_nav(threads, None, Vec::new(), nav);
        rig.spawn(json!({
            "Transform": Rig::at(-5.0, -0.5, 0.0),
            "RigidBody": {"kind": "Static"},
            "Collider": {"shape": {"Box": {"half_extents": [4.95, 0.5, 10.1]}}},
        }));
        let volume: EntityId = rig
            .spawn(json!({
                "Transform": Rig::at(0.0, 0.0, 0.0),
                "NavMeshVolume": {"half_extents": [12.0, 3.0, 12.0]},
            }))
            .parse()
            .unwrap();
        rig.step(1);
        raise_slab(&mut rig);
        let hashes: Vec<String> = (0..3).map(|_| rig.step(1)).collect();
        (hashes, mesh(&rig, volume).data().to_bytes())
    };
    assert_eq!(run(1), run(4));
}
