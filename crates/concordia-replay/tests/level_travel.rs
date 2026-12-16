//! Level travel in replays (M21 21.35, ADR-0450): a recording goes on across a `level.open`
//! travel, logs it as an external input at its tick, and a run travels again there and matches
//! every tick, with the input that was queued before the travel still steering after it.

mod common;

use std::sync::Arc;

use common::{Opts, Rig, steering};
use concordia_replay::read_replay;
use concordia_scripting::{ScriptsConfig, ScriptsModule};
use serde_json::json;

const PATH: &str = "tests/replays/travel.replay.ron";
const LEVEL: &str = "scenes/level2.scene.ron";

/// A rig with the scripts module (which serves `level.open`) and a second level on disk: the
/// test scene with its movers placed elsewhere.
fn rig(threads: usize) -> Rig {
    let dir = tempfile::tempdir().unwrap();
    let config = ScriptsConfig::for_project(dir.path(), 5);
    let rig = Rig::in_dir(
        dir,
        Opts {
            threads,
            extra: vec![Arc::new(ScriptsModule::new(config))],
            ..Opts::default()
        },
    );
    let scene = rig.file("scenes/test.scene.ron");
    let moved = scene.replacen("translation: (0.0", "translation: (7.5", 1);
    assert_ne!(moved, scene, "the second level differs");
    std::fs::write(rig.dir.path().join(LEVEL), moved).unwrap();
    rig
}

/// Records 120 ticks with steering input and a travel after tick 40; returns the last hash.
fn record(rig: &mut Rig) -> String {
    rig.ok(
        "replay.record",
        json!({"action": "start", "path": PATH, "checkpoint_every": 30}),
    );
    rig.ok("input.inject", json!({ "events": steering() }));
    rig.ok("sim.step", json!({"ticks": 40}));
    let opened = rig.ok(
        "level.open",
        json!({"scene": LEVEL, "options": "?from=test"}),
    );
    assert_eq!(opened["tick"], 40, "{opened}");
    let hash = rig.ok("sim.step", json!({"ticks": 80}))["world_hash"]
        .as_str()
        .unwrap()
        .to_owned();
    rig.ok("replay.record", json!({"action": "stop"}));
    hash
}

#[test]
fn a_recording_spans_a_travel_and_replays_it_at_its_tick() {
    let mut rig = rig(1);
    let recorded = record(&mut rig);
    let replay = read_replay(&rig.file(PATH)).unwrap();
    assert_eq!(replay.ticks, 120);
    let travels: Vec<_> = replay
        .external
        .iter()
        .filter(|e| e.source == concordia_api::TRAVEL_SOURCE)
        .map(|e| (e.tick, e.payload.clone()))
        .collect();
    assert_eq!(
        travels,
        [(
            40,
            json!({"scene": LEVEL, "options": "?from=test"}).to_string()
        )]
    );
    let run = rig.ok("replay.run", json!({"path": PATH}));
    assert_eq!(run["ok"], true, "{run}");
    assert_eq!(run["ticks"], 120);
    assert_eq!(run["world_hash"], recorded, "{run}");
    assert_eq!(
        rig.engine.level().unwrap().scene,
        LEVEL,
        "the run travelled too"
    );
}

#[test]
fn a_travel_recording_is_the_same_at_1_and_8_threads() {
    let one = record(&mut rig(1));
    assert_eq!(one, record(&mut rig(8)));
}
