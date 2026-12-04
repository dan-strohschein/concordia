//! Godot behaviour traces → `.replay.ron` inputs plus playtest assertions (M5 5.7), in
//! `concordia-replay`'s formats, and `translate.verify`'s per-assertion diffs.

mod common;

use std::path::Path;
use std::sync::Arc;

use common::{ACTOR, Rig};
use concordia_translate::trace::{TraceBindings, convert, read_godot_trace};
use serde_json::json;

fn repo(rel: &str) -> String {
    std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(rel),
    )
    .unwrap_or_else(|e| panic!("{rel}: {e}"))
}

#[test]
fn trace_converts_to_replay_and_assertions_snapshot() {
    let trace = read_godot_trace(
        &repo("tests/fixtures/godot/oracle/trace.json"),
        Some(&repo("examples/godot-sample/input/walk.inputs")),
    )
    .unwrap();
    assert_eq!(trace.tick_rate_hz, 60.0);
    let bindings = TraceBindings::read(&common::mini_file("../trace/grove.bindings.ron")).unwrap();
    let out = convert(&trace, &bindings, "port/oracle/grove.replay.ron").unwrap();
    assert_eq!(out.replay.ticks, 300);
    assert_eq!(
        out.playtest.replay.as_deref(),
        Some("port/oracle/grove.replay.ron")
    );
    assert_eq!(out.playtest.scene, "imported/grove/scenes/grove.scene.ron");
    for a in &out.playtest.assertions {
        let parsed = concordia_assert::parse(a).unwrap_or_else(|e| panic!("{a}: {e}"));
        assert_eq!(&parsed.to_string(), a, "canonical text");
    }
    let event = out
        .playtest
        .assertions
        .iter()
        .find(|a| a.contains("PickupCollected"))
        .unwrap();
    assert_eq!(
        event,
        "after 76 ticks, within 4 ticks: event(\"PickupCollected\")"
    );
    assert!(
        out.unconverted.iter().any(|u| u.key == "anim_state"),
        "strings have no assertion form and are reported, not dropped: {:?}",
        out.unconverted
    );
    let replay = concordia_replay::write_replay(&out.replay).unwrap();
    concordia_replay::read_replay(&replay).expect("a valid replay");
    let playtest = concordia_scene::write_document(&out.playtest).unwrap();
    let unconverted: Vec<String> = out
        .unconverted
        .iter()
        .map(|u| format!("{}: {}", u.key, u.reason))
        .collect();
    insta::assert_snapshot!(format!(
        "# replay\n{replay}\n# playtest\n{playtest}\n# unconverted\n{}\n",
        unconverted.join("\n")
    ));
}

#[test]
fn inputs_become_press_and_hold_changes_one_tick_earlier() {
    let trace = read_godot_trace(
        r#"{"kind": "trace", "hz": 60, "frames": 10, "godot": "4.7.2", "samples": []}"#,
        Some("2 jump press\n4 jump release\n# comment\n\n"),
    )
    .unwrap();
    let bindings = TraceBindings::read("(scene: \"s.scene.ron\")").unwrap();
    let out = convert(&trace, &bindings, "r.replay.ron").unwrap();
    let ticks: Vec<(u64, bool, bool, bool)> = out
        .replay
        .inputs
        .iter()
        .map(|c| {
            let s = &c.actions["jump"];
            (c.tick, s.pressed, s.just_pressed, s.just_released)
        })
        .collect();
    assert_eq!(
        ticks,
        [
            (1, true, true, false),
            (2, true, false, false),
            (3, false, false, true),
            (4, false, false, false)
        ],
        "Godot physics tick n is the engine's tick n - 1 (its n-th step)"
    );
    assert!(out.playtest.assertions.is_empty());
}

