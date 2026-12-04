//! M5 gate item 4 (`just gate-tests M5`, step 5.8): the Godot sample is playable. Its GDScripts,
//! translated with the 5.7 workflow into the native module in `examples/godot-sample-port`,
//! attach through their translation units when `import.run` imports `examples/godot-sample`.
//!
//! 1. Play: 600 ticks of the sample's scripted walk with no error logs, every transform finite,
//!    each script's component on its entity; the walk collects the gem and opens the door.
//! 2. Trace: Godot's trace (`tests/fixtures/godot/oracle/trace.json`), converted by
//!    `translate.oracle` into the port's `walk.playtest.ron`, replays within the bindings'
//!    tolerances (`port/oracle/walk.bindings.ron`); a bar it can't meet is a known gap in
//!    `tests/fixtures/godot/playable_known_gaps.ron`, judged by `known_gap::judge`.
//! 3. Determinism: the walk hashes the same at 1 and 8 threads, and its recording replays tick
//!    for tick at both.
//! 4. Goldens: the sample's two cameras at tick 120, each the first capture of a fresh engine.

#[path = "support/godot_port.rs"]
mod godot_port;
// The Lamplight gate's MCP session helpers (one copy of the module in the binary).
use crate::m2_lamplight::lamplight;

use std::path::Path;

use base64::Engine as _;
use concordia_testkit::golden::{Golden, RgbaImage};
use concordia_testkit::gpu_required;
use concordia_tests::known_gap::{GateGaps, judge};
use serde_json::{Value, json};

use godot_port::{PLAYTEST, open, play, project};
use lamplight::Town as Session;

/// Ticks the level plays.
const TICKS: u64 = 600;
/// The replay the determinism check records.
const REPLAY: &str = "replays/walk.replay.ron";
/// The known gaps, and the bar each trace value is judged on: |engine − Godot| / tolerance.
const GAPS: &str = "tests/fixtures/godot/playable_known_gaps.ron";
const TRACE_BAR: &str = "trace";
/// The golden suite, the tick the cameras capture at and their names in the sample.
const SUITE: &str = "m5_godot_playable";
const GOLDEN_TICK: u64 = 120;
const CAMERAS: [(&str, &str); 2] = [("Camera", "camera"), ("OverviewCamera", "overview")];

/// The single entity with `component` in the play world: its components.
async fn one(session: &Session, component: &str) -> Value {
    session.one(component, "play").await.1
}

#[tokio::test]
async fn godot_sample_imports_into_playable_scene() {
    let dir = project().await;
    let mut session = open(dir.path(), 1).await;
    // Each script's component on the entity Godot ran it on, its node references resolved.
    let (player, _) = session.named("Player", "edit").await;
    let mover = session.one("grove.Mover", "edit").await;
    assert_eq!(mover.0, player, "the mover is on the player");
    assert!(
        mover.1["InputActions"]["watch"]
            .to_string()
            .contains("move_forward")
    );
    let door = session.one("grove.Door", "edit").await.1;
    let (hinge, _) = session.named("Hinge", "edit").await;
    assert_eq!(door["grove.Door"]["hinge"], hinge.as_str());
    let (state, _) = session.named("GameState", "edit").await;
    let pickup = session.one("grove.Pickup", "edit").await.1;
    assert_eq!(pickup["grove.Pickup"]["game_state"], state.as_str());
    let score = session.one("grove.GameState", "edit").await.1;
    assert_eq!(score["grove.GameState"]["score"], 0);

    play(&mut session, TICKS).await;
    assert_eq!(
        session.errors().await,
        json!([]),
        "no error logs in {TICKS} ticks"
    );
    let transforms = session.all("Transform", "play").await;
    assert!(!transforms.is_empty());
    for (id, c) in &transforms {
        assert!(
            all_finite(&c["Transform"]),
            "{id}'s transform: {}",
            c["Transform"]
        );
    }
    // Playable: the walk collected the gem (hiding it) and opened the door.
    let pickup = one(&session, "grove.Pickup").await["grove.Pickup"].clone();
    assert_eq!(pickup["active"], false, "{pickup}");
    assert_eq!(
        one(&session, "grove.GameState").await["grove.GameState"]["score"],
        1
    );
    let gem_mesh = pickup["gem_mesh"].as_str().unwrap();
    assert!(
        session
            .all("MeshRenderer", "play")
            .await
            .iter()
            .all(|(id, _)| id != gem_mesh),
        "the collected gem is hidden"
    );
    let door = one(&session, "grove.Door").await["grove.Door"].clone();
    assert_eq!(door["is_open"], true, "{door}");
    let open_yaw = -100f64.to_radians();
    assert!(
        (door["yaw"].as_f64().unwrap() - open_yaw).abs() < 1e-9,
        "{door}"
    );
    session.client.shutdown().await;
}

