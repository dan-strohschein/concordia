//! Destruction caches through the Engine API (M8 8.6, ADR-0181): `destruction.record` keeps a
//! collapse in the DDC and names it in the recipe; `destruction.play` drives the parts from it
//! with no simulation, optionally switching to live simulation at a keyframe.

mod rig;

use std::collections::BTreeMap;

use concordia_api::ApiErrorKind;
use concordia_core::math::{Quat, Vec3};
use concordia_fracture::Breakable;
use rig::{ACTOR, RECIPE, Rig};
use serde_json::{Value, json};

/// A part on one tick: where it is, how it is turned and how fast it moves.
#[derive(Debug, Clone, PartialEq)]
struct Seen {
    at: Vec3,
    turn: Quat,
    linear: Value,
    angular: Value,
}

type Tick = BTreeMap<String, Seen>;

fn vec3(v: &Value) -> Vec3 {
    let f = |i: usize| v[i].as_f64().unwrap() as f32;
    Vec3::new(f(0), f(1), f(2))
}

fn quat(v: &Value) -> Quat {
    let f = |i: usize| v[i].as_f64().unwrap() as f32;
    Quat::from_xyzw(f(0), f(1), f(2), f(3))
}

/// Every entity with `marker` in play, by id.
fn seen(rig: &mut Rig, marker: &str) -> Tick {
    let out = rig.ok(
        "query.run",
        json!({"with": [marker], "select": ["Transform", "Velocity"], "world": "play"}),
    );
    let rows = out["rows"].as_array().cloned().unwrap_or_default();
    rows.iter()
        .map(|row| {
            let c = &row["components"];
            let t = &c["Transform"];
            let v = &c["Velocity"];
            let seen = Seen {
                at: vec3(&t["translation"]),
                turn: quat(&t["rotation"]),
                linear: v["linear"].clone(),
                angular: v["angular"].clone(),
            };
            (row["id"].as_str().unwrap().to_owned(), seen)
        })
        .collect()
}

/// Steps `ticks` ticks one at a time, noting what has `marker` after each.
fn watch(rig: &mut Rig, ticks: u32, marker: &str) -> Vec<Tick> {
    (0..ticks)
        .map(|_| {
            rig.ok("sim.step", json!({"ticks": 1}));
            seen(rig, marker)
        })
        .collect()
}

/// Records the slab falling and breaking: starts after its first play tick, for `ticks` ticks.
fn record(rig: &mut Rig, slab: &Value, ticks: u32, every: u32) -> (Value, Vec<Tick>) {
    rig.ok("sim.step", json!({"ticks": 1}));
    rig.ok(
        "destruction.record",
        json!({"action": "start", "entity": slab, "name": "fall",
               "checkpoint_every": every, "actor": ACTOR}),
    );
    let seen = watch(rig, ticks, "Fragment");
    let out = rig.ok(
        "destruction.record",
        json!({"action": "stop", "entity": slab, "actor": ACTOR}),
    );
    (out, seen)
}

/// A fresh play session, one tick in (the breakable set up), playing the cache.
fn replay(
    rig: &mut Rig,
    slab: &Value,
    live_at: Option<u32>,
) -> Result<Value, concordia_api::ApiError> {
    rig.ok("sim.stop", json!({}));
    rig.ok("sim.step", json!({"ticks": 1}));
    let mut params = json!({"entity": slab, "name": "fall"});
    if let Some(at) = live_at {
        params["live_at"] = json!(at);
    }
    rig.call("destruction.play", params)
}

fn recipe(rig: &Rig) -> Breakable {
    let text = std::fs::read_to_string(rig.dir.path().join(RECIPE)).unwrap();
    concordia_scene::read_document(&text).unwrap()
}

