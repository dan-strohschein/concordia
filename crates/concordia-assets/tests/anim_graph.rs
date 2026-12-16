//! `.animgraph.ron` (M2 2.4.3): canonical text, validation naming the node, and import through the
//! asset database.

mod common;

use std::path::Path;

use common::Project;
use concordia_assets::{
    ANIMGRAPH_VERSION, AdvanceMode, AnimGraph, AnimGraphError, AnimGraphImporter, AnimNode,
    AssetKind, AssetRef, CurvePoint, FadeCurve, Importer, Parameter, StateTransition, SwitchMode,
    TransitionInput, read_animgraph, write_animgraph,
};

const FILE: &str = "018bcfe5-6800-7000-a424-6c55076b137f";

fn clip(name: &str) -> AnimNode {
    AnimNode::Clip {
        clip: format!("asset:{FILE}#clip/{name}").parse().unwrap(),
        looping: true,
        start_position: 0.0,
    }
}

/// A graph using every node kind and parameter type.
fn character() -> AnimGraph {
    let mut g = AnimGraph {
        root: "moves".into(),
        ..AnimGraph::default()
    };
    for (name, p) in [
        ("speed", Parameter::Float(0.0)),
        ("rate", Parameter::Float(1.0)),
        ("w_left", Parameter::Float(1.0)),
        ("w_right", Parameter::Float(0.0)),
        ("stance", Parameter::Int(0)),
        ("grounded", Parameter::Bool(true)),
        ("attack", Parameter::Trigger),
    ] {
        g.parameters.insert(name.into(), p);
    }
    for (name, node) in [
        ("idle", clip("Idle")),
        ("walk", clip("Walk")),
        ("strafe_l", clip("StrafeL")),
        ("strafe_r", clip("StrafeR")),
        ("crouch", clip("Crouch")),
        (
            "swing",
            AnimNode::Clip {
                clip: format!("asset:{FILE}#clip/Swing").parse().unwrap(),
                looping: false,
                start_position: 0.0,
            },
        ),
        ("fall", clip("Fall")),
        (
            "gait",
            AnimNode::Blend2 {
                a: "idle".into(),
                b: "walk".into(),
                amount: "speed".into(),
                filter: vec![],
            },
        ),
        (
            "strafe",
            AnimNode::BlendN {
                inputs: vec!["strafe_l".into(), "strafe_r".into()],
                weights: vec!["w_left".into(), "w_right".into()],
            },
        ),
        (
            "stances",
            AnimNode::Transition {
                inputs: vec![
                    TransitionInput {
                        node: "gait".into(),
                        reset: false,
                        break_loop_at_end: false,
                        auto_advance: false,
                    },
                    TransitionInput {
                        node: "strafe".into(),
                        reset: true,
                        break_loop_at_end: false,
                        auto_advance: false,
                    },
                    TransitionInput {
                        node: "crouch".into(),
                        reset: true,
                        break_loop_at_end: false,
                        auto_advance: false,
                    },
                ],
                select: "stance".into(),
                xfade: 0.2,
                curve: FadeCurve::Smooth,
                allow_transition_to_self: false,
                request: None,
            },
        ),
        (
            "paced",
            AnimNode::TimeScale {
                input: "stances".into(),
                scale: "rate".into(),
            },
        ),
        (
            "ground",
            AnimNode::OneShot {
                base: "paced".into(),
                shot: "swing".into(),
                request: "attack".into(),
                fade_in: 0.1,
                fade_out: 0.25,
                fade_in_curve: FadeCurve::Linear,
                fade_out_curve: FadeCurve::Linear,
                break_loop_at_end: false,
                filter: vec!["Spine".into(), "Arm.R".into()],
                abort: None,
                fade_out_request: None,
                abort_on_reset: false,
                autorestart: false,
                autorestart_delay: 1.0,
                autorestart_random_delay: 0.0,
                mix: concordia_assets::MixMode::Blend,
                reference: None,
            },
        ),
        (
            "moves",
            AnimNode::StateMachine {
                states: [("ground", "ground"), ("air", "fall")]
                    .into_iter()
                    .map(|(s, n)| (s.to_owned(), n.to_owned()))
                    .collect(),
                start: "ground".into(),
                transitions: vec![
                    StateTransition {
                        from: "ground".into(),
                        to: "air".into(),
                        switch: SwitchMode::Immediate,
                        advance: AdvanceMode::Auto,
                        condition: None,
                        expression: None,
                        xfade: 0.15,
                        curve: FadeCurve::Linear,
                        reset: true,
                        priority: 1,
                        break_loop_at_end: false,
                        trigger_time: None,
                    },
                    StateTransition {
                        from: "air".into(),
                        to: "ground".into(),
                        switch: SwitchMode::AtEnd,
                        advance: AdvanceMode::Auto,
                        condition: Some("grounded".into()),
                        expression: None,
                        xfade: 0.1,
                        curve: FadeCurve::Smooth,
                        reset: false,
                        priority: 2,
                        break_loop_at_end: false,
                        trigger_time: None,
                    },
                ],
                max_transitions_per_tick: 3,
            },
        ),
    ] {
        g.nodes.insert(name.into(), node);
    }
    g
}

