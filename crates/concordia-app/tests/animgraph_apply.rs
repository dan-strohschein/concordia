//! The Animation Blueprint editor's engine side (M20 20.10): `animgraph.read` and
//! `animgraph.validate` with diagnostics, and `animgraph.apply`: a graph built in steps (written
//! while still invalid), all or nothing, one undo step per call, and refusals with pointers.

use serde_json::{Value, json};

use super::anim_project::{Stage, WALK, pointer};

const ACTOR: &str = "agent:test";
const GRAPH: &str = "assets/anim/hero.animgraph.ron";

fn apply(s: &mut Stage, edits: Value) -> Value {
    s.ok(
        "animgraph.apply",
        json!({"path": GRAPH, "edits": edits, "actor": ACTOR}),
    )
}

fn read(s: &mut Stage) -> Value {
    s.ok("animgraph.read", json!({"path": GRAPH}))
}

fn clip() -> Value {
    json!({"Clip": {"clip": WALK, "looping": true}})
}

fn messages(result: &Value) -> Vec<String> {
    result["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["message"].as_str().unwrap().to_owned())
        .collect()
}

/// Builds a two-state locomotion graph in the editor's steps; returns each step's result.
fn build(s: &mut Stage) -> Vec<Value> {
    vec![
        apply(
            s,
            json!([
                {"AddParameter": {"name": "moving", "value": {"Bool": false}}},
                {"AddNode": {"name": "loco", "node": {"StateMachine": {"states": {}, "start": ""}},
                    "at": [300.0, 0.0]}},
                {"SetRoot": {"name": "loco"}},
            ]),
        ),
        apply(
            s,
            json!([
                {"AddNode": {"name": "idle", "node": clip(), "at": [0.0, 0.0]}},
                {"AddNode": {"name": "walk", "node": clip(), "at": [0.0, 120.0]}},
                {"AddState": {"machine": "loco", "state": "Idle", "node": "idle"}},
                {"AddState": {"machine": "loco", "state": "Walk", "node": "walk", "at": [200.0, 0.0]}},
            ]),
        ),
        apply(
            s,
            json!([
                {"AddTransition": {"machine": "loco", "transition":
                    {"from": "Idle", "to": "Walk", "advance": "Auto", "condition": "moving"}}},
                {"AddTransition": {"machine": "loco", "transition":
                    {"from": "Walk", "to": "Idle", "advance": "Auto", "expression": "!moving"}}},
            ]),
        ),
    ]
}

#[test]
fn a_graph_is_built_in_steps_and_imports_when_it_validates() {
    let mut s = Stage::new();
    let steps = build(&mut s);
    // A state machine with no states yet, then states no transition reaches: written anyway.
    assert_eq!(steps[0]["written"], true);
    assert_eq!(steps[0]["ok"], false);
    assert!(
        messages(&steps[0])
            .iter()
            .any(|m| m.contains("start state")),
        "{:?}",
        steps[0]
    );
    assert_eq!(steps[1]["ok"], false);
    assert!(
        messages(&steps[1])
            .iter()
            .any(|m| m.contains("\"Walk\" is not reachable")),
        "{:?}",
        steps[1]
    );
    assert_eq!(steps[2]["ok"], true, "{:?}", steps[2]);
    assert_eq!(steps[2]["diagnostics"], json!([]));

    let got = read(&mut s);
    assert_eq!(got["ok"], true);
    assert_eq!(got["graph"]["root"], "loco");
    assert_eq!(
        got["graph"]["nodes"]["loco"]["StateMachine"]["start"],
        "Idle"
    );
    assert_eq!(got["graph"]["layout"]["loco/Walk"], json!([200.0, 0.0]));
    // The text on disk is a strict, importable graph (the layout is cosmetic).
    let text = s.read(GRAPH).unwrap();
    let strict = concordia_assets::read_animgraph(&text).unwrap();
    assert!(strict.layout.contains_key("idle"), "{text}");
    // A new file imports like any other (the editor's file watcher does this).
    let imported = s.ok("asset.import", json!({"path": GRAPH}));
    assert!(imported["id"].is_string(), "{imported}");
}

#[test]
fn each_apply_is_one_undo_step_and_redo_restores_it() {
    let mut s = Stage::new();
    build(&mut s);
    let built = s.read(GRAPH).unwrap();
    let renamed = apply(
        &mut s,
        json!([
            {"RenameNode": {"name": "walk", "to": "stride"}},
            {"RenameParameter": {"name": "moving", "to": "going"}},
            {"RenameState": {"machine": "loco", "state": "Walk", "to": "Stride"}},
        ]),
    );
    assert_eq!(renamed["ok"], true, "{renamed}");
    let after = s.read(GRAPH).unwrap();
    for gone in ["\"walk\"", "\"moving\"", "\"Walk\"", "!moving"] {
        assert!(!after.contains(gone), "{gone} left in:\n{after}");
    }
    assert!(
        after.contains("!going") && after.contains("\"loco/Stride\""),
        "{after}"
    );
    s.ok("txn.undo", json!({"actor": ACTOR}));
    assert_eq!(
        s.read(GRAPH).unwrap(),
        built,
        "one undo restores the three edits"
    );
    s.ok("txn.redo", json!({"actor": ACTOR}));
    assert_eq!(s.read(GRAPH).unwrap(), after);
    // Edits that change nothing write nothing (and add no undo step).
    let same = apply(&mut s, json!([{"SetRoot": {"name": "loco"}}]));
    assert_eq!(same["written"], false);
}

#[test]
fn a_refused_list_changes_nothing_and_points_at_the_edit() {
    let mut s = Stage::new();
    build(&mut s);
    let before = s.read(GRAPH).unwrap();
    let history = s.ok("txn.history", json!({}));
    let cases = [
        (
            json!([{"SetRoot": {"name": "idle"}}, {"AddNode": {"name": "idle", "node": clip()}}]),
            "/edits/1/name",
        ),
        (
            json!([{"Connect": {"node": "loco", "pin": "states/Idle", "child": "loco"}}]),
            "/edits/0/child",
        ),
        (
            json!([{"RemoveParameter": {"name": "moving"}}]),
            "/edits/0/name",
        ),
        (
            json!([{"MoveTransition": {"machine": "loco", "index": 0, "to": 5}}]),
            "/edits/0/to",
        ),
        (json!([]), "/edits"),
    ];
    for (edits, at) in cases {
        let e = s.err(
            "animgraph.apply",
            json!({"path": GRAPH, "edits": edits, "actor": ACTOR}),
        );
        assert_eq!(pointer(&e), at, "{edits}: {e:?}");
    }
    assert_eq!(s.read(GRAPH).unwrap(), before);
    assert_eq!(
        s.ok("txn.history", json!({})),
        history,
        "no undo step was added"
    );
    let e = s.err(
        "animgraph.apply",
        json!({"path": "assets/anim/hero.clip.ron", "edits": [{"SetRoot": {"name": "x"}}],
            "actor": ACTOR}),
    );
    assert_eq!(pointer(&e), "/path", "{e:?}");
}

#[test]
fn read_and_validate_list_every_problem_without_writing() {
    let mut s = Stage::new();
    build(&mut s);
    let broken = apply(
        &mut s,
        json!([
            {"SetTransition": {"machine": "loco", "index": 1, "transition":
                {"from": "Walk", "to": "Idle", "advance": "Auto", "expression": "moving +"}}},
            {"AddNode": {"name": "stray", "node": clip()}},
            {"AddParameter": {"name": "amount", "value": {"Int": 3}}},
            {"AddNode": {"name": "mix", "node": {"Blend2": {"a": "", "b": "", "amount": "amount"}}}},
        ]),
    );
    assert_eq!(broken["ok"], false);
    let got = read(&mut s);
    assert_eq!(got["diagnostics"], broken["diagnostics"]);
    let d = got["diagnostics"].as_array().unwrap();
    assert!(d.len() >= 4, "{d:?}");
    let expression = d
        .iter()
        .find(|d| d["column"].is_number())
        .expect("an expression error");
    assert_eq!(expression["node"], "loco");
    assert_eq!(expression["transition"], 1);
    assert!(d.iter().any(|d| d["node"] == "stray"), "{d:?}");
    assert!(
        d.iter()
            .any(|d| d["node"] == "mix" && d["message"].as_str().unwrap().contains("Float")),
        "{d:?}"
    );

    // validate: by path, or a graph given inline (the read graph, fixed), never written.
    let by_path = s.ok("animgraph.validate", json!({"path": GRAPH}));
    assert_eq!(by_path["diagnostics"], got["diagnostics"]);
    let mut fixed = got["graph"].clone();
    let nodes = fixed["nodes"].as_object_mut().unwrap();
    nodes.remove("stray");
    nodes.remove("mix");
    fixed["nodes"]["loco"]["StateMachine"]["transitions"][1]["expression"] = json!("!moving");
    let inline = s.ok("animgraph.validate", json!({"graph": fixed}));
    assert_eq!(inline, json!({"ok": true, "diagnostics": []}));
    assert_eq!(
        read(&mut s)["diagnostics"],
        got["diagnostics"],
        "validate wrote nothing"
    );

    for (params, at) in [
        (json!({}), ""),
        (json!({"path": GRAPH, "graph": fixed}), ""),
        (json!({"path": "assets/anim/none.animgraph.ron"}), "/path"),
    ] {
        let e = s.err("animgraph.validate", params.clone());
        assert_eq!(pointer(&e), at, "{params}: {e:?}");
    }
    let e = s.err(
        "animgraph.read",
        json!({"path": "assets/anim/none.animgraph.ron"}),
    );
    assert_eq!(pointer(&e), "/path");
}

#[test]
fn text_that_is_not_a_graph_is_refused_and_version_1_reads_as_version_2() {
    let mut s = Stage::new();
    build(&mut s);
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let v1 = std::fs::read_to_string(root.join("tests/fixtures/anim/v1/townsfolk.animgraph.ron"))
        .unwrap();
    std::fs::write(s.path(GRAPH), &v1).unwrap();
    let got = read(&mut s);
    assert_eq!(got["graph"]["version"], 2, "{got}");
    assert_eq!(got["ok"], true, "{got}");
    std::fs::write(s.path(GRAPH), "not a graph").unwrap();
    let e = s.err("animgraph.read", json!({"path": GRAPH}));
    assert_eq!(pointer(&e), "/path");
    let e = s.err(
        "animgraph.apply",
        json!({"path": GRAPH, "edits": [{"SetRoot": {"name": "x"}}], "actor": ACTOR}),
    );
    assert_eq!(pointer(&e), "/path");
}