#[test]
fn bad_traces_and_bindings_are_errors_not_panics() {
    for bad in [
        "",
        "{}",
        r#"{"kind": "probe"}"#,
        r#"{"kind": "trace", "hz": 0, "frames": 1, "samples": []}"#,
        r#"{"kind": "trace", "hz": 60, "frames": 1, "samples": [{"frame": "x"}]}"#,
    ] {
        assert!(read_godot_trace(bad, None).is_err(), "{bad}");
    }
    let ok = r#"{"kind": "trace", "hz": 60, "frames": 5, "samples": []}"#;
    for bad_inputs in ["1 jump hop", "x jump press", "0 jump press", "1 jump"] {
        assert!(
            read_godot_trace(ok, Some(bad_inputs)).is_err(),
            "{bad_inputs}"
        );
    }
    assert!(TraceBindings::read("(nope: 1)").is_err());
    let trace = read_godot_trace(ok, Some("9 jump press")).unwrap();
    let bindings = TraceBindings::read("(scene: \"s.scene.ron\")").unwrap();
    let err = convert(&trace, &bindings, "r.replay.ron")
        .unwrap_err()
        .to_string();
    assert!(err.contains("tick 9"), "inputs past the trace's end: {err}");
}

/// A scene with a still "Player" at x = 1, and a trace that has it at x = 1 on frame 10 and
/// x = 2 on frame 20.
fn verify_rig() -> Rig {
    let mut rig = Rig::with(vec![Arc::new(concordia_replay::ReplayModule::new())]);
    rig.ok(
        "entity.spawn",
        json!({"components": {
            "Name": "Player",
            "Transform": {"translation": [1.0, 0.0, 0.0], "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]},
        }, "actor": ACTOR}),
    );
    rig.ok("scene.save", json!({"actor": ACTOR}));
    rig.write(
        "port/oracle/walk.trace.json",
        &json!({"kind": "trace", "hz": 60, "frames": 30, "godot": "4.7.2", "samples": [
            {"frame": 10, "events": [], "player": [1.0, 0.0, 0.0]},
            {"frame": 20, "events": [], "player": [2.0, 0.0, 0.0]},
        ]})
        .to_string(),
    );
    rig.write(
        "port/oracle/walk.bindings.ron",
        "(scene: \"scenes/main.scene.ron\", properties: {\"player\": (select: Name(\"Player\"), field: \"Transform.translation\", tolerance: 0.01, position: true)})",
    );
    rig
}

#[test]
fn translate_verify_reports_per_assertion_diffs() {
    let mut rig = verify_rig();
    let converted = rig.ok(
        "translate.oracle",
        json!({"trace": {"trace": "port/oracle/walk.trace.json", "bindings": "port/oracle/walk.bindings.ron", "name": "walk"}, "actor": ACTOR}),
    );
    assert_eq!(converted["playtest"], "port/oracle/walk.playtest.ron");
    assert_eq!(converted["assertions"], 6);
    let out = rig.ok(
        "translate.verify",
        json!({"playtest": "port/oracle/walk.playtest.ron"}),
    );
    assert_eq!(out["ok"], false, "{out:#}");
    let rows = out["assertions"].as_array().unwrap();
    assert_eq!(rows.len(), 6, "{out:#}");
    let row = |tick: u64, lhs: &str| {
        rows.iter()
            .find(|r| r["tick"] == tick && r["subject"].as_str().unwrap().ends_with(lhs))
            .unwrap_or_else(|| panic!("{tick} {lhs}: {out:#}"))
            .clone()
    };
    let first = row(10, "Transform.translation.x");
    assert_eq!(first["status"], "passed");
    assert_eq!(first["expected"], 1.0);
    assert_eq!(first["actual"], 1.0);
    assert_eq!(first["diff"], 0.0);
    let second = row(20, "Transform.translation.x");
    assert_eq!(second["status"], "failed", "{second:#}");
    assert_eq!(second["expected"], 2.0);
    assert_eq!(second["actual"], 1.0);
    assert_eq!(second["diff"], -1.0);
    assert_eq!(second["tolerance"], 0.01);
    assert_eq!(row(20, "Transform.translation.y")["status"], "passed");
    assert_eq!(out["passed"], 5);
    assert_eq!(out["failed"], 1);
}

/// Edges of the input range: a release on the last frame has no settle change past the end
/// (the replay must stay valid), an input one frame past the end is refused, and so are a
/// fractional tick rate and a capture that is not a trace.
#[test]
fn trace_edges_are_kept_inside_the_trace_or_refused() {
    let five = r#"{"kind": "trace", "hz": 60, "frames": 5, "samples": []}"#;
    let bindings = TraceBindings::read("(scene: \"s.scene.ron\")").unwrap();
    let trace = read_godot_trace(five, Some("1 jump press\n5 jump release")).unwrap();
    let out = convert(&trace, &bindings, "r.replay.ron").unwrap();
    let ticks: Vec<u64> = out.replay.inputs.iter().map(|c| c.tick).collect();
    assert_eq!(ticks, [0, 1, 4], "no change at tick 5, the replay's end");
    let text = concordia_replay::write_replay(&out.replay).unwrap();
    concordia_replay::read_replay(&text).expect("a valid replay");

    let past = read_godot_trace(five, Some("6 jump press")).unwrap();
    let err = convert(&past, &bindings, "r.replay.ron")
        .unwrap_err()
        .to_string();
    assert!(err.contains("tick 6"), "{err}");

    let mut fractional = trace.clone();
    fractional.tick_rate_hz = 59.5;
    let err = convert(&fractional, &bindings, "r.replay.ron")
        .unwrap_err()
        .to_string();
    assert!(err.contains("59.5"), "{err}");

    for not_trace in [
        r#"{"kind": "probe", "hz": 60, "frames": 5, "samples": []}"#,
        r#"{"hz": 60, "frames": 5, "samples": []}"#,
    ] {
        let err = read_godot_trace(not_trace, None).unwrap_err().to_string();
        assert!(err.contains("kind"), "{not_trace}: {err}");
    }
}

/// A diff row reports the expectation's frame (Godot's), not the tick `assert.eval` decided at:
/// the sidecar is what ties a row to the trace.
#[test]
fn translate_verify_rows_report_the_expected_frame() {
    let mut rig = verify_rig();
    rig.ok(
        "translate.oracle",
        json!({"trace": {"trace": "port/oracle/walk.trace.json", "bindings": "port/oracle/walk.bindings.ron", "name": "walk"}, "actor": ACTOR}),
    );
    let expected = rig.read("port/oracle/walk.expected.ron");
    assert!(expected.contains("tick: 10,"), "{expected}");
    rig.write(
        "port/oracle/walk.expected.ron",
        &expected.replace("tick: 10,", "tick: 9,"),
    );
    let out = rig.ok(
        "translate.verify",
        json!({"playtest": "port/oracle/walk.playtest.ron"}),
    );
    let ticks: Vec<u64> = out["assertions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["tick"].as_u64().unwrap())
        .collect();
    assert_eq!(ticks.iter().filter(|t| **t == 9).count(), 3, "{out:#}");
    assert!(!ticks.contains(&10), "{out:#}");
}

/// An Unreal trace (M5 5.12): bindings in Unreal space convert locations (cm, Z up, left-handed)
/// and rotation quaternions into engine space, a quaternion asserted per component.
#[test]
fn unreal_trace_locations_and_rotations_convert_to_engine_space() {
    // Yaw 90° in Unreal (about Z, X towards Y) is −90° about the engine's +Y.
    let s = std::f64::consts::FRAC_1_SQRT_2;
    let json = format!(
        r#"{{"kind": "trace", "hz": 60, "frames": 3, "unreal": {{"map": "/Game/Sample"}},
            "samples": [{{"frame": 2, "door": [0.0, 0.0, {s}, {s}], "pawn": [100.0, 200.0, 50.0]}}]}}"#
    );
    let trace = read_godot_trace(&json, None).unwrap();
    assert!(trace.id.0.starts_with("unreal-trace:"), "{}", trace.id.0);
    let bindings = TraceBindings::read(
        r#"(scene: "scenes/door.scene.ron", space: Unreal, properties: {
            "door": (select: Name("DoorMesh"), field: "Transform.rotation", tolerance: 0.001, rotation: true),
            "pawn": (select: Name("Pawn"), field: "Transform.translation", tolerance: 0.01, position: true),
        })"#,
    )
    .unwrap();
    let out = convert(&trace, &bindings, "r.replay.ron").unwrap();
    let expected: Vec<(String, f64)> = out
        .expectations
        .assertions
        .iter()
        .map(|e| (e.subject.clone(), e.expected))
        .collect();
    let near = |subject: &str, v: f64| {
        expected
            .iter()
            .any(|(s, e)| s.ends_with(subject) && (e - v).abs() < 1e-9)
    };
    for (subject, v) in [
        ("rotation.x", 0.0),
        ("rotation.y", -s),
        ("rotation.z", 0.0),
        ("rotation.w", s),
        ("translation.x", 2.0),
        ("translation.y", 0.5),
        ("translation.z", -1.0),
    ] {
        assert!(near(subject, v), "{subject} = {v} in {expected:#?}");
    }
    assert!(out.unconverted.is_empty(), "{:?}", out.unconverted);
}