#[test]
fn animgraph_roundtrips_canonical() {
    let graph = character();
    graph.validate().unwrap();
    let text = write_animgraph(&graph).unwrap();
    insta::assert_snapshot!("character_canonical", text);
    assert_eq!(read_animgraph(&text).unwrap(), graph, "text → graph → text");
    assert_eq!(
        write_animgraph(&read_animgraph(&text).unwrap()).unwrap(),
        text,
        "canonical text is a fixed point"
    );
}

#[test]
fn omitted_fields_take_their_defaults() {
    let text = format!(
        r#"(
            parameters: {{"go": Bool(false)}},
            nodes: {{
                "a": Clip(clip: "asset:{FILE}#clip/A"),
                "b": Clip(clip: "asset:{FILE}#clip/B", looping: false),
                "m": StateMachine(
                    states: {{"one": "a", "two": "b"}},
                    start: "one",
                    transitions: [(from: "one", to: "two", condition: Some("go"))],
                ),
            }},
            root: "m",
        )"#
    );
    let graph = read_animgraph(&text).unwrap();
    assert_eq!(
        graph.node("a"),
        Some(&AnimNode::Clip {
            clip: format!("asset:{FILE}#clip/A").parse().unwrap(),
            looping: true,
            start_position: 0.0,
        })
    );
    let Some(AnimNode::StateMachine { transitions, .. }) = graph.node("m") else {
        panic!("a state machine");
    };
    assert_eq!(
        transitions[0],
        StateTransition {
            from: "one".into(),
            to: "two".into(),
            switch: SwitchMode::Immediate,
            advance: AdvanceMode::Enabled,
            condition: Some("go".into()),
            expression: None,
            xfade: 0.0,
            curve: FadeCurve::Linear,
            reset: true,
            priority: 1,
            break_loop_at_end: true,
            trigger_time: None,
        },
        "the transition defaults (a migrated v1 transition breaks loops at their end)"
    );
    let clips: Vec<String> = graph.clips().iter().map(|r| r.to_string()).collect();
    assert_eq!(
        clips,
        [
            format!("asset:{FILE}#clip/A"),
            format!("asset:{FILE}#clip/B")
        ]
    );
}

/// `character()` changed by `edit`, validated.
fn invalid(edit: impl FnOnce(&mut AnimGraph)) -> AnimGraphError {
    let mut g = character();
    edit(&mut g);
    g.validate().expect_err("the edit makes the graph invalid")
}

fn node_mut<'a>(g: &'a mut AnimGraph, name: &str) -> &'a mut AnimNode {
    g.nodes.get_mut(name).unwrap()
}

fn transitions(g: &mut AnimGraph) -> &mut Vec<StateTransition> {
    match node_mut(g, "moves") {
        AnimNode::StateMachine { transitions, .. } => transitions,
        _ => unreachable!(),
    }
}

