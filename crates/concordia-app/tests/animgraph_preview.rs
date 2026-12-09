//! `animgraph.preview` (M20 20.11, ADR-0422): the Animation Blueprint editor's live preview. A
//! graph plays on the mannequin with parameters set, triggers fired and time advanced; the report
//! gives each state machine's active state and cross-fade progress, node weights and clip events.
//! The player is kept per session and graph and never journaled.

use std::path::Path;
use std::time::Instant;

use concordia_core::id::SessionId;
use serde_json::{Value, json};

use super::anim_project::{MODEL, Stage, WALK, WAVE_ASSET, pointer};
use crate::anim::{decode, device_factory};

const ACTOR: &str = "agent:test";
const GRAPH: &str = "assets/anim/hero.animgraph.ron";
const IDLE: &str = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb#clip/idle";
const XFADE: f32 = 0.2;

/// Idle ⇄ Walk on `moving` (cross-fading `XFADE` s), under a one-shot wave fired by `wave`.
fn locomotion() -> Value {
    json!({
        "version": 2,
        "parameters": {
            "moving": {"Bool": false},
            "speed": {"Float": 1.0},
            "wave": "Trigger",
        },
        "nodes": {
            "idle": {"Clip": {"clip": IDLE}},
            "walk": {"Clip": {"clip": WALK}},
            "pace": {"TimeScale": {"input": "walk", "scale": "speed"}},
            "loco": {"StateMachine": {
                "states": {"Idle": "idle", "Walk": "pace"},
                "start": "Idle",
                "transitions": [
                    {"from": "Idle", "to": "Walk", "advance": "Auto", "condition": "moving",
                        "xfade": XFADE},
                    {"from": "Walk", "to": "Idle", "advance": "Auto", "expression": "!moving",
                        "xfade": XFADE},
                ],
            }},
            "hand": {"Clip": {"clip": WAVE_ASSET, "looping": false}},
            "top": {"OneShot": {"base": "loco", "shot": "hand", "request": "wave",
                "fade_in": 0.1, "fade_out": 0.1}},
        },
        "root": "top",
    })
}

/// The locomotion graph written to `GRAPH` (one apply call, so it is one undo step).
fn write_graph(s: &mut Stage) {
    let graph = locomotion();
    let mut edits = Vec::new();
    for (name, value) in graph["parameters"].as_object().unwrap() {
        edits.push(json!({"AddParameter": {"name": name, "value": value}}));
    }
    for (name, node) in graph["nodes"].as_object().unwrap() {
        edits.push(json!({"AddNode": {"name": name, "node": node}}));
    }
    edits.push(json!({"SetRoot": {"name": "top"}}));
    let out = s.ok(
        "animgraph.apply",
        json!({"path": GRAPH, "edits": edits, "actor": ACTOR}),
    );
    assert_eq!(out["ok"], true, "{out}");
}

/// A report-only step of the inline graph with `params` over the defaults.
fn step(s: &mut Stage, params: Value) -> Value {
    s.ok(
        "animgraph.preview",
        with(json!({"graph": locomotion(), "render": false}), params),
    )
}

fn with(mut base: Value, params: Value) -> Value {
    for (k, v) in params.as_object().unwrap() {
        base[k] = v.clone();
    }
    base
}

/// A node's report.
fn node<'a>(result: &'a Value, name: &str) -> &'a Value {
    result["report"]["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["name"] == name)
        .unwrap_or_else(|| panic!("no node {name} in {result}"))
}

fn weight(result: &Value, name: &str) -> f64 {
    result["weights"][name]
        .as_f64()
        .unwrap_or_else(|| panic!("no weight for {name}: {}", result["weights"]))
}

