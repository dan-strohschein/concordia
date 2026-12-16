//! Animgraph edits (M20 20.10, ADR-0422): every `AnimGraphEdit` kind, renames that rewrite every
//! reference, refusals with pointers, all or nothing, the cosmetic layout, and diagnostics that
//! list every problem in validation's order.

use std::path::Path;
use std::time::Instant;

use concordia_assets::{
    AdvanceMode, AnimGraph, AnimGraphDiagnostic, AnimGraphEdit, AnimNode, GraphEditError,
    Parameter, StateTransition, SwitchMode, apply_graph_edits, read_animgraph,
    read_animgraph_shape, state_key, write_animgraph, write_animgraph_shape,
};
use serde_json::{Value, json};

const WALK: &str = "asset:01a238a6-4bbe-7725-b1e1-8a4811bd72cb#clip/walk";

fn fixture(path: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::read_to_string(root.join(path)).unwrap()
}

/// The M13 gate graph: every node kind, a state machine with expressions and conditions.
fn gate() -> AnimGraph {
    read_animgraph(&fixture("tests/fixtures/anim/m13/gate.animgraph.ron")).unwrap()
}

fn edits(v: Value) -> Vec<AnimGraphEdit> {
    serde_json::from_value(v).unwrap()
}

fn apply(graph: &mut AnimGraph, v: Value) {
    apply_graph_edits(graph, &edits(v)).unwrap_or_else(|(i, e)| panic!("edit {i}: {e:?}"));
}

/// The refusal's edit index and pointer; the graph must be unchanged.
fn refused(graph: &AnimGraph, v: Value) -> (usize, GraphEditError) {
    let mut g = graph.clone();
    let out = apply_graph_edits(&mut g, &edits(v)).expect_err("should be refused");
    assert_eq!(&g, graph, "a refused list changes nothing");
    out
}

fn clip() -> Value {
    json!({"Clip": {"clip": WALK, "looping": true}})
}

fn transition(from: &str, to: &str) -> Value {
    json!({"from": from, "to": to, "advance": "Auto", "condition": "moving", "xfade": 0.2})
}

fn messages(g: &AnimGraph) -> Vec<String> {
    g.diagnostics().iter().map(ToString::to_string).collect()
}

/// A locomotion machine, built in steps the way the editor builds one.
fn built() -> AnimGraph {
    let mut g = AnimGraph::default();
    apply(
        &mut g,
        json!([
            {"AddParameter": {"name": "moving", "value": {"Bool": false}}},
            {"AddParameter": {"name": "speed", "value": {"Float": 0.5}}},
            {"AddNode": {"name": "idle", "node": clip(), "at": [0.0, 0.0]}},
            {"AddNode": {"name": "walk", "node": clip(), "at": [0.0, 120.0]}},
            {"AddNode": {"name": "loco", "node": {"StateMachine": {"states": {}, "start": ""}}}},
            {"SetRoot": {"name": "loco"}},
            {"AddState": {"machine": "loco", "state": "Idle", "node": "idle", "at": [40.0, 0.0]}},
            {"AddState": {"machine": "loco", "state": "Walk", "node": "walk"}},
            {"AddTransition": {"machine": "loco", "transition": transition("Idle", "Walk")}},
            {"AddTransition": {"machine": "loco", "transition": transition("Walk", "Idle")}},
        ]),
    );
    g
}

#[test]
fn a_graph_built_in_steps_validates_and_writes_its_layout() {
    let g = built();
    assert_eq!(messages(&g), Vec::<String>::new());
    let AnimNode::StateMachine { start, states, .. } = &g.nodes["loco"] else {
        panic!("loco is a state machine")
    };
    assert_eq!(start, "Idle", "the first state became the start");
    assert_eq!(states["Walk"], "walk");
    assert_eq!(g.layout[&state_key("loco", "Idle")], (40.0, 0.0));
    assert_eq!(g.layout["walk"], (0.0, 120.0));
    let text = write_animgraph(&g).unwrap();
    assert!(text.contains("layout:"), "{text}");
    assert_eq!(read_animgraph(&text).unwrap(), g, "the layout round-trips");
}