#[test]
fn playback_matches_the_recorded_simulation_within_quantization() {
    let mut rig = Rig::new();
    let slab = rig.scene();
    let (out, recorded) = record(&mut rig, &slab, 150, 60);
    assert_eq!(out["ticks"], 150);
    assert!(
        recorded.last().unwrap().len() >= 2,
        "it broke while recording"
    );
    let entry = recipe(&rig).caches["fall"].clone();
    assert_eq!(entry.key, out["key"].as_str().unwrap());
    assert_eq!(
        (entry.ticks, entry.rate_hz, entry.checkpoint_every),
        (150, 60, 60)
    );
    assert_eq!(
        entry.recipe,
        concordia_fracture::recipe_hash(&recipe(&rig)).unwrap()
    );

    replay(&mut rig, &slab, None).unwrap();
    let played = watch(&mut rig, 150, "Played");
    for (tick, (want, got)) in recorded.iter().zip(&played).enumerate() {
        let ids = |t: &Tick| t.keys().cloned().collect::<Vec<_>>();
        assert_eq!(ids(got), ids(want), "tick {tick}: the same parts");
        for (id, w) in want {
            let g = &got[id];
            let off = g.at.distance(w.at);
            assert!(off <= 0.001, "tick {tick} {id}: {off} m off");
            let turn = concordia_destruction::cache::turn_between(g.turn, w.turn);
            assert!(
                turn <= 0.1_f32.to_radians(),
                "tick {tick} {id}: {turn} rad off"
            );
        }
    }
    // Played parts are not simulated: no bodies, no fragment state.
    for id in played.last().unwrap().keys() {
        let id = json!(id);
        for component in ["RigidBody", "Collider", "Fragment"] {
            assert!(
                rig.component(&id, component, "play").is_none(),
                "{id} {component}"
            );
        }
        assert!(
            rig.component(&id, "PieceRenderer", "play").is_some(),
            "{id} is drawn"
        );
    }
    // Past its end, playback holds the last pose.
    rig.ok("sim.step", json!({"ticks": 10}));
    assert_eq!(seen(&mut rig, "Played"), *played.last().unwrap());
}

#[test]
fn cache_is_invalidated_when_the_recipe_changes() {
    let mut rig = Rig::new();
    let slab = rig.scene();
    record(&mut rig, &slab, 30, 60);
    // Re-cut with stronger bonds: the cache is kept, but no longer matches its recipe.
    let mesh = recipe(&rig).source;
    rig.ok(
        "fracture.generate",
        json!({"mesh": mesh, "pattern": {"Slices": {"normal": [1.0, 0.0, 0.0], "count": 2}},
               "path": RECIPE, "actor": ACTOR,
               "structure": {"density": 1000.0, "strength": 5.0, "levels": [], "edges": []}}),
    );
    assert!(recipe(&rig).caches.contains_key("fall"));
    let err = replay(&mut rig, &slab, None).unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::InvalidParams, "{err:?}");
    assert!(err.message.contains("stale"), "{}", err.message);
    assert!(
        err.data
            .suggestions
            .iter()
            .any(|s| s.contains("destruction.record")),
        "{err:?}"
    );
    assert!(
        rig.component(&slab, "Played", "play").is_none(),
        "nothing plays a stale cache"
    );
    // Recorded again, it plays; with the DDC gone, it is missing rather than wrong.
    let mut rig = Rig::new();
    let slab = rig.scene();
    record(&mut rig, &slab, 30, 60);
    std::fs::remove_dir_all(rig.dir.path().join(".concordia/ddc")).unwrap();
    let err = replay(&mut rig, &slab, None).unwrap_err();
    assert!(err.message.contains("missing"), "{}", err.message);
}

#[test]
fn switch_to_live_sim_continues_with_the_cached_velocities() {
    let mut rig = Rig::new();
    let slab = rig.scene();
    let (_, recorded) = record(&mut rig, &slab, 150, 10);
    let id = slab.as_str().unwrap().to_owned();
    // The slab is still whole and falling at tick 20, a keyframe (it lands near tick 43).
    const AT: usize = 20;
    let at_switch = recorded[AT][&id].clone();
    assert!(
        at_switch.linear[1].as_f64().unwrap() < -1.0,
        "{at_switch:?}"
    );

    replay(&mut rig, &slab, Some(AT as u32)).unwrap();
    // Cache tick k shows on the (k + 1)th tick of playback.
    rig.ok("sim.step", json!({"ticks": AT + 1}));
    let live = seen(&mut rig, "Fragment");
    assert_eq!(
        live.keys().collect::<Vec<_>>(),
        [&id],
        "live again, still whole"
    );
    let now = &live[&id];
    assert_eq!(
        (&now.linear, &now.angular),
        (&at_switch.linear, &at_switch.angular)
    );
    assert!(now.at.distance(at_switch.at) <= 0.001);
    assert!(rig.component(&slab, "Played", "play").is_none());
    let body = rig.component(&slab, "RigidBody", "play").unwrap();
    assert_eq!(body["value"]["kind"], "Dynamic");
    // It goes on falling as recorded, then breaks on the ground on its own.
    rig.ok("sim.step", json!({"ticks": 5}));
    let later = &seen(&mut rig, "Fragment")[&id];
    let off = later.at.distance(recorded[AT + 5][&id].at);
    assert!(off <= 0.002, "{off} m from the recording 5 ticks on");
    rig.ok("sim.step", json!({"ticks": 100}));
    assert!(seen(&mut rig, "Fragment").len() >= 2, "it broke live");
}