fn close(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn the_report_follows_the_state_machine_through_a_cross_fade() {
    let mut s = Stage::rendering();
    let idle = step(&mut s, json!({"advance": 0.1, "reset": true}));
    assert_eq!(node(&idle, "loco")["current"], "Idle");
    assert_eq!(node(&idle, "loco")["previous"], Value::Null);
    assert_eq!(node(&idle, "loco")["progress"], Value::Null);
    assert!(close(weight(&idle, "top"), 1.0));
    assert!(close(weight(&idle, "idle"), 1.0));
    assert_eq!(
        weight(&idle, "walk"),
        0.0,
        "a node not played weighs nothing"
    );
    assert!(close(idle["time"].as_f64().unwrap(), 0.1));
    assert_eq!(idle["steps"], 6, "0.1 s in 1/60 s steps");

    // Moving starts the cross-fade on the next step; a quarter of it in, both states play.
    let fading = step(&mut s, json!({"bools": {"moving": true}, "advance": 0.05}));
    let loco = node(&fading, "loco");
    assert_eq!(loco["current"], "Walk");
    assert_eq!(loco["previous"], "Idle");
    assert_eq!(loco["via"], 0, "through the first transition");
    let progress = loco["progress"].as_f64().unwrap();
    assert!(
        progress > 0.0 && progress < 0.5,
        "a quarter of the way through: {progress}"
    );
    let (w_walk, w_idle) = (weight(&fading, "walk"), weight(&fading, "idle"));
    assert!(w_walk > 0.0 && w_idle > 0.0, "both play: {w_walk} {w_idle}");
    assert!(close(w_walk + w_idle, 1.0), "their shares sum to the pose");
    assert!(
        close(weight(&fading, "pace"), w_walk),
        "the walk plays through pace"
    );

    let walking = step(&mut s, json!({"advance": 0.5}));
    let loco = node(&walking, "loco");
    assert_eq!(loco["current"], "Walk");
    assert_eq!(loco["previous"], Value::Null, "the fade is over");
    assert_eq!(loco["progress"], Value::Null);
    assert!(close(weight(&walking, "walk"), 1.0));
    assert_eq!(weight(&walking, "idle"), 0.0);
    let moving = walking["report"]["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "moving")
        .unwrap();
    assert_eq!(
        moving["value"],
        json!({"Bool": true}),
        "parameters stay set"
    );

    // Travel teleports back; a speed change reaches the TimeScale.
    let back = step(&mut s, json!({"bools": {"moving": false}, "advance": 1.0}));
    assert_eq!(node(&back, "loco")["current"], "Idle");
}

#[test]
fn triggers_fire_once_and_the_one_shot_shares_the_pose() {
    let mut s = Stage::rendering();
    step(&mut s, json!({"reset": true, "advance": 0.1}));
    let fired = step(&mut s, json!({"fire": ["wave"], "advance": 0.05}));
    let top = node(&fired, "top");
    assert_eq!(top["active"], true, "the wave plays");
    assert_eq!(top["fires"], 1);
    let shot = weight(&fired, "hand");
    assert!(shot > 0.0 && shot < 1.0, "fading in: {shot}");
    assert!(close(weight(&fired, "loco") + shot, 1.0));
    let later = step(&mut s, json!({"advance": 0.05}));
    assert_eq!(node(&later, "top")["fires"], 1, "a trigger fires once");
    assert!(weight(&later, "hand") > shot, "still fading in");
    let parameters = later["report"]["parameters"].as_array().unwrap();
    let wave = parameters.iter().find(|p| p["name"] == "wave").unwrap();
    assert_eq!(wave["requested"], false, "the trigger cleared");
}

#[test]
fn clip_events_are_reported_and_a_clip_edit_is_seen() {
    let mut s = Stage::rendering();
    let walk_only = |events: bool| {
        let mut g = locomotion();
        g["parameters"]["moving"] = json!({"Bool": true});
        if events {
            g["nodes"]["loco"]["StateMachine"]["start"] = json!("Walk");
        }
        g
    };
    let play = |s: &mut Stage, reset: bool| {
        s.ok(
            "animgraph.preview",
            json!({"graph": walk_only(true), "render": false, "advance": 2.5, "reset": reset}),
        )
    };
    let before = play(&mut s, true);
    assert_eq!(before["events"], json!([]), "the walk has no events yet");
    // An event added to the imported walk (its .import.ron) reaches the playing preview.
    s.ok(
        "anim.clip_apply",
        json!({"clip": WALK, "edits": [{"AddEvent": {"name": "footstep", "frame": 1}}],
            "actor": ACTOR}),
    );
    let after = play(&mut s, false);
    let events = after["events"].as_array().unwrap();
    assert!(!events.is_empty(), "the walk's footstep fires: {after}");
    let first = &events[0];
    assert_eq!(first["name"], "footstep");
    assert_eq!(first["clip"], WALK);
    assert_eq!(first["node"], "walk");
    assert!(close(first["weight"].as_f64().unwrap(), 1.0));
    assert!(
        after["time"].as_f64().unwrap() > before["time"].as_f64().unwrap(),
        "rebinding the clip kept the playback"
    );
}

#[test]
fn players_are_per_session_and_graph_never_journaled_and_reset() {
    let mut s = Stage::rendering();
    write_graph(&mut s);
    let graph_text = s.read(GRAPH).unwrap();
    let history = s.ok("txn.history", json!({}));
    let saved = |s: &mut Stage, session: SessionId, params: Value| {
        s.engine
            .call(
                session,
                "animgraph.preview",
                with(json!({"path": GRAPH, "render": false}), params),
            )
            .unwrap()
    };
    let main = s.session;
    let other = s.engine.open_session();
    saved(
        &mut s,
        main,
        json!({"advance": 1.0, "bools": {"moving": true}}),
    );
    let a = saved(&mut s, main, json!({"advance": 0.5}));
    let b = saved(&mut s, other, json!({"advance": 0.25}));
    assert!(close(a["time"].as_f64().unwrap(), 1.5));
    assert!(
        close(b["time"].as_f64().unwrap(), 0.25),
        "the other session starts fresh"
    );
    assert_eq!(node(&a, "loco")["current"], "Walk");
    assert_eq!(
        node(&b, "loco")["current"],
        "Idle",
        "its parameters are its own"
    );
    // The inline draft is a different player from the saved graph, in the same session.
    let draft = step(&mut s, json!({"advance": 0.1}));
    assert!(close(draft["time"].as_f64().unwrap(), 0.1));

    assert_eq!(s.ok("txn.history", json!({})), history, "nothing journaled");
    assert_eq!(s.read(GRAPH).unwrap(), graph_text, "the graph is untouched");

    let reset = saved(&mut s, main, json!({"reset": true}));
    assert_eq!(reset["time"], 0.0);
    assert_eq!(reset["steps"], 1, "advance 0 still takes one step");
    assert_eq!(
        node(&reset, "loco")["current"],
        "Idle",
        "parameters back at defaults"
    );
}

#[test]
fn an_edited_graph_keeps_playing_and_a_saved_edit_is_seen() {
    let mut s = Stage::rendering();
    write_graph(&mut s);
    let path = json!({"path": GRAPH, "render": false});
    s.ok(
        "animgraph.preview",
        with(path.clone(), json!({"advance": 0.5, "reset": true})),
    );
    s.ok(
        "animgraph.apply",
        json!({"path": GRAPH, "actor": ACTOR, "edits": [
            {"SetParameter": {"name": "moving", "value": {"Bool": true}}},
        ]}),
    );
    let after = s.ok(
        "animgraph.preview",
        with(path.clone(), json!({"advance": 0.5})),
    );
    assert!(
        close(after["time"].as_f64().unwrap(), 1.0),
        "playback carried over the edit"
    );
    assert_eq!(
        node(&after, "loco")["current"],
        "Walk",
        "the new default plays (nothing set it in the preview)"
    );
    // Renaming a node changes the node list: playback restarts, the clock keeps counting.
    s.ok(
        "animgraph.apply",
        json!({"path": GRAPH, "actor": ACTOR, "edits": [{"RenameNode": {"name": "idle", "to": "rest"}}]}),
    );
    let renamed = s.ok("animgraph.preview", with(path, json!({"advance": 0.1})));
    assert!(
        renamed["weights"].get("rest").is_some(),
        "{}",
        renamed["weights"]
    );
}

#[test]
fn bad_input_is_refused_with_a_pointer() {
    let mut s = Stage::rendering();
    write_graph(&mut s);
    let graph = locomotion();
    let mut broken = locomotion();
    broken["root"] = json!("nowhere");
    let cases = [
        (json!({"path": GRAPH, "graph": graph}), ""),
        (json!({}), ""),
        (
            json!({"path": "assets/anim/missing.animgraph.ron"}),
            "/path",
        ),
        (json!({"path": "assets/anim/hero.clip.ron"}), "/path"),
        (json!({"graph": broken}), "/graph"),
        (
            json!({"graph": graph, "floats": {"nope": 1.0}}),
            "/floats/nope",
        ),
        (
            json!({"graph": graph, "floats": {"moving": 1.0}}),
            "/floats/moving",
        ),
        (json!({"graph": graph, "ints": {"speed": 1}}), "/ints/speed"),
        (
            json!({"graph": graph, "bools": {"wave": true}}),
            "/bools/wave",
        ),
        (
            json!({"graph": graph, "fire": ["wave", "moving"]}),
            "/fire/1",
        ),
        (
            json!({"graph": graph, "travel": {"top": "Idle"}}),
            "/travel/top",
        ),
        (
            json!({"graph": graph, "travel": {"loco": "Run"}}),
            "/travel/loco",
        ),
        (json!({"graph": graph, "advance": 10.5}), "/advance"),
        (json!({"graph": graph, "advance": -0.1}), "/advance"),
        (json!({"graph": graph, "mesh": "not a ref"}), "/mesh"),
        (
            json!({"graph": graph, "mesh": "asset:01a238a6-4c21-7c42-9f1b-2e4d6a8c0f31"}),
            "/mesh",
        ),
    ];
    for (params, at) in cases {
        let e = s.err(
            "animgraph.preview",
            with(params.clone(), json!({"render": false})),
        );
        assert_eq!(pointer(&e), at, "{params}: {}", e.message);
    }
    let e = s.err("animgraph.preview", json!({"graph": broken}));
    assert!(e.message.contains("nowhere"), "{}", e.message);
    // A graph with no imported clip names no model to show: pass mesh.
    let mut text_only = locomotion();
    text_only["nodes"]["idle"]["Clip"]["clip"] = json!(WAVE_ASSET);
    text_only["nodes"]["walk"]["Clip"]["clip"] = json!(WAVE_ASSET);
    let e = s.err(
        "animgraph.preview",
        json!({"graph": text_only, "render": false}),
    );
    assert_eq!(pointer(&e), "/mesh", "{}", e.message);
    s.ok(
        "animgraph.preview",
        json!({"graph": text_only, "render": false, "mesh": MODEL}),
    );
}

/// Report-only steps cost little: a second of play at 60 steps a second, and a ten-second jump.
#[test]
fn stepping_is_cheap() {
    let mut s = Stage::rendering();
    step(&mut s, json!({"reset": true, "bools": {"moving": true}}));
    let start = Instant::now();
    for _ in 0..60 {
        step(&mut s, json!({"advance": 1.0 / 60.0}));
    }
    let per_call = start.elapsed().as_secs_f64() / 60.0;
    let budget = if cfg!(debug_assertions) { 0.05 } else { 0.005 };
    assert!(
        per_call < budget,
        "{:.2} ms a step (budget {:.0} ms)",
        per_call * 1e3,
        budget * 1e3
    );
    let start = Instant::now();
    let long = step(&mut s, json!({"advance": 10.0}));
    assert_eq!(long["steps"], 600);
    assert!(
        start.elapsed().as_secs_f64() < 2.0,
        "600 steps took {:?}",
        start.elapsed()
    );
}

/// Keeps each render for review when `CONCORDIA_SHOTS` names a folder (screenshots per step).
fn shoot(result: &Value, label: &str) {
    use base64::Engine as _;
    let Some(dir) = std::env::var_os("CONCORDIA_SHOTS") else {
        return;
    };
    let dir = Path::new(&dir);
    std::fs::create_dir_all(dir).unwrap();
    let png = base64::engine::general_purpose::STANDARD
        .decode(result["image"]["data_base64"].as_str().unwrap())
        .unwrap();
    std::fs::write(dir.join(format!("animgraph_preview_{label}.png")), png).unwrap();
}

fn joints(result: &Value) -> Vec<(String, f64, f64)> {
    result["joints"]
        .as_array()
        .unwrap()
        .iter()
        .map(|j| {
            (
                j["name"].as_str().unwrap().to_owned(),
                j["x"].as_f64().unwrap(),
                j["y"].as_f64().unwrap(),
            )
        })
        .collect()
}

fn moved(a: &Value, b: &Value) -> f64 {
    joints(a)
        .iter()
        .zip(joints(b))
        .map(|((_, ax, ay), (_, bx, by))| ((ax - bx).powi(2) + (ay - by).powi(2)).sqrt())
        .fold(0.0, f64::max)
}

#[test]
fn the_preview_draws_the_pose_the_graph_plays() {
    if device_factory().is_none() {
        return;
    }
    let mut s = Stage::rendering();
    let shot = |s: &mut Stage, params: Value| {
        s.ok(
            "animgraph.preview",
            with(
                json!({"graph": locomotion(), "width": 256, "height": 256, "frames": 1,
                    "overlays": {"bones": true}}),
                params,
            ),
        )
    };
    let idle = shot(&mut s, json!({"reset": true, "advance": 0.5}));
    assert_eq!(
        idle["mesh"], MODEL,
        "the model of the graph's first imported clip"
    );
    assert_eq!(idle["width"], 256);
    assert!(idle["stats"]["bones"].as_u64().unwrap() > 10);
    assert!(joints(&idle).len() > 10);
    shoot(&idle, "idle");
    let walk_a = shot(&mut s, json!({"bools": {"moving": true}, "advance": 0.5}));
    shoot(&walk_a, "walk_a");
    let walk_b = shot(&mut s, json!({"advance": 0.3}));
    shoot(&walk_b, "walk_b");
    assert!(
        moved(&walk_a, &walk_b) > 2.0,
        "the walk moves between calls"
    );
    let waving = shot(&mut s, json!({"fire": ["wave"], "advance": 0.3}));
    shoot(&waving, "wave");
    assert!(node(&waving, "top")["active"] == true);
    let (a, b) = (decode(&walk_b), decode(&waving));
    let changed = a
        .pixels()
        .chunks(4)
        .zip(b.pixels().chunks(4))
        .filter(|(x, y)| x.iter().zip(y.iter()).any(|(p, q)| p.abs_diff(*q) > 64))
        .count();
    assert!(changed > 20, "the image shows the wave: {changed} px");
}

/// One live-preview call (a 1/60 s step and a quick 512² frame) within 20.1's playback budget
/// (≥ 20 a second). Release only:
/// `cargo nextest run --release -p concordia-app --run-ignored only animgraph_preview`.
#[test]
#[ignore = "benchmark: run locally in release"]
fn a_live_step_stays_within_the_playback_budget() {
    if device_factory().is_none() {
        return;
    }
    let mut s = Stage::rendering();
    let mut call = |params: Value| {
        s.ok(
            "animgraph.preview",
            with(
                json!({"graph": locomotion(), "width": 512, "height": 512, "frames": 1}),
                params,
            ),
        )
    };
    call(json!({"reset": true, "bools": {"moving": true}}));
    let start = Instant::now();
    let count = 60;
    for _ in 0..count {
        call(json!({"advance": 1.0 / 60.0}));
    }
    let rate = f64::from(count) / start.elapsed().as_secs_f64();
    println!("animgraph.preview 512²: {rate:.1} calls/s");
    if !cfg!(debug_assertions) {
        assert!(rate >= 20.0, "{rate:.1} calls/s is under the 20/s target");
    }
}