#[test]
fn an_unfinished_graph_writes_and_lists_every_problem() {
    let mut g = AnimGraph::default();
    apply(
        &mut g,
        json!([
            {"AddNode": {"name": "mix", "node": {"Blend2": {"a": "", "b": "", "amount": "amt"}}}},
            {"AddNode": {"name": "stray", "node": clip()}},
        ]),
    );
    let all = g.diagnostics();
    assert_eq!(
        g.validate().unwrap_err(),
        all[0],
        "validate reports the first diagnostic"
    );
    let text = messages(&g).join("\n");
    for expected in [
        "graph root \"\" names no node",
        "node \"mix\": has an input that plays nothing",
        "node \"mix\": unknown parameter \"amt\"",
    ] {
        assert!(text.contains(expected), "missing {expected:?} in:\n{text}");
    }
    assert!(write_animgraph(&g).is_err(), "the strict writer refuses it");
    let shape = write_animgraph_shape(&g).unwrap();
    assert_eq!(
        read_animgraph_shape(&shape).unwrap(),
        g,
        "the shape writer keeps it"
    );
    assert!(
        !shape.contains("layout"),
        "an empty layout is left out:\n{shape}"
    );
}

#[test]
fn diagnostics_name_what_the_editor_highlights() {
    let mut g = built();
    apply(
        &mut g,
        json!([{"SetTransition": {"machine": "loco", "index": 1, "transition":
            {"from": "Walk", "to": "Idle", "expression": "speed <"}}}]),
    );
    let d: Vec<AnimGraphDiagnostic> = g.diagnostics().iter().map(Into::into).collect();
    assert_eq!(d.len(), 1, "{d:?}");
    assert_eq!(d[0].node.as_deref(), Some("loco"));
    assert_eq!(d[0].transition, Some(1));
    assert!(d[0].column.is_some(), "{d:?}");
    let mut p = built();
    p.parameters
        .insert("bad name".into(), Parameter::Bool(true));
    let d = AnimGraphDiagnostic::from(&p.diagnostics()[0]);
    assert_eq!(d.parameter.as_deref(), Some("bad name"));
}

#[test]
fn every_invalid_fixture_still_reports_its_first_error_first() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/anim/m13/invalid");
    let mut seen = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let text = std::fs::read_to_string(entry.unwrap().path()).unwrap();
        let Ok(g) = read_animgraph_shape(&text) else {
            continue; // refused by the migration, before validation
        };
        let strict = read_animgraph(&text).expect_err("an invalid fixture");
        assert_eq!(g.diagnostics().first(), Some(&strict));
        seen += 1;
    }
    assert!(seen >= 8, "{seen} fixtures checked");
}

#[test]
fn rename_rewrites_every_reference_and_renaming_back_restores_the_graph() {
    let original = gate();
    let mut g = original.clone();
    let mut forward = Vec::new();
    let mut back = Vec::new();
    for name in original.nodes.keys() {
        forward.push(json!({"RenameNode": {"name": name, "to": format!("n_{name}")}}));
        back.push(json!({"RenameNode": {"name": format!("n_{name}"), "to": name}}));
    }
    for name in original.parameters.keys() {
        forward.push(json!({"RenameParameter": {"name": name, "to": format!("p_{name}")}}));
        back.push(json!({"RenameParameter": {"name": format!("p_{name}"), "to": name}}));
    }
    for state in ["busy", "calm"] {
        forward.push(json!({"RenameState": {"machine": "n_moves", "state": state, "to": format!("s_{state}")}}));
        back.push(json!({"RenameState": {"machine": "n_moves", "state": format!("s_{state}"), "to": state}}));
    }
    forward.push(json!({"SetPosition": {"node": "n_moves", "state": "s_calm", "at": [1.0, 2.0]}}));
    apply(&mut g, json!(forward));
    assert_eq!(messages(&g), Vec::<String>::new(), "renamed graph is valid");
    let text = write_animgraph(&g).unwrap();
    for name in original.nodes.keys().chain(original.parameters.keys()) {
        let quoted = format!("\"{name}\"");
        assert!(!text.contains(&quoted), "{quoted} left in:\n{text}");
    }
    assert!(
        text.contains("12 / p_mood > 3 && p_energy * 2.0 > 1.0 && p_pick == 1"),
        "{text}"
    );
    assert_eq!(g.root, "n_body");
    assert!(g.layout.contains_key(&state_key("n_moves", "s_calm")));
    back.reverse(); // undo in the opposite order: states before their machine
    apply(&mut g, json!(back));
    g.layout.clear();
    assert_eq!(g, original, "renaming back restores every reference");
}

