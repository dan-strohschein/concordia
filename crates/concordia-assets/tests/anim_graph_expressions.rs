//! Advance expressions on state machine transitions (M13 13.5b, ADR-0280): import errors name the
//! machine, the transition and the column, and the field round-trips through canonical text.

use concordia_assets::{AnimGraph, AnimGraphError, AnimNode, read_animgraph, write_animgraph};

const FILE: &str = "018bcfe5-6800-7000-a424-6c55076b137f";

/// A two-state machine `moves` whose second transition (index 1) carries `expression`.
fn graph_text(expression: &str) -> String {
    format!(
        r#"(
            version: 2,
            parameters: {{
                "speed": Float(0.0),
                "stance": Int(0),
                "crouched": Bool(false),
                "jump": Trigger,
            }},
            nodes: {{
                "idle": Clip(clip: "asset:{FILE}#clip/Idle"),
                "run": Clip(clip: "asset:{FILE}#clip/Run"),
                "moves": StateMachine(
                    states: {{"idle": "idle", "run": "run"}},
                    start: "idle",
                    transitions: [
                        (from: "run", to: "idle", advance: Auto),
                        (from: "idle", to: "run", advance: Auto, expression: Some({expression:?})),
                    ],
                ),
            }},
            root: "moves",
        )"#
    )
}

/// The import error for `expression`: (node, transition index, column, reason).
#[track_caller]
fn expression_error(expression: &str) -> (String, usize, usize, String) {
    match read_animgraph(&graph_text(expression)) {
        Err(AnimGraphError::Expression {
            node,
            index,
            column,
            reason,
        }) => (node, index, column, reason),
        other => panic!("{expression:?} should be an expression error, got {other:?}"),
    }
}

#[test]
fn expression_errors_name_node_transition_and_column() {
    let cases = [
        // (expression, column, words the reason must contain)
        ("speed > 1 && jmp", 14, &["jmp", "jump"][..]),
        ("speed > 1 &&", 13, &["end"][..]),
        ("crouched + 1 > 0", 10, &["+"][..]),
        ("speed", 1, &["bool"][..]),
        ("speed < 1 < 2", 11, &[][..]),
        ("", 1, &[][..]),
    ];
    for (expression, column, words) in cases {
        let (node, index, at, reason) = expression_error(expression);
        assert_eq!(node, "moves", "{expression:?}");
        assert_eq!(index, 1, "{expression:?}");
        assert_eq!(at, column, "{expression:?}: {reason}");
        for w in words {
            assert!(
                reason.contains(w),
                "{expression:?}: {reason:?} should mention {w:?}"
            );
        }
    }
    let e = read_animgraph(&graph_text("speed > 1 && jmp")).unwrap_err();
    assert_eq!(e.node(), Some("moves"));
    let text = e.to_string();
    for w in ["moves", "transition 1", "column 14", "jmp"] {
        assert!(text.contains(w), "{text:?} should mention {w:?}");
    }
}

#[test]
fn a_parameter_named_with_a_dash_cant_be_used_in_an_expression() {
    let text = graph_text("move-speed > 0").replace("\"speed\": Float", "\"move-speed\": Float");
    let Err(AnimGraphError::Expression { column, .. }) = read_animgraph(&text) else {
        panic!("`move-speed` reads as `move - speed`, two unknown names");
    };
    assert_eq!(column, 1);
}

#[test]
fn a_version_1_file_cant_use_an_expression() {
    let text = graph_text("speed > 1").replace("version: 2,", "");
    let e = read_animgraph(&text).unwrap_err();
    assert!(e.to_string().contains("version: 2"), "{e}");
}

#[test]
fn advance_expressions_roundtrip_in_canonical_text() {
    let graph = read_animgraph(&graph_text("speed > 0.5 && !crouched || jump")).unwrap();
    let text = write_animgraph(&graph).unwrap();
    assert!(
        text.contains(r#"expression: Some("speed > 0.5 && !crouched || jump"),"#),
        "{text}"
    );
    assert!(
        text.contains("expression: None,"),
        "the writer writes the default too: {text}"
    );
    let back: AnimGraph = read_animgraph(&text).unwrap();
    assert_eq!(back, graph, "text → graph → text");
    assert_eq!(write_animgraph(&back).unwrap(), text, "a fixed point");
    let Some(AnimNode::StateMachine { transitions, .. }) = back.node("moves") else {
        panic!("a state machine");
    };
    assert_eq!(transitions[0].expression, None, "absent means none");
}

#[test]
fn a_v2_transition_without_an_expression_line_has_none() {
    // Hand-written text leaves `expression` out; it reads as `None` (`#[serde(default)]`).
    let text = graph_text("speed > 0.5");
    let line = text.lines().find(|l| l.contains(r#"from: "run""#)).unwrap();
    assert!(!line.contains("expression"), "{line}");
    let graph = read_animgraph(&text).unwrap();
    let Some(AnimNode::StateMachine { transitions, .. }) = graph.node("moves") else {
        panic!("a state machine");
    };
    assert_eq!(transitions[0].advance, concordia_assets::AdvanceMode::Auto);
    assert_eq!(transitions[0].expression, None);
}