#[track_caller]
fn names(e: &AnimGraphError, node: &str, words: &[&str]) {
    assert_eq!(e.node(), Some(node), "{e}");
    let text = e.to_string();
    for w in words {
        assert!(text.contains(w), "{text:?} should mention {w:?}");
    }
}

#[test]
fn graph_validation_names_the_node() {
    let e = invalid(|g| g.root = "nope".into());
    assert!(matches!(e, AnimGraphError::MissingRoot { .. }), "{e}");

    let e = invalid(|g| {
        let n = g.nodes.remove("fall").unwrap();
        g.nodes.insert("fa ll".into(), n);
    });
    names(&e, "fa ll", &["letters"]);

    let e = invalid(|g| {
        if let AnimNode::Blend2 { b, .. } = node_mut(g, "gait") {
            *b = "ghost".into();
        }
    });
    names(&e, "gait", &["ghost"]);

    let e = invalid(|g| {
        if let AnimNode::Blend2 { amount, .. } = node_mut(g, "gait") {
            *amount = "nope".into();
        }
    });
    names(&e, "gait", &["nope", "unknown parameter"]);

    let e = invalid(|g| {
        if let AnimNode::Blend2 { amount, .. } = node_mut(g, "gait") {
            *amount = "grounded".into();
        }
    });
    names(&e, "gait", &["grounded", "Float"]);

    let e = invalid(|g| {
        if let AnimNode::OneShot { request, .. } = node_mut(g, "ground") {
            *request = "speed".into();
        }
    });
    names(&e, "ground", &["speed", "Trigger"]);

    let e = invalid(|g| {
        if let AnimNode::Transition { select, .. } = node_mut(g, "stances") {
            *select = "speed".into();
        }
    });
    names(&e, "stances", &["speed", "Int"]);

    let e = invalid(|g| transitions(g)[1].condition = Some("speed".into()));
    names(&e, "moves", &["speed", "Bool or Trigger"]);

    let e = invalid(|g| {
        if let AnimNode::TimeScale { input, .. } = node_mut(g, "paced") {
            *input = "ground".into();
        }
    });
    let AnimGraphError::Cycle { path } = &e else {
        panic!("a cycle: {e}");
    };
    assert_eq!(path.first(), path.last(), "{e}");
    assert!(path.contains(&"paced".to_owned()), "{e}");

    let e = invalid(|g| {
        g.nodes.insert("orphan".into(), clip("Idle"));
    });
    names(&e, "orphan", &["not reachable"]);

    let e = invalid(|g| {
        if let AnimNode::Transition { inputs, .. } = node_mut(g, "stances") {
            inputs[2].node = "idle".into();
        }
        g.nodes.remove("crouch");
    });
    names(&e, "idle", &["gait", "stances"]);
}

#[test]
fn state_machine_validation_names_the_machine() {
    let e = invalid(|g| {
        if let AnimNode::StateMachine { start, .. } = node_mut(g, "moves") {
            *start = "nowhere".into();
        }
    });
    names(&e, "moves", &["nowhere", "start"]);

    let e = invalid(|g| transitions(g)[0].to = "nowhere".into());
    names(&e, "moves", &["nowhere"]);

    let e = invalid(|g| transitions(g)[0].to = "ground".into());
    names(&e, "moves", &["itself"]);

    let e = invalid(|g| transitions(g)[0].advance = AdvanceMode::Disabled);
    names(&e, "moves", &["air", "not reachable"]);

    let e = invalid(|g| {
        if let AnimNode::StateMachine { states, .. } = node_mut(g, "moves") {
            states.insert("air".into(), "ghost".into());
        }
        g.nodes.remove("fall");
    });
    names(&e, "moves", &["ghost"]);

    let e = invalid(|g| transitions(g)[0].xfade = -1.0);
    names(&e, "moves", &["xfade"]);
}