#[test]
fn renaming_a_parameter_leaves_longer_names_and_literals_alone() {
    let mut g = built();
    apply(
        &mut g,
        json!([
            {"AddParameter": {"name": "speedy", "value": {"Float": 1.0}}},
            {"SetTransition": {"machine": "loco", "index": 0, "transition":
                {"from": "Idle", "to": "Walk", "advance": "Auto",
                 "expression": "speed > 0.5 && speedy<speed||true"}}},
            {"RenameParameter": {"name": "speed", "to": "pace"}},
        ]),
    );
    let AnimNode::StateMachine { transitions, .. } = &g.nodes["loco"] else {
        unreachable!()
    };
    assert_eq!(
        transitions[0].expression.as_deref(),
        Some("pace > 0.5 && speedy<pace||true")
    );
    assert_eq!(messages(&g), Vec::<String>::new());
}

#[test]
fn every_node_edit_kind_works() {
    let mut g = built();
    apply(
        &mut g,
        json!([
            {"AddParameter": {"name": "w0", "value": {"Float": 0.5}}},
            {"AddParameter": {"name": "w1", "value": {"Float": 0.5}}},
            {"AddParameter": {"name": "amt", "value": {"Float": 0.25}}},
            {"AddNode": {"name": "a", "node": clip()}},
            {"AddNode": {"name": "b", "node": clip()}},
            {"AddNode": {"name": "mix", "node": {"BlendN": {"inputs": [], "weights": []}}}},
            {"Connect": {"node": "mix", "pin": "inputs/0", "child": "a"}},
            {"Connect": {"node": "mix", "pin": "inputs/1", "child": "b"}},
            {"SetNode": {"name": "mix", "node": {"BlendN": {"inputs": ["a", "b"], "weights": ["w0", "w1"]}}}},
            {"Connect": {"node": "loco", "pin": "states/Walk", "child": "mix"}},
            {"AddNode": {"name": "run", "node": clip()}},
        ]),
    );
    let text = messages(&g).join("\n");
    assert!(text.contains("\"walk\": is not reachable"), "{text}");
    assert!(text.contains("\"run\": is not reachable"), "{text}");
    apply(
        &mut g,
        json!([
            {"RemoveNode": {"name": "walk"}},
            {"Connect": {"node": "mix", "pin": "inputs/0", "child": null}},
            {"RemoveNode": {"name": "a"}},
            {"Connect": {"node": "mix", "pin": "inputs/1", "child": "run"}},
            {"RemoveParameter": {"name": "w0"}},
            {"SetParameter": {"name": "w1", "value": {"Float": 1.0}}},
            {"SetParameter": {"name": "amt", "value": {"Int": 0}}},
            {"RemoveParameter": {"name": "amt"}},
        ]),
    );
    let expected: AnimNode =
        serde_json::from_value(json!({"BlendN": {"inputs": ["b", "run"], "weights": ["w1", ""]}}))
            .unwrap();
    assert_eq!(
        g.nodes["mix"], expected,
        "unplugging input 0 dropped its weight"
    );
    assert!(!g.nodes.contains_key("walk") && !g.layout.contains_key("walk"));
    assert!(!g.parameters.contains_key("w0") && !g.parameters.contains_key("amt"));
    assert_eq!(g.parameters["w1"], Parameter::Float(1.0));
    assert!(messages(&g).join("\n").contains("unknown parameter \"\""));
    apply(
        &mut g,
        json!([
            {"AddParameter": {"name": "w2", "value": {"Float": 0.0}}},
            {"SetNode": {"name": "mix", "node": {"BlendN": {"inputs": ["b", "run"], "weights": ["w1", "w2"]}}}},
        ]),
    );
    assert_eq!(messages(&g), Vec::<String>::new());
}