#[test]
fn bad_record_and_play_calls_are_errors() {
    let mut rig = Rig::new();
    let slab = rig.scene();
    let start = json!({"action": "start", "entity": slab, "name": "fall", "actor": ACTOR});
    let err = rig.call("destruction.record", start.clone()).unwrap_err();
    assert_eq!(
        err.kind,
        ApiErrorKind::InvalidParams,
        "not playing: {err:?}"
    );
    rig.ok("sim.step", json!({"ticks": 1}));
    let stop = json!({"action": "stop", "entity": slab, "actor": ACTOR});
    assert!(
        rig.call("destruction.record", stop).is_err(),
        "not recording"
    );
    let nobody = json!({"action": "start", "entity": "0193a1c2-7e40-7000-8000-0000000000ff",
                        "name": "fall", "actor": ACTOR});
    assert!(
        rig.call("destruction.record", nobody).is_err(),
        "not a breakable"
    );
    rig.ok("destruction.record", start.clone());
    assert!(
        rig.call("destruction.record", start).is_err(),
        "already recording"
    );
    rig.ok("sim.step", json!({"ticks": 5}));
    rig.ok(
        "destruction.record",
        json!({"action": "stop", "entity": slab, "actor": ACTOR}),
    );
    rig.ok("sim.stop", json!({}));
    rig.ok("sim.step", json!({"ticks": 1}));
    let play = |name: &str, live_at: u32| json!({"entity": slab, "name": name, "live_at": live_at});
    let err = rig.call("destruction.play", play("crash", 0)).unwrap_err();
    assert!(
        err.message.contains("fall"),
        "names the caches there are: {err:?}"
    );
    let err = rig.call("destruction.play", play("fall", 6)).unwrap_err();
    assert_eq!(
        err.data.pointer.as_deref(),
        Some("/live_at"),
        "past the end: {err:?}"
    );
    rig.ok("destruction.play", play("fall", 5));
    assert!(
        rig.call("destruction.play", play("fall", 5)).is_err(),
        "already playing"
    );
}

const REPLAY: &str = "tests/replays/fall.replay.ron";

/// Records the slab's fall into cache "fall" inside a replay recording of the same session.
fn record_with_replay(rig: &mut Rig, slab: &Value, ticks: u32) -> Value {
    record_with_replay_then(rig, slab, ticks, 0)
}

/// [`record_with_replay`], with the replay going on `after` ticks past the cache's end.
fn record_with_replay_then(rig: &mut Rig, slab: &Value, ticks: u32, after: u32) -> Value {
    rig.ok(
        "replay.record",
        json!({"action": "start", "path": REPLAY, "actor": ACTOR}),
    );
    rig.ok("sim.step", json!({"ticks": 1}));
    rig.ok(
        "destruction.record",
        json!({"action": "start", "entity": slab, "name": "fall", "replay": REPLAY,
               "actor": ACTOR}),
    );
    rig.ok("sim.step", json!({"ticks": ticks}));
    let out = rig.ok(
        "destruction.record",
        json!({"action": "stop", "entity": slab, "actor": ACTOR}),
    );
    if after > 0 {
        rig.ok("sim.step", json!({"ticks": after}));
    }
    rig.ok("replay.record", json!({"action": "stop", "actor": ACTOR}));
    out
}