#[test]
fn bad_weights_and_values_are_errors() {
    let e = invalid(|g| {
        g.parameters.insert("speed".into(), Parameter::Float(1.5));
    });
    names(&e, "gait", &["speed", "0..=1"]);

    let e = invalid(|g| {
        g.parameters
            .insert("w_right".into(), Parameter::Float(-1.0));
    });
    names(&e, "strafe", &["w_right", "negative"]);

    let e = invalid(|g| {
        if let AnimNode::BlendN { weights, .. } = node_mut(g, "strafe") {
            weights.pop();
        }
    });
    names(&e, "strafe", &["2 inputs", "1 weights"]);

    let e = invalid(|g| {
        g.parameters.insert("stance".into(), Parameter::Int(3));
    });
    names(&e, "stances", &["stance", "3 inputs"]);

    let e = invalid(|g| {
        if let AnimNode::OneShot { fade_out, .. } = node_mut(g, "ground") {
            *fade_out = f32::NAN;
        }
    });
    names(&e, "ground", &["fade_out"]);

    let e = invalid(|g| {
        g.parameters
            .insert("rate".into(), Parameter::Float(f32::INFINITY));
    });
    assert!(
        matches!(&e, AnimGraphError::Parameter { parameter, .. } if parameter == "rate"),
        "{e}"
    );

    let e = invalid(|g| {
        g.parameters.insert("bad name".into(), Parameter::Trigger);
    });
    assert!(e.to_string().contains("bad name"), "{e}");
}

#[test]
fn animgraph_imports_through_the_asset_db() {
    let mut p = Project::new();
    std::fs::create_dir_all(p.path("anim")).unwrap();
    let text = write_animgraph(&character()).unwrap();
    std::fs::write(p.path("anim/hero.animgraph.ron"), &text).unwrap();
    let path = Path::new("anim/hero.animgraph.ron");
    assert_eq!(p.db.importer_name(path), Some("animgraph"));
    let report = p.db.import(path).unwrap();
    let reference: AssetRef = format!("asset:{}", report.id).parse().unwrap();
    let graph: AnimGraph = p.db.load(&reference, AssetKind::AnimGraph).unwrap();
    assert_eq!(graph, character());
    let again = p.db.import(path).unwrap();
    assert_eq!(again.id, report.id, "the sidecar keeps the id");
    assert!(again.cached);

    let broken = text.replace("start: \"ground\"", "start: \"ghost\"");
    assert_ne!(broken, text, "the edit applies");
    std::fs::write(p.path("anim/broken.animgraph.ron"), broken).unwrap();
    let e =
        p.db.import(Path::new("anim/broken.animgraph.ron"))
            .unwrap_err()
            .to_string();
    assert!(e.contains("moves") && e.contains("ghost"), "{e}");
}

#[test]
fn animgraph_is_registered_for_schema_get() {
    let mut registry = concordia_reflect::TypeRegistry::new();
    concordia_scene::builtin::register(&mut registry).unwrap();
    concordia_assets::register_types(&mut registry).unwrap();
    assert!(registry.get_by_name("AnimGraph").is_some());
}

/// A version 1 file (no `version`): two one-shots (one with a curve), a transition node and a
/// machine with an `AtEnd` and an `Immediate` transition.
fn v1_text() -> String {
    format!(
        r#"(
            parameters: {{"go": Bool(false), "pick": Int(0), "fire": Trigger}},
            nodes: {{
                "a": Clip(clip: "asset:{FILE}#clip/A"),
                "b": Clip(clip: "asset:{FILE}#clip/B"),
                "c": Clip(clip: "asset:{FILE}#clip/C"),
                "d": Clip(clip: "asset:{FILE}#clip/D", looping: false),
                "e": Clip(clip: "asset:{FILE}#clip/E"),
                "pick": Transition(
                    inputs: [(node: "b"), (node: "c", reset: false)],
                    select: "pick",
                    xfade: 0.2,
                    curve: Smooth,
                ),
                "m": StateMachine(
                    states: {{"one": "a", "two": "pick"}},
                    start: "one",
                    transitions: [
                        (from: "one", to: "two", switch: AtEnd, advance: Auto),
                        (from: "two", to: "one", condition: Some("go")),
                    ],
                ),
                "shot": OneShot(base: "m", shot: "d", request: "fire", fade_in: 0.1, curve: Smooth),
                "shot2": OneShot(base: "shot", shot: "e", request: "fire"),
            }},
            root: "shot2",
        )"#
    )
}