#[test]
fn removing_a_node_unplugs_it_everywhere() {
    let mut g = built();
    apply(&mut g, json!([{"RemoveNode": {"name": "idle"}}]));
    let AnimNode::StateMachine { states, .. } = &g.nodes["loco"] else {
        unreachable!()
    };
    assert_eq!(states["Idle"], "", "the state plays nothing now");
    assert!(!g.layout.contains_key("idle"));
    apply(&mut g, json!([{"RemoveNode": {"name": "loco"}}]));
    assert_eq!(g.root, "");
    assert!(
        g.layout.keys().all(|k| !k.starts_with("loco/")),
        "its states' positions went with it: {:?}",
        g.layout
    );
}

#[test]
fn every_state_machine_edit_kind_works() {
    let mut g = built();
    apply(
        &mut g,
        json!([
            {"AddNode": {"name": "run", "node": clip()}},
            {"AddState": {"machine": "loco", "state": "Run", "node": "run", "at": [9.0, 9.0]}},
            {"AddTransition": {"machine": "loco", "transition": transition("Walk", "Run")}},
            {"AddTransition": {"machine": "loco", "transition": transition("Run", "Walk")}},
            {"MoveTransition": {"machine": "loco", "index": 3, "to": 0}},
            {"SetTransition": {"machine": "loco", "index": 1, "transition":
                {"from": "Idle", "to": "Walk", "switch": "AtEnd", "xfade": 0.5, "priority": 2}}},
            {"SetStart": {"machine": "loco", "state": "Walk"}},
            {"RemoveTransition": {"machine": "loco", "index": 2}},
        ]),
    );
    let AnimNode::StateMachine {
        start, transitions, ..
    } = &g.nodes["loco"]
    else {
        unreachable!()
    };
    assert_eq!(start, "Walk");
    let ends: Vec<(&str, &str)> = transitions
        .iter()
        .map(|t| (t.from.as_str(), t.to.as_str()))
        .collect();
    assert_eq!(ends, [("Run", "Walk"), ("Idle", "Walk"), ("Walk", "Run")]);
    assert_eq!(transitions[1].switch, SwitchMode::AtEnd);
    assert_eq!(transitions[1].priority, 2);
    assert_eq!(transitions[0].advance, AdvanceMode::Auto);
    apply(
        &mut g,
        json!([{"RemoveState": {"machine": "loco", "state": "Run"}}]),
    );
    let AnimNode::StateMachine {
        states,
        transitions,
        ..
    } = &g.nodes["loco"]
    else {
        unreachable!()
    };
    assert!(!states.contains_key("Run"));
    assert!(transitions.iter().all(|t| t.from != "Run" && t.to != "Run"));
    assert!(!g.layout.contains_key(&state_key("loco", "Run")));
    // The last state may go, start and all.
    let mut lone = AnimGraph::default();
    apply(
        &mut lone,
        json!([
            {"AddNode": {"name": "m", "node": {"StateMachine": {"states": {}, "start": ""}}}},
            {"AddState": {"machine": "m", "state": "Only"}},
            {"RemoveState": {"machine": "m", "state": "Only"}},
        ]),
    );
    let AnimNode::StateMachine { start, .. } = &lone.nodes["m"] else {
        unreachable!()
    };
    assert_eq!(start, "");
}

