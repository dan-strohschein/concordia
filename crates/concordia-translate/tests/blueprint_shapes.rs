//! Blueprint shapes BP_Door doesn't have (M5 5.12): function and macro graphs, two event graphs,
//! scaled and unscaled defaults, a placeholder with a linked input, review notes; and the
//! methods' handling of them and of paths outside the bundle.

mod common;

use concordia_graph::{GraphKind, Input, Literal, PLACEHOLDER};
use concordia_translate::blueprint::{BlueprintDump, BlueprintModel};
use concordia_translate::maps::K2Map;
use concordia_translate::scaffold::{Skeleton, blueprint_skeletons};
use serde_json::{Value, json};

use common::Rig;

/// A pin: `(name, direction, category, default, links as (node, pin))`.
fn pin(
    name: &str,
    dir: &str,
    category: &str,
    default: Option<&str>,
    links: &[(&str, &str)],
) -> Value {
    let sub = (category == "real").then_some("double");
    json!({
        "name": name,
        "direction": dir,
        "default": default,
        "links": links.iter().map(|(n, p)| json!({"node": n, "pin": p})).collect::<Vec<_>>(),
        "type": {"category": category, "container": "none", "object": null, "sub_category": sub},
    })
}

fn node(class: &str, id: &str, member: Option<(&str, &str)>, pins: Vec<Value>, x: i64) -> Value {
    json!({
        "class": class,
        "id": id,
        "member": member.map(|(parent, name)| json!({"parent": parent, "name": name})),
        "pins": pins,
        "position": [x, 0],
    })
}

const ACTOR: &str = "/Script/Engine.Actor";
const MATH: &str = "/Script/Engine.KismetMathLibrary";

/// BP_Lift: an event graph (tick → set rotation from a 45° yaw → an unmapped Delay fed by a
/// variable; a divide with defaults), a second event graph, a function and a macro.
fn lift_text() -> String {
    let event_graph = vec![
        node(
            "K2Node_Event",
            "Tick",
            Some((ACTOR, "ReceiveTick")),
            vec![
                pin("then", "output", "exec", None, &[("SetRot", "execute")]),
                pin("DeltaSeconds", "output", "real", None, &[]),
            ],
            0,
        ),
        node(
            "K2Node_CallFunction",
            "Rot",
            Some((MATH, "MakeRotator")),
            vec![
                pin("Roll", "input", "real", Some("0.0"), &[]),
                pin("Pitch", "input", "real", Some("0.0"), &[]),
                pin("Yaw", "input", "real", Some("45.0"), &[]),
                pin(
                    "ReturnValue",
                    "output",
                    "struct",
                    None,
                    &[("SetRot", "NewRotation")],
                ),
            ],
            300,
        ),
        node(
            "K2Node_CallFunction",
            "SetRot",
            Some((ACTOR, "K2_SetActorRotation")),
            vec![
                pin("execute", "input", "exec", None, &[("Tick", "then")]),
                pin("then", "output", "exec", None, &[("Wait", "execute")]),
                pin(
                    "NewRotation",
                    "input",
                    "struct",
                    None,
                    &[("Rot", "ReturnValue")],
                ),
            ],
            600,
        ),
        node(
            "K2Node_VariableGet",
            "GetWait",
            Some(("self", "WaitTime")),
            vec![pin(
                "WaitTime",
                "output",
                "real",
                None,
                &[("Wait", "Duration")],
            )],
            600,
        ),
        node(
            "K2Node_CallFunction",
            "Wait",
            Some(("/Script/Engine.KismetSystemLibrary", "Delay")),
            vec![
                pin("execute", "input", "exec", None, &[("SetRot", "then")]),
                pin(
                    "Duration",
                    "input",
                    "real",
                    Some("0.2"),
                    &[("GetWait", "WaitTime")],
                ),
                pin("Completed", "output", "exec", None, &[]),
            ],
            900,
        ),
        node(
            "K2Node_CallFunction",
            "Div",
            Some((MATH, "Divide_DoubleDouble")),
            vec![
                pin("A", "input", "real", Some("6.0"), &[]),
                pin("B", "input", "real", Some("4.0"), &[]),
                pin("ReturnValue", "output", "real", None, &[]),
            ],
            900,
        ),
    ];
    let lone = |id: &str| vec![node("K2Node_FunctionEntry", id, None, vec![], 0)];
    json!({
        "kind": "blueprint",
        "object_path": "/Game/BP_Lift.BP_Lift",
        "generated_class": "/Game/BP_Lift.BP_Lift_C",
        "parent_class": ACTOR,
        "references": [],
        "components": [],
        "variables": [{"name": "WaitTime", "default": "1.5", "flags": [],
            "type": {"category": "real", "container": "none", "object": null, "sub_category": "double"}}],
        "timelines": [{"name": "Rise", "length": 2.0, "loop": true, "auto_play": false,
            "tracks": [{"name": "Height", "kind": "float", "keys": []}]}],
        "graphs": [
            {"kind": "ubergraph", "name": "EventGraph", "nodes": event_graph},
            {"kind": "ubergraph", "name": "Combat", "nodes": [
                node("K2Node_Event", "Begin", Some((ACTOR, "ReceiveBeginPlay")), vec![], 0),
            ]},
            {"kind": "function", "name": "Raise", "nodes": lone("RaiseEntry")},
            {"kind": "macro", "name": "Helper", "nodes": lone("HelperEntry")},
        ],
    })
    .to_string()
}