fn one_shot(g: &AnimGraph, name: &str) -> (FadeCurve, FadeCurve, bool) {
    match g.node(name) {
        Some(AnimNode::OneShot {
            fade_in_curve,
            fade_out_curve,
            break_loop_at_end,
            ..
        }) => (
            fade_in_curve.clone(),
            fade_out_curve.clone(),
            *break_loop_at_end,
        ),
        other => panic!("{name} is a one-shot: {other:?}"),
    }
}

fn breaks(g: &AnimGraph) -> (Vec<bool>, Vec<bool>) {
    let Some(AnimNode::Transition { inputs, .. }) = g.node("pick") else {
        panic!("a transition node");
    };
    let Some(AnimNode::StateMachine { transitions, .. }) = g.node("m") else {
        panic!("a state machine");
    };
    (
        inputs.iter().map(|i| i.break_loop_at_end).collect(),
        transitions.iter().map(|t| t.break_loop_at_end).collect(),
    )
}

#[test]
fn v1_files_migrate_with_break_loop_at_end_true() {
    assert_eq!(ANIMGRAPH_VERSION, 2);
    assert_eq!(
        AnimGraphImporter.version(),
        5,
        "v2, the one-shot reference (M5 5.5), the layout (M20 20.10) and clips' start position \
         (M21 21.25) re-import cached graphs"
    );

    let graph = read_animgraph(&v1_text()).unwrap();
    assert_eq!(graph.version, 2, "migrated in memory");
    assert_eq!(
        one_shot(&graph, "shot"),
        (FadeCurve::Smooth, FadeCurve::Smooth, true),
        "v1's curve becomes both fade curves; a v1 shot ends at its loop's end"
    );
    assert_eq!(
        one_shot(&graph, "shot2"),
        (FadeCurve::Linear, FadeCurve::Linear, true)
    );
    assert_eq!(
        breaks(&graph),
        (vec![true, true], vec![true, true]),
        "every transition input and state transition"
    );

    let text = write_animgraph(&graph).unwrap();
    assert!(text.contains("version: 2,"), "{text}");
    assert_eq!(read_animgraph(&text).unwrap(), graph, "v2 text reads back");

    // The same graph as version 2 text takes the defaults, Unreal's (author 2026-12-03): a loop
    // ends at each wrap. `false` (Godot's default) must be written.
    let v2 = v1_text()
        .replacen("(\n", "(\n            version: 2,\n", 1)
        .replace("fade_in: 0.1, curve: Smooth", "fade_in: 0.1");
    let graph = read_animgraph(&v2).unwrap();
    assert_eq!(
        one_shot(&graph, "shot"),
        (FadeCurve::Linear, FadeCurve::Linear, true)
    );
    assert_eq!(breaks(&graph), (vec![true, true], vec![true, true]));
    let godot = read_animgraph(&v2.replace(
        r#"(node: "c", reset: false)"#,
        r#"(node: "c", reset: false, break_loop_at_end: false)"#,
    ))
    .unwrap();
    assert_eq!(
        breaks(&godot).0,
        vec![true, false],
        "false is kept when written"
    );

    let e = read_animgraph(&v1_text().replace("curve: Smooth),", "fade_in_curve: Smooth),"))
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("fade_in_curve") && e.contains("version: 2"),
        "{e}"
    );
    // Version 2 fields on transition inputs and state transitions are refused too, naming the node.
    for (from, to, node) in [
        (
            r#"(node: "c", reset: false)"#,
            r#"(node: "c", reset: false, break_loop_at_end: true)"#,
            "pick",
        ),
        (
            "switch: AtEnd, advance: Auto)",
            "switch: AtEnd, advance: Auto, break_loop_at_end: false)",
            "m",
        ),
    ] {
        let text = v1_text().replace(from, to);
        assert_ne!(text, v1_text(), "the edit applies");
        let e = read_animgraph(&text).unwrap_err();
        assert_eq!(e.node(), Some(node), "{e}");
        assert!(
            e.to_string().contains("break_loop_at_end") && e.to_string().contains("version: 2"),
            "{e}"
        );
    }
    let e = read_animgraph(&v2.replace("fade_in: 0.1", "fade_in: 0.1, curve: Smooth"))
        .unwrap_err()
        .to_string();
    assert!(e.contains("curve"), "a v2 one-shot has no `curve`: {e}");
    for version in [0, 3] {
        let e = read_animgraph(&v2.replace("version: 2", &format!("version: {version}")))
            .unwrap_err()
            .to_string();
        assert!(e.contains(&format!("version {version}")), "{e}");
    }
}

