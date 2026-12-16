//! M13 13.7: the `TimeSeek` node's format: its validation errors name the node, it round-trips
//! canonically, and `explicit_elapse` defaults to true (Godot's `AnimationNodeTimeSeek`).

use concordia_assets::{
    AnimGraph, AnimGraphError, AnimNode, Parameter, read_animgraph, write_animgraph,
};

const CLIP: &str = "asset:018bcfe5-6800-7000-a424-6c55076b137f#clip/Walk";

/// `seek` (a TimeSeek on the `seek_to` parameter) over a looping `walk` clip.
fn seeking(request: Parameter) -> AnimGraph {
    AnimGraph {
        parameters: [("seek_to".to_owned(), request)].into(),
        nodes: [
            (
                "seek".to_owned(),
                AnimNode::TimeSeek {
                    input: "walk".into(),
                    seek_request: "seek_to".into(),
                    explicit_elapse: true,
                },
            ),
            (
                "walk".to_owned(),
                AnimNode::Clip {
                    clip: CLIP.parse().unwrap(),
                    looping: true,
                    start_position: 0.0,
                },
            ),
        ]
        .into(),
        root: "seek".into(),
        ..AnimGraph::default()
    }
}

fn node_error(error: &AnimGraphError) -> (&str, &str) {
    match error {
        AnimGraphError::Node { node, reason } => (node, reason),
        other => panic!("expected a node error, got {other}"),
    }
}

#[test]
fn time_seek_errors_name_the_node() {
    seeking(Parameter::Float(-1.0)).validate().unwrap();

    let mut unknown = seeking(Parameter::Float(-1.0));
    if let Some(AnimNode::TimeSeek { seek_request, .. }) = unknown.nodes.get_mut("seek") {
        *seek_request = "nope".into();
    }
    let error = unknown.validate().unwrap_err();
    let (node, reason) = node_error(&error);
    assert_eq!(node, "seek", "{error}");
    assert!(reason.contains("unknown parameter \"nope\""), "{error}");

    let error = seeking(Parameter::Int(-1)).validate().unwrap_err();
    let (node, reason) = node_error(&error);
    assert_eq!(node, "seek", "{error}");
    assert!(
        reason.contains("\"seek_to\"") && reason.contains("Float"),
        "{error}"
    );

    let error = seeking(Parameter::Trigger).validate().unwrap_err();
    assert_eq!(node_error(&error).0, "seek", "{error}");

    let mut orphan = seeking(Parameter::Float(-1.0));
    if let Some(AnimNode::TimeSeek { input, .. }) = orphan.nodes.get_mut("seek") {
        *input = "ghost".into();
    }
    let error = orphan.validate().unwrap_err();
    let (node, reason) = node_error(&error);
    assert_eq!(node, "seek", "{error}");
    assert!(reason.contains("\"ghost\""), "{error}");
}

#[test]
fn time_seek_roundtrips_canonical_with_explicit_elapse_defaulting_to_true() {
    let graph = seeking(Parameter::Float(-1.0));
    let text = write_animgraph(&graph).unwrap();
    assert!(
        text.contains("TimeSeek(") && text.contains("explicit_elapse: true"),
        "{text}"
    );
    assert_eq!(read_animgraph(&text).unwrap(), graph);
    assert_eq!(
        write_animgraph(&read_animgraph(&text).unwrap()).unwrap(),
        text
    );

    let omitted = text.replace("explicit_elapse: true,", "");
    assert_ne!(omitted, text, "the field was written");
    assert_eq!(
        read_animgraph(&omitted).unwrap(),
        graph,
        "the default is true"
    );

    let mut teleport = graph.clone();
    if let Some(AnimNode::TimeSeek {
        explicit_elapse, ..
    }) = teleport.nodes.get_mut("seek")
    {
        *explicit_elapse = false;
    }
    let text = write_animgraph(&teleport).unwrap();
    assert!(text.contains("explicit_elapse: false"), "{text}");
    assert_eq!(read_animgraph(&text).unwrap(), teleport);
    assert_eq!(
        seeking(Parameter::Float(-1.0))
            .node("seek")
            .map(AnimNode::children),
        Some(vec!["walk"])
    );
}

#[test]
fn time_seek_is_a_version_2_node() {
    let text = write_animgraph(&seeking(Parameter::Float(-1.0))).unwrap();
    assert!(text.contains("version: 2"), "{text}");
    let v1 = text.replace("version: 2,", "");
    assert_ne!(v1, text, "the version was written");
    let error = read_animgraph(&v1).unwrap_err();
    let (node, reason) = node_error(&error);
    assert_eq!(node, "seek", "{error}");
    assert!(
        reason.contains("TimeSeek") && reason.contains("version: 2"),
        "{error}"
    );
}