/// A rotation that isn't a usable quaternion (all zeros) converts to no assertion, and says why.
#[test]
fn a_zero_rotation_is_unconverted_not_asserted() {
    let json = r#"{"kind": "trace", "hz": 60, "frames": 3, "unreal": "5.4",
        "samples": [{"frame": 1, "door": [0.0, 0.0, 0.0, 0.0]}]}"#;
    let trace = read_godot_trace(json, None).unwrap();
    let bindings = TraceBindings::read(
        r#"(scene: "s.scene.ron", space: Unreal, properties: {
            "door": (select: Name("DoorMesh"), field: "Transform.rotation", tolerance: 0.001, rotation: true),
        })"#,
    )
    .unwrap();
    let out = convert(&trace, &bindings, "r.replay.ron").unwrap();
    assert!(
        out.playtest.assertions.is_empty(),
        "{:?}",
        out.playtest.assertions
    );
    let reasons: Vec<String> = out.unconverted.iter().map(|u| format!("{u:?}")).collect();
    assert!(
        reasons
            .iter()
            .any(|r| r.contains("door") && r.contains("quaternion")),
        "{reasons:?}"
    );
}

/// `translate.verify` on a scene whose "Door" holds rotation `held`, against an Unreal trace
/// with the door at yaw 270°.
fn verify_door_turn(held: glam::DQuat) -> serde_json::Value {
    let s = std::f64::consts::FRAC_1_SQRT_2;
    let mut rig = Rig::with(vec![Arc::new(concordia_replay::ReplayModule::new())]);
    rig.ok(
        "entity.spawn",
        json!({"components": {
            "Name": "Door",
            "Transform": {"translation": [0.0, 0.0, 0.0], "rotation": held.to_array(), "scale": [1.0, 1.0, 1.0]},
        }, "actor": ACTOR}),
    );
    rig.ok("scene.save", json!({"actor": ACTOR}));
    // Unreal yaw 270° about Z: (0, 0, sin 135°, cos 135°).
    rig.write(
        "port/oracle/turn.trace.json",
        &json!({"kind": "trace", "hz": 60, "frames": 3, "unreal": "5.4", "samples": [
            {"frame": 2, "door": [0.0, 0.0, s, -s]},
        ]})
        .to_string(),
    );
    rig.write(
        "port/oracle/turn.bindings.ron",
        "(scene: \"scenes/main.scene.ron\", space: Unreal, properties: {\"door\": (select: Name(\"Door\"), field: \"Transform.rotation\", tolerance: 0.001, rotation: true)})",
    );
    rig.ok(
        "translate.oracle",
        json!({"trace": {"trace": "port/oracle/turn.trace.json", "bindings": "port/oracle/turn.bindings.ron", "name": "turn"}, "actor": ACTOR}),
    );
    rig.ok(
        "translate.verify",
        json!({"playtest": "port/oracle/turn.playtest.ron"}),
    )
}

/// q and −q are one rotation (M5 5.12): an Unreal yaw past 180° gives the engine a quaternion
/// with w < 0, and the converted playtest passes on it and on its negation, but not on another
/// rotation.
#[test]
fn a_rotation_matches_whichever_sign_the_engine_holds() {
    // Unreal yaw 270° is −270° about the engine's +Y: w = cos(−135°) < 0.
    let engine = glam::DQuat::from_rotation_y(-1.5 * std::f64::consts::PI);
    assert!(engine.w < 0.0, "{engine}");
    for held in [engine, -engine] {
        let out = verify_door_turn(held);
        assert_eq!(out["ok"], true, "{held}: {out:#}");
    }
    let other = verify_door_turn(glam::DQuat::from_rotation_y(-0.5 * std::f64::consts::PI));
    assert_eq!(other["ok"], false, "Unreal yaw 90° is not 270°: {other:#}");
}