/// Three points, the middle one with unequal tangents.
fn points() -> Vec<CurvePoint> {
    vec![
        CurvePoint {
            x: 0.0,
            y: 0.0,
            left: 0.0,
            right: 0.5,
        },
        CurvePoint {
            x: 0.3,
            y: 0.6,
            left: 2.0,
            right: 1.0,
        },
        CurvePoint {
            x: 1.0,
            y: 1.0,
            left: 0.0,
            right: 0.0,
        },
    ]
}

fn one_shot_mut(g: &mut AnimGraph) -> (&mut FadeCurve, &mut FadeCurve) {
    match node_mut(g, "ground") {
        AnimNode::OneShot {
            fade_in_curve,
            fade_out_curve,
            ..
        } => (fade_in_curve, fade_out_curve),
        _ => unreachable!(),
    }
}

#[test]
fn bad_curves_are_errors_naming_the_node() {
    let e = invalid(|g| *one_shot_mut(g).0 = FadeCurve::Curve(vec![]));
    names(&e, "ground", &["fade_in_curve", "at least one point"]);

    let e = invalid(|g| {
        let mut p = points();
        p[2].x = 1.5;
        *one_shot_mut(g).1 = FadeCurve::Curve(p);
    });
    names(&e, "ground", &["fade_out_curve", "point 2", "0..=1"]);

    let e = invalid(|g| {
        let mut p = points();
        p[0].x = -0.1;
        *one_shot_mut(g).1 = FadeCurve::Curve(p);
    });
    names(&e, "ground", &["fade_out_curve", "point 0", "0..=1"]);

    let e = invalid(|g| {
        if let AnimNode::Transition { curve, .. } = node_mut(g, "stances") {
            let mut p = points();
            p[1].x = 0.0;
            *curve = FadeCurve::Curve(p);
        }
    });
    names(&e, "stances", &["curve", "point 1", "increasing"]);

    let e = invalid(|g| {
        let mut p = points();
        p[1].left = f32::NAN;
        transitions(g)[1].curve = FadeCurve::Curve(p);
    });
    names(&e, "moves", &["transition 1", "curve", "point 1", "finite"]);
    assert!(
        matches!(&e, AnimGraphError::Transition { node, index: 1, .. } if node == "moves"),
        "state transition errors carry their index (G10): {e:?}"
    );

    let e = invalid(|g| transitions(g)[0].xfade = -1.0);
    assert!(
        matches!(&e, AnimGraphError::Transition { index: 0, .. }),
        "{e:?}"
    );
    let e = invalid(|g| transitions(g)[1].from = "nowhere".into());
    assert!(
        matches!(&e, AnimGraphError::Transition { index: 1, .. }),
        "{e:?}"
    );

    // A good curve, as text: the tangents default to flat.
    let text = write_animgraph(&character()).unwrap().replace(
        "fade_in_curve: Linear",
        "fade_in_curve: Curve([(x: 0.0, y: 0.0, right: 0.5), (x: 1.0, y: 1.0)])",
    );
    let mut graph = read_animgraph(&text).unwrap();
    assert_eq!(
        one_shot_mut(&mut graph).0,
        &FadeCurve::Curve(vec![
            CurvePoint {
                x: 0.0,
                y: 0.0,
                left: 0.0,
                right: 0.5
            },
            CurvePoint {
                x: 1.0,
                y: 1.0,
                left: 0.0,
                right: 0.0
            },
        ])
    );
}