#[tokio::test]
async fn godot_sample_trace_replays_within_tolerance() {
    let dir = project().await;
    let session = open(dir.path(), 1).await;
    let verify = session
        .ok("translate_verify", json!({"playtest": PLAYTEST}))
        .await;
    let gaps = GateGaps::from_text(
        &std::fs::read_to_string(concordia_tests::repo_root().join(GAPS)).unwrap(),
    )
    .unwrap();
    let bar = gaps.bar(TRACE_BAR).unwrap();
    assert_eq!(bar.limit, 1.0, "a value within its tolerance");
    let assertions = verify["assertions"].as_array().unwrap();
    assert!(
        assertions.len() > 250,
        "every sampled value is checked: {}",
        assertions.len()
    );
    let mut failures = Vec::new();
    for a in assertions {
        let name = trace_name(a);
        let value = match (
            a["status"].as_str(),
            a["diff"].as_f64(),
            a["tolerance"].as_f64(),
        ) {
            (Some("passed"), _, _) => 0.0,
            (_, Some(diff), Some(tol)) if tol > 0.0 => (diff.abs() / tol) as f32,
            // An exact value that missed: over the limit by how far it missed, so a known gap can
            // record it (never within the limit).
            (_, Some(diff), Some(_)) => 1.0 + (diff.abs() as f32).max(1e-3),
            _ => f32::INFINITY,
        };
        match judge(
            &name,
            value,
            bar.limit,
            bar.software.get(&name),
            gaps.margin,
        ) {
            Ok(line) if value > 0.0 => println!("{line}"),
            Ok(_) => {}
            Err(why) => failures.push(format!("{why}\n  {a}")),
        }
    }
    for name in bar.software.keys() {
        assert!(
            assertions.iter().any(|a| trace_name(a) == *name),
            "known gap {name} names no assertion"
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    assert_eq!(session.errors().await, json!([]));
    session.client.shutdown().await;
}

/// A trace assertion's name in the gaps file: `<subject>@<tick>`, or its text.
fn trace_name(a: &Value) -> String {
    match (a["subject"].as_str(), a["tick"].as_u64()) {
        (Some(s), Some(t)) => format!("{s}@{t}"),
        _ => a["assertion"].as_str().unwrap_or_default().to_owned(),
    }
}

#[tokio::test]
async fn godot_sample_is_deterministic_across_threads() {
    let dir = project().await;
    let copies: Vec<tempfile::TempDir> = (0..3).map(|_| tempfile::tempdir().unwrap()).collect();
    for copy in &copies {
        concordia_tests::copy_project(dir.path(), copy.path()).unwrap();
    }
    let mut recorder = open(dir.path(), 1).await;
    recorder
        .ok("replay_record", json!({"action": "start", "path": REPLAY}))
        .await;
    let hash = play(&mut recorder, TICKS).await;
    recorder
        .ok("replay_record", json!({"action": "stop"}))
        .await;
    recorder.client.shutdown().await;
    for copy in &copies {
        let replay = dir.path().join(REPLAY);
        std::fs::create_dir_all(copy.path().join("replays")).unwrap();
        std::fs::copy(&replay, copy.path().join(REPLAY)).unwrap();
    }

    let mut eight = open(copies[0].path(), 8).await;
    assert_eq!(
        play(&mut eight, TICKS).await,
        hash,
        "8 threads play to the same hash"
    );
    eight.client.shutdown().await;
    let replay = |threads: usize, root: &Path| {
        let (root, hash) = (root.to_path_buf(), hash.clone());
        async move {
            let session = open(&root, threads).await;
            let run = session.ok("replay_run", json!({"path": REPLAY})).await;
            assert_eq!(run["ok"], true, "{threads} threads: {run}");
            assert_eq!(
                run["world_hash"],
                hash.as_str(),
                "{threads} threads replay to the hash"
            );
            assert_eq!(session.errors().await, json!([]));
            session.client.shutdown().await;
        }
    };
    tokio::join!(replay(1, copies[1].path()), replay(8, copies[2].path()));
}

#[tokio::test]
async fn godot_sample_matches_goldens() {
    if !concordia_tests::has_device() && !gpu_required() {
        return;
    }
    let backend = concordia_rhi_select::choose_from_env(Default::default()).unwrap();
    let dir = project().await;
    let store = Golden::from_env();
    let mut failures = Vec::new();
    for (camera, name) in CAMERAS {
        // A fresh server per camera: each image is its engine's first capture (Photon GI).
        let mut session = open(dir.path(), 1).await;
        session.step(GOLDEN_TICK).await;
        let Some(image) = capture(&session, camera).await else {
            session.client.shutdown().await;
            return;
        };
        if let Err(e) = store.check_on(Some(backend), SUITE, name, &image) {
            failures.push(format!("{name}: {e}"));
        }
        assert_eq!(session.errors().await, json!([]));
        session.client.shutdown().await;
    }
    assert!(failures.is_empty(), "{failures:#?}");
}

/// 1280 × 720 through the camera named `camera`, or `None` with no GPU here (allowed unless
/// `CONCORDIA_REQUIRE_GPU=1`).
async fn capture(session: &Session, camera: &str) -> Option<RgbaImage> {
    let (id, _) = session.named(camera, "play").await;
    let args = json!({"camera": id, "width": 1280, "height": 720, "world": "play"});
    let result =
        serde_json::to_value(session.client.call_raw("capture_screenshot", args).await).unwrap();
    if result["isError"] == true {
        assert!(
            result.to_string().contains("GpuUnavailable") && !gpu_required(),
            "capture failed: {result}"
        );
        return None;
    }
    let data = result["content"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "image")
        .expect("an image")["data"]
        .as_str()
        .unwrap()
        .to_owned();
    let png = base64::engine::general_purpose::STANDARD
        .decode(data)
        .unwrap();
    Some(RgbaImage::from_png(&png).expect("a PNG"))
}

/// Whether every number in a JSON tree is finite (a non-finite float serializes as `null`).
fn all_finite(value: &Value) -> bool {
    concordia_tests::rig_gate::all_finite(value)
}