fn lift() -> BlueprintDump {
    BlueprintDump::from_json("BP_Lift", &lift_text()).unwrap()
}

fn skeletons() -> Vec<Skeleton> {
    blueprint_skeletons(&lift(), &K2Map::builtin().unwrap()).unwrap()
}

/// The graph id the skeleton gives K2 node `node` of graph `graph`.
fn gid(graph: &str, node: &str) -> String {
    concordia_graph::named_id(&format!("/Game/BP_Lift.BP_Lift#{graph}/{node}"))
}

#[test]
fn blueprint_model_lists_functions_macros_and_tracks() {
    let model = BlueprintModel::of(&lift());
    assert_eq!(model.functions, ["Raise"]);
    assert_eq!(model.macros, ["Helper"]);
    assert_eq!(model.timelines[0].tracks, ["Height: float"]);
    assert!(model.timelines[0].looping);
}

#[test]
fn blueprint_skeleton_kinds_follow_the_graphs() {
    let kinds: Vec<(String, GraphKind)> = skeletons()
        .into_iter()
        .map(|s| (s.name, s.graph.kind))
        .collect();
    assert_eq!(
        kinds,
        [
            ("EventGraph".into(), GraphKind::Event),
            ("Combat".into(), GraphKind::Event),
            ("Raise".into(), GraphKind::Function),
            ("Helper".into(), GraphKind::Function),
        ]
    );
}

#[test]
fn blueprint_skeleton_converts_defaults_by_their_pin_scale() {
    let s = &skeletons()[0];
    let rot = &s.graph.nodes[&gid("EventGraph", "Rot")];
    assert_eq!(rot.op, "quat.from_euler");
    let float = |input: Option<&Input>| match input {
        Some(Input::Value(Literal::Float(v))) => *v,
        other => panic!("{other:?}"),
    };
    let yaw = float(rot.inputs.get("yaw"));
    assert!(
        (yaw - (-std::f64::consts::FRAC_PI_4)).abs() < 1e-12,
        "45° yaw is −π/4: {yaw}"
    );
    assert_eq!(float(rot.inputs.get("pitch")), 0.0);
    let div = &s.graph.nodes[&gid("EventGraph", "Div")];
    assert_eq!(
        float(div.inputs.get("a")),
        6.0,
        "unscaled defaults stay as written"
    );
    assert_eq!(float(div.inputs.get("b")), 4.0);
    let wait = s
        .graph
        .variables
        .iter()
        .find(|v| v.name == "WaitTime")
        .unwrap();
    assert_eq!(wait.default, Some(Literal::Float(1.5)));
}

#[test]
fn blueprint_placeholder_keeps_its_source_and_linked_inputs() {
    let s = &skeletons()[0];
    let wait = &s.graph.nodes[&gid("EventGraph", "Wait")];
    assert_eq!(wait.op, PLACEHOLDER);
    let Some(Input::Value(Literal::Text(source))) = wait.inputs.get("source") else {
        panic!("{:?}", wait.inputs);
    };
    let source: Value = serde_json::from_str(source).unwrap();
    assert_eq!(source["id"], "Wait");
    assert_eq!(
        wait.inputs.get("Duration"),
        Some(&Input::Link(gid("EventGraph", "GetWait"), "value".into())),
        "the linked input stays, under its K2 pin name"
    );
}