#[test]
fn animgraph_v2_roundtrips_canonical() {
    let mut graph = character();
    let (fade_in, fade_out) = one_shot_mut(&mut graph);
    *fade_in = FadeCurve::Curve(points());
    *fade_out = FadeCurve::Smooth;
    if let AnimNode::OneShot {
        break_loop_at_end, ..
    } = node_mut(&mut graph, "ground")
    {
        *break_loop_at_end = true;
    }
    if let AnimNode::Transition {
        inputs,
        curve,
        allow_transition_to_self,
        request,
        ..
    } = node_mut(&mut graph, "stances")
    {
        inputs[0].break_loop_at_end = true;
        inputs[1].auto_advance = true;
        *curve = FadeCurve::Curve(points()[1..].to_vec());
        *allow_transition_to_self = true;
        *request = Some("attack".into());
    }
    transitions(&mut graph)[1].break_loop_at_end = true;
    transitions(&mut graph)[1].curve = FadeCurve::Curve(points());
    graph.validate().unwrap();
    let text = write_animgraph(&graph).unwrap();
    insta::assert_snapshot!("character_v2_canonical", text);
    assert_eq!(read_animgraph(&text).unwrap(), graph, "text → graph → text");
    assert_eq!(
        write_animgraph(&read_animgraph(&text).unwrap()).unwrap(),
        text,
        "canonical text is a fixed point"
    );
}

#[test]
fn graphs_in_memory_must_be_version_2() {
    for version in [0, 1, 3] {
        let mut graph = character();
        graph.version = version;
        let e = graph.validate().unwrap_err();
        assert!(
            matches!(&e, AnimGraphError::Parse(m) if m.contains(&format!("not {version}"))),
            "{e}"
        );
        assert!(
            write_animgraph(&graph).is_err(),
            "version {version} is never written"
        );
    }
}

#[test]
fn trigger_time_errors_name_the_node_and_transition() {
    // ADR-0282 point 6: `trigger_time` is finite seconds, and only `AtEnd` transitions have one.
    let e = invalid(|g| transitions(g)[1].trigger_time = Some(f32::NAN));
    names(&e, "moves", &["transition 1", "trigger_time", "finite"]);
    assert!(
        matches!(&e, AnimGraphError::Transition { node, index: 1, .. } if node == "moves"),
        "{e:?}"
    );
    let e = invalid(|g| transitions(g)[0].trigger_time = Some(0.2));
    names(&e, "moves", &["transition 0", "trigger_time", "AtEnd"]);

    // A negative time is valid and means the cross-fade.
    let mut graph = character();
    transitions(&mut graph)[1].trigger_time = Some(-1.0);
    graph.validate().unwrap();
    assert_eq!(transitions(&mut graph)[1].trigger_seconds(), 0.1);
    transitions(&mut graph)[1].trigger_time = Some(0.05);
    assert_eq!(transitions(&mut graph)[1].trigger_seconds(), 0.05);
    transitions(&mut graph)[1].trigger_time = None;
    assert_eq!(transitions(&mut graph)[1].trigger_seconds(), 0.1);

    // Version 1 text can't use it.
    let v1 = v1_text().replace(
        "switch: AtEnd, advance: Auto)",
        "switch: AtEnd, advance: Auto, trigger_time: Some(0.1))",
    );
    assert_ne!(v1, v1_text(), "the edit applies");
    let e = read_animgraph(&v1).unwrap_err();
    assert_eq!(e.node(), Some("m"), "{e}");
    assert!(
        e.to_string().contains("trigger_time") && e.to_string().contains("version: 2"),
        "{e}"
    );
}