#[test]
fn a_transition_node_keeps_an_inputs_settings_when_it_is_replugged() {
    let mut g = AnimGraph::default();
    apply(
        &mut g,
        json!([
            {"AddParameter": {"name": "pick", "value": {"Int": 0}}},
            {"AddNode": {"name": "c1", "node": clip()}},
            {"AddNode": {"name": "c2", "node": clip()}},
            {"AddNode": {"name": "c3", "node": clip()}},
            {"AddNode": {"name": "sel", "node": {"Transition": {"inputs": [], "select": "pick"}}}},
            {"SetRoot": {"name": "sel"}},
            {"Connect": {"node": "sel", "pin": "inputs/0", "child": "c1"}},
            {"Connect": {"node": "sel", "pin": "inputs/1", "child": "c2"}},
        ]),
    );
    let AnimNode::Transition { mut inputs, .. } = g.nodes["sel"].clone() else {
        unreachable!()
    };
    assert!(inputs[0].reset && inputs[0].break_loop_at_end && !inputs[0].auto_advance);
    inputs[0].auto_advance = true;
    inputs[0].reset = false;
    let node = json!({"Transition": {"inputs": inputs, "select": "pick"}});
    apply(
        &mut g,
        json!([
            {"SetNode": {"name": "sel", "node": node}},
            {"Connect": {"node": "sel", "pin": "inputs/0", "child": "c3"}},
            {"Connect": {"node": "sel", "pin": "inputs/1", "child": null}},
            {"RemoveNode": {"name": "c1"}},
            {"RemoveNode": {"name": "c2"}},
        ]),
    );
    let AnimNode::Transition { inputs, .. } = &g.nodes["sel"] else {
        unreachable!()
    };
    assert_eq!(inputs.len(), 1);
    assert_eq!(inputs[0].node, "c3");
    assert!(inputs[0].auto_advance && !inputs[0].reset, "settings kept");
    assert_eq!(messages(&g), Vec::<String>::new());
}

#[test]
fn edits_that_cannot_apply_are_refused_with_pointers_and_change_nothing() {
    let g = built();
    let ok = json!({"SetRoot": {"name": "loco"}});
    let cases = [
        (
            json!({"AddNode": {"name": "idle", "node": clip()}}),
            "/name",
            "already exists",
        ),
        (
            json!({"AddNode": {"name": "a b", "node": clip()}}),
            "/name",
            "letters, digits",
        ),
        (
            json!({"RenameNode": {"name": "idle", "to": "walk"}}),
            "/to",
            "already exists",
        ),
        (
            json!({"RenameNode": {"name": "ghost", "to": "x"}}),
            "/name",
            "no node \"ghost\"",
        ),
        (json!({"SetRoot": {"name": "ghost"}}), "/name", "no node"),
        (
            json!({"SetNode": {"name": "ghost", "node": clip()}}),
            "/name",
            "no node",
        ),
        (
            json!({"Connect": {"node": "loco", "pin": "states/Walk", "child": "loco"}}),
            "/child",
            "loop",
        ),
        (
            json!({"Connect": {"node": "loco", "pin": "states/Walk", "child": "idle"}}),
            "/child",
            "already played by \"loco\"",
        ),
        (
            json!({"Connect": {"node": "loco", "pin": "states/Run", "child": "idle"}}),
            "/pin",
            "no pin \"states/Run\"",
        ),
        (
            json!({"Connect": {"node": "idle", "pin": "a", "child": "walk"}}),
            "/pin",
            "Clip has no pin",
        ),
        (
            json!({"Connect": {"node": "loco", "pin": "states/Walk", "child": "ghost"}}),
            "/child",
            "no node",
        ),
        (
            json!({"AddParameter": {"name": "moving", "value": "Trigger"}}),
            "/name",
            "already exists",
        ),
        (
            json!({"SetParameter": {"name": "ghost", "value": "Trigger"}}),
            "/name",
            "no parameter",
        ),
        (
            json!({"RenameParameter": {"name": "moving", "to": "speed"}}),
            "/to",
            "already exists",
        ),
        (
            json!({"RemoveParameter": {"name": "moving"}}),
            "/name",
            "read by node \"loco\"",
        ),
        (
            json!({"AddState": {"machine": "idle", "state": "X"}}),
            "/machine",
            "not a StateMachine",
        ),
        (
            json!({"AddState": {"machine": "loco", "state": "Idle"}}),
            "/state",
            "already exists",
        ),
        (
            json!({"AddState": {"machine": "loco", "state": "X", "node": "walk"}}),
            "/node",
            "already played",
        ),
        (
            json!({"RemoveState": {"machine": "loco", "state": "Idle"}}),
            "/state",
            "start state",
        ),
        (
            json!({"RenameState": {"machine": "loco", "state": "Idle", "to": "Walk"}}),
            "/to",
            "already exists",
        ),
        (
            json!({"SetStart": {"machine": "loco", "state": "Run"}}),
            "/state",
            "no state \"Run\"",
        ),
        (
            json!({"AddTransition": {"machine": "loco", "transition": transition("Idle", "Idle")}}),
            "/transition/to",
            "not itself",
        ),
        (
            json!({"AddTransition": {"machine": "loco", "transition": transition("Run", "Idle")}}),
            "/transition/from",
            "no state",
        ),
        (
            json!({"SetTransition": {"machine": "loco", "index": 2, "transition": transition("Idle", "Walk")}}),
            "/index",
            "no transition 2",
        ),
        (
            json!({"RemoveTransition": {"machine": "loco", "index": 7}}),
            "/index",
            "no transition 7",
        ),
        (
            json!({"MoveTransition": {"machine": "loco", "index": 0, "to": 2}}),
            "/to",
            "no transition 2",
        ),
        (
            json!({"SetPosition": {"node": "ghost", "at": [0.0, 0.0]}}),
            "/node",
            "no node",
        ),
        (
            json!({"SetPosition": {"node": "loco", "state": "Run", "at": [0.0, 0.0]}}),
            "/state",
            "no state",
        ),
        (
            json!({"SetPosition": {"node": "idle", "state": "Run", "at": [0.0, 0.0]}}),
            "/node",
            "not a StateMachine",
        ),
    ];
    for (edit, pointer, says) in cases {
        let (i, e) = refused(&g, json!([ok, edit]));
        assert_eq!((i, e.pointer.as_str()), (1, pointer), "{edit}: {e:?}");
        assert!(
            e.message.contains(says),
            "{edit}: {:?} lacks {says:?}",
            e.message
        );
    }
    // Non-finite numbers can't be JSON; build the edits directly.
    for edit in [
        AnimGraphEdit::SetPosition {
            node: "idle".into(),
            state: None,
            at: (f32::NAN, 0.0),
        },
        AnimGraphEdit::AddParameter {
            name: "x".into(),
            value: Parameter::Float(f32::INFINITY),
        },
    ] {
        let mut h = g.clone();
        let (_, e) = apply_graph_edits(&mut h, &[edit]).unwrap_err();
        assert!(["/at", "/value"].contains(&e.pointer.as_str()), "{e:?}");
        assert_eq!(h, g);
    }
}