#[test]
fn blueprint_review_notes_prefer_the_coordinate_note() {
    let map = K2Map::builtin().unwrap();
    let s = &skeletons()[0];
    let note = |key: &str| {
        s.review
            .iter()
            .find(|r| r.key == key)
            .unwrap_or_else(|| panic!("{key} in {:?}", s.review))
            .note
            .clone()
    };
    let set = map.entry("Actor::K2_SetActorRotation").unwrap();
    assert!(!set.coordinate_note.is_empty());
    assert_eq!(note("Actor::K2_SetActorRotation"), set.coordinate_note);
    let div = map.entry("KismetMathLibrary::Divide_DoubleDouble").unwrap();
    assert!(div.coordinate_note.is_empty());
    assert_eq!(
        note("KismetMathLibrary::Divide_DoubleDouble"),
        div.semantics
    );
    assert!(
        s.review.iter().all(|r| r.key != "Actor::ReceiveTick"),
        "exact entries need no review"
    );
}

#[test]
fn blueprint_skeleton_exec_links_are_sorted() {
    for s in skeletons() {
        let mut sorted = s.graph.exec.clone();
        sorted.sort();
        assert_eq!(s.graph.exec, sorted, "{}", s.name);
    }
    assert_eq!(skeletons()[0].graph.exec.len(), 2);
}

/// A bundle folder holding BP_Lift, and a copy outside it.
fn bundle() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for rel in ["bundle/blueprints/BP_Lift.json", "outside/BP_Lift.json"] {
        let path = dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, lift_text()).unwrap();
    }
    dir
}

#[test]
fn scaffold_writes_one_graph_per_blueprint_graph() {
    let dir = bundle();
    let source = dir.path().join("bundle").to_string_lossy().into_owned();
    let mut rig = Rig::new();
    let out = rig.ok(
        "translate.scaffold",
        json!({"source": source, "script": "blueprints/BP_Lift.json"}),
    );
    let paths: Vec<&str> = out["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().unwrap())
        .collect();
    assert_eq!(
        paths,
        [
            "graphs/BP_Lift.graph.ron",
            "graphs/BP_Lift_Combat.graph.ron",
            "graphs/BP_Lift_Raise.graph.ron",
            "graphs/BP_Lift_Helper.graph.ron",
        ]
    );
    let graphs: Vec<&str> = out["placeholders"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["graph"].as_str().unwrap())
        .collect();
    assert_eq!(
        graphs,
        ["EventGraph", "Combat", "Raise", "Helper"],
        "{out:#}"
    );
    let err = rig
        .call(
            "translate.scaffold",
            json!({"source": source, "script": "blueprints/BP_Lift.json",
                "suites": [{"path": "tests/test_lift.gd", "name": "Lift"}]}),
        )
        .unwrap_err();
    assert!(
        err.message.contains("no GDScript suites"),
        "{}",
        err.message
    );
}

/// A script path that leaves the bundle (`..`, or absolute) is refused, naming the path, even
/// when the file it reaches is a valid dump.
#[test]
fn blueprint_paths_outside_the_bundle_are_refused() {
    let dir = bundle();
    let source = dir.path().join("bundle").to_string_lossy().into_owned();
    let outside = dir.path().join("outside/BP_Lift.json");
    let mut rig = Rig::new();
    for script in [
        "../outside/BP_Lift.json".to_owned(),
        "blueprints/../../outside/BP_Lift.json".to_owned(),
        outside.to_string_lossy().into_owned(),
    ] {
        for method in ["translate.inspect", "translate.scaffold"] {
            let err = rig
                .call(method, json!({"source": source, "script": script}))
                .unwrap_err();
            assert!(
                err.message.contains(&script) && err.message.contains("inside the bundle"),
                "{method} {script}: {}",
                err.message
            );
        }
    }
    let ok = rig.ok(
        "translate.inspect",
        json!({"source": source, "script": "blueprints/BP_Lift.json"}),
    );
    assert_eq!(ok["blueprint"]["name"], "BP_Lift");
}