#[test]
fn a_cache_recorded_alongside_a_replay_rebuilds_identically_from_it() {
    let mut rig = Rig::new();
    let slab = rig.scene();
    let out = record_with_replay(&mut rig, &slab, 90);
    let entry = recipe(&rig).caches["fall"].clone();
    let source = entry.replay.clone().expect("the replay it came from");
    assert_eq!(source.path, REPLAY);
    assert_eq!(source.entity.to_string(), slab.as_str().unwrap());
    // A fresh clone: the recipe and replay are text in git; the DDC is not.
    std::fs::remove_dir_all(rig.dir.path().join(".concordia/ddc")).unwrap();
    let err = replay(&mut rig, &slab, None).unwrap_err();
    assert!(
        err.data
            .suggestions
            .iter()
            .any(|s| s.contains("destruction.rebuild")),
        "a missing cache with a replay suggests rebuilding it: {err:?}"
    );
    let rebuilt = rig.ok(
        "destruction.rebuild",
        json!({"recipe": RECIPE, "name": "fall", "actor": ACTOR}),
    );
    assert_eq!(rebuilt["key"], out["key"], "the same bytes as recorded");
    let played = replay(&mut rig, &slab, None).unwrap();
    assert_eq!(played["ticks"], 90);
}

#[test]
fn rebuilding_needs_the_replay_a_cache_was_recorded_with() {
    let mut rig = Rig::new();
    let slab = rig.scene();
    record(&mut rig, &slab, 10, 60);
    let err = rig
        .call(
            "destruction.rebuild",
            json!({"recipe": RECIPE, "name": "fall", "actor": ACTOR}),
        )
        .unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::InvalidParams, "{err:?}");
    assert!(err.message.contains("replay"), "{}", err.message);
}

#[test]
fn an_exported_cache_plays_without_the_ddc() {
    let mut rig = Rig::new();
    let slab = rig.scene();
    record(&mut rig, &slab, 30, 60);
    let file = "caches/slab_fall.dcache";
    rig.ok(
        "destruction.export",
        json!({"recipe": RECIPE, "name": "fall", "path": file, "actor": ACTOR}),
    );
    assert!(rig.dir.path().join(file).is_file());
    assert_eq!(recipe(&rig).caches["fall"].file.as_deref(), Some(file));
    std::fs::remove_dir_all(rig.dir.path().join(".concordia/ddc")).unwrap();
    let played = replay(&mut rig, &slab, None).unwrap();
    assert_eq!(played["ticks"], 30, "read from the committed file");
    let bad = json!({"recipe": RECIPE, "name": "fall", "path": "../out.dcache", "actor": ACTOR});
    assert!(
        rig.call("destruction.export", bad).is_err(),
        "stays in the project"
    );
}

#[test]
fn a_rebuild_records_only_the_caches_own_ticks_of_a_longer_replay() {
    let mut rig = Rig::new();
    let slab = rig.scene();
    let out = record_with_replay_then(&mut rig, &slab, 60, 30);
    assert_eq!(out["ticks"], 60);
    std::fs::remove_dir_all(rig.dir.path().join(".concordia/ddc")).unwrap();
    let rebuilt = rig.ok(
        "destruction.rebuild",
        json!({"recipe": RECIPE, "name": "fall", "actor": ACTOR}),
    );
    assert_eq!(
        rebuilt["key"], out["key"],
        "the same 60 ticks, not the replay's 90: {rebuilt}"
    );
}

#[test]
fn a_cache_follows_parts_of_several_pieces() {
    // Four slices whose outer bonds hold: the fall breaks only the middle one, so each part has
    // two pieces, and the recorder must find them by their lowest piece, as splits name them.
    let mut rig = Rig::new();
    let strong = 1e9;
    let edges = json!([{"a": 0, "b": 1, "strength": strong}, {"a": 2, "b": 3, "strength": strong}]);
    let slab = rig.scene_with(4, edges);
    let (_, recorded) = record(&mut rig, &slab, 90, 30);
    let parts = rig.ok("query.run", json!({"with": ["Fragment"], "world": "play"}));
    let mut pieces: Vec<Value> = parts["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["components"]["Fragment"]["pieces"].clone())
        .collect();
    pieces.sort_by_key(|p| p.to_string());
    assert_eq!(
        pieces,
        [json!([0, 1]), json!([2, 3])],
        "it split in the middle"
    );
    replay(&mut rig, &slab, None).unwrap();
    let played = watch(&mut rig, 90, "Played");
    for (tick, (want, got)) in recorded.iter().zip(&played).enumerate() {
        let ids = |t: &Tick| t.keys().cloned().collect::<Vec<_>>();
        assert_eq!(ids(got), ids(want), "tick {tick}: the same parts");
    }
}