#[test]
fn every_fade_shape_round_trips() {
    // ADR-0282 point 4: Unreal's `EAlphaBlendOption` shapes; `Smooth` stays beside `HermiteCubic`.
    for shape in [
        FadeCurve::Smooth,
        FadeCurve::HermiteCubic,
        FadeCurve::Cubic,
        FadeCurve::Sinusoidal,
        FadeCurve::QuadraticInOut,
        FadeCurve::CubicInOut,
        FadeCurve::QuarticInOut,
        FadeCurve::QuinticInOut,
        FadeCurve::CircularIn,
        FadeCurve::CircularOut,
        FadeCurve::CircularInOut,
        FadeCurve::ExpIn,
        FadeCurve::ExpOut,
        FadeCurve::ExpInOut,
    ] {
        let mut graph = character();
        transitions(&mut graph)[1].curve = shape.clone();
        let text = write_animgraph(&graph).unwrap();
        assert!(text.contains(&format!("curve: {shape:?}")), "{text}");
        assert_eq!(read_animgraph(&text).unwrap(), graph, "{shape:?}");
    }
}

fn stances_mut(g: &mut AnimGraph) -> (&mut Vec<TransitionInput>, &mut bool, &mut Option<String>) {
    match node_mut(g, "stances") {
        AnimNode::Transition {
            inputs,
            allow_transition_to_self,
            request,
            ..
        } => (inputs, allow_transition_to_self, request),
        _ => unreachable!(),
    }
}

#[test]
fn transition_extras_are_validated_naming_the_node_and_input() {
    // Auto-advance and transition to self are valid together, with or without the request.
    let mut g = character();
    let (inputs, allow, request) = stances_mut(&mut g);
    inputs[1].auto_advance = true;
    *allow = true;
    *request = Some("attack".into());
    g.validate().unwrap();

    let e = invalid(|g| *stances_mut(g).2 = Some("nope".into()));
    names(&e, "stances", &["request", "nope", "unknown parameter"]);
    let e = invalid(|g| *stances_mut(g).2 = Some("stance".into()));
    names(&e, "stances", &["request", "stance", "Trigger"]);

    // Input errors carry the input's index.
    let e = invalid(|g| stances_mut(g).0[1].node = "ghost".into());
    names(&e, "stances", &["input 1", "ghost"]);
    assert!(
        matches!(&e, AnimGraphError::Input { node, index: 1, .. } if node == "stances"),
        "{e:?}"
    );
    let e = invalid(|g| stances_mut(g).0[2].node = "gait".into());
    names(&e, "stances", &["input 2", "gait", "input 0"]);
    assert!(
        matches!(&e, AnimGraphError::Input { index: 2, .. }),
        "{e:?}"
    );

    // Version 1 has none of them.
    for (from, to) in [
        (
            r#"(node: "c", reset: false)"#,
            r#"(node: "c", reset: false, auto_advance: true)"#,
        ),
        (
            "curve: Smooth,\n",
            "curve: Smooth, allow_transition_to_self: true,\n",
        ),
        (
            "curve: Smooth,\n",
            "curve: Smooth, request: Some(\"fire\"),\n",
        ),
    ] {
        let text = v1_text().replace(from, to);
        assert_ne!(text, v1_text(), "the edit applies");
        let e = read_animgraph(&text).unwrap_err();
        assert_eq!(e.node(), Some("pick"), "{e}");
        assert!(e.to_string().contains("version: 2"), "{e}");
    }
}

#[test]
fn max_transitions_per_tick_must_be_at_least_one() {
    let e = invalid(|g| {
        if let AnimNode::StateMachine {
            max_transitions_per_tick,
            ..
        } = node_mut(g, "moves")
        {
            *max_transitions_per_tick = 0;
        }
    });
    names(&e, "moves", &["max_transitions_per_tick", "at least 1"]);
}