#[test]
fn connecting_where_a_child_already_is_or_unplugging_twice_is_harmless() {
    let mut g = built();
    let before = g.clone();
    apply(
        &mut g,
        json!([
            {"Connect": {"node": "loco", "pin": "states/Walk", "child": "walk"}},
            {"RenameNode": {"name": "walk", "to": "walk"}},
            {"RenameState": {"machine": "loco", "state": "Walk", "to": "Walk"}},
            {"RenameParameter": {"name": "speed", "to": "speed"}},
        ]),
    );
    assert_eq!(g, before);
    let state: StateTransition = serde_json::from_value(transition("Idle", "Walk")).unwrap();
    assert_eq!(state.priority, 1, "a transition's defaults fill in");
}

#[test]
fn a_large_edit_list_applies_quickly() {
    // A 400-node TimeScale chain, built and wired in one list.
    let n = 400;
    let mut list = vec![
        json!({"AddParameter": {"name": "s", "value": {"Float": 1.0}}}),
        json!({"AddNode": {"name": "leaf", "node": clip()}}),
    ];
    for i in 0..n {
        list.push(json!({"AddNode": {"name": format!("t{i}"),
            "node": {"TimeScale": {"input": "", "scale": "s"}}, "at": [i as f32, 0.0]}}));
    }
    for i in 0..n {
        let child = if i + 1 == n {
            "leaf".to_owned()
        } else {
            format!("t{}", i + 1)
        };
        list.push(json!({"Connect": {"node": format!("t{i}"), "pin": "input", "child": child}}));
    }
    list.push(json!({"SetRoot": {"name": "t0"}}));
    let list = edits(json!(list));
    let mut g = AnimGraph::default();
    let started = Instant::now();
    apply_graph_edits(&mut g, &list).unwrap();
    let problems = g.diagnostics();
    let took = started.elapsed();
    assert!(problems.is_empty(), "{problems:?}");
    let budget = if cfg!(debug_assertions) { 2.0 } else { 0.25 };
    assert!(
        took.as_secs_f64() < budget,
        "{} edits took {took:?}",
        list.len()
    );
}
