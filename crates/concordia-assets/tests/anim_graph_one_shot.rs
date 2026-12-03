//! `.animgraph.ron` one-shot requests and autorestart (M13 13.2): defaults, validation naming the
//! node, and the version 1 migration's `abort_on_reset: true`.

use concordia_assets::{AnimGraph, AnimGraphError, AnimNode, read_animgraph};

const FILE: &str = "018bcfe5-6800-7000-a424-6c55076b137f";

/// A v2 graph whose root `shot` is the one-shot `fields` describe (RON fields after `request`).
fn v2(fields: &str) -> String {
    format!(
        r#"(
            version: 2,
            parameters: {{"fire": Trigger, "stop": Trigger, "ease": Trigger, "speed": Float(1.0)}},
            nodes: {{
                "a": Clip(clip: "asset:{FILE}#clip/A"),
                "b": Clip(clip: "asset:{FILE}#clip/B", looping: false),
                "shot": OneShot(base: "a", shot: "b", request: "fire"{fields}),
            }},
            root: "shot",
        )"#
    )
}

/// The one-shot's (abort, fade_out_request, abort_on_reset, autorestart, delay, random delay).
type Requests = (Option<String>, Option<String>, bool, bool, f32, f32);

fn requests(g: &AnimGraph) -> Requests {
    match g.node("shot") {
        Some(AnimNode::OneShot {
            abort,
            fade_out_request,
            abort_on_reset,
            autorestart,
            autorestart_delay,
            autorestart_random_delay,
            ..
        }) => (
            abort.clone(),
            fade_out_request.clone(),
            *abort_on_reset,
            *autorestart,
            *autorestart_delay,
            *autorestart_random_delay,
        ),
        other => panic!("a one-shot: {other:?}"),
    }
}

#[test]
fn one_shot_requests_default_like_godot() {
    let g = read_animgraph(&v2("")).unwrap();
    assert_eq!(requests(&g), (None, None, false, false, 1.0, 0.0));

    let g = read_animgraph(&v2(
        r#", abort: Some("stop"), fade_out_request: Some("ease"), abort_on_reset: true,
            autorestart: true, autorestart_delay: 0.5, autorestart_random_delay: 2.0"#,
    ))
    .unwrap();
    assert_eq!(
        requests(&g),
        (
            Some("stop".into()),
            Some("ease".into()),
            true,
            true,
            0.5,
            2.0
        )
    );
}

#[track_caller]
fn refused(fields: &str, words: &[&str]) {
    let e = read_animgraph(&v2(fields)).expect_err(fields);
    assert!(matches!(e, AnimGraphError::Node { .. }), "{e}");
    assert_eq!(e.node(), Some("shot"), "{e}");
    let text = e.to_string();
    for w in words {
        assert!(text.contains(w), "{text:?} should mention {w:?}");
    }
}

#[test]
fn bad_one_shot_requests_and_delays_are_errors_naming_the_node() {
    refused(
        r#", abort: Some("nope")"#,
        &["abort", "nope", "unknown parameter"],
    );
    refused(r#", abort: Some("speed")"#, &["abort", "speed", "Trigger"]);
    refused(
        r#", fade_out_request: Some("nope")"#,
        &["fade_out_request", "nope", "unknown parameter"],
    );
    refused(
        r#", fade_out_request: Some("speed")"#,
        &["fade_out_request", "speed", "Trigger"],
    );
    // In text, the format's range refuses a negative delay at its path, which names the node.
    for field in ["autorestart_delay", "autorestart_random_delay"] {
        let e = read_animgraph(&v2(&format!(", {field}: -0.5"))).expect_err(field);
        let text = e.to_string();
        assert!(
            text.contains(&format!("/nodes/shot/OneShot/{field}")),
            "{text}"
        );
    }
    // In memory, validation names the node and the field: negative or not finite.
    let mut g = read_animgraph(&v2(", autorestart: true")).unwrap();
    for (delay, random, field) in [
        (-0.5, 0.0, "autorestart_delay"),
        (f32::NAN, 0.0, "autorestart_delay"),
        (1.0, -1.0, "autorestart_random_delay"),
        (1.0, f32::INFINITY, "autorestart_random_delay"),
    ] {
        if let Some(AnimNode::OneShot {
            autorestart_delay,
            autorestart_random_delay,
            ..
        }) = g.nodes.get_mut("shot")
        {
            *autorestart_delay = delay;
            *autorestart_random_delay = random;
        }
        let e = g.validate().expect_err(field);
        assert!(matches!(e, AnimGraphError::Node { .. }), "{e}");
        assert_eq!(e.node(), Some("shot"), "{e}");
        let text = e.to_string();
        assert!(
            text.contains(field) && text.contains("finite seconds ≥ 0"),
            "{text}"
        );
    }
    // Every parameter is still checked when it is set.
    let g = read_animgraph(&v2(
        r#", abort: Some("fire"), fade_out_request: Some("fire")"#,
    ));
    assert!(g.is_ok(), "one trigger may serve several requests: {g:?}");
}

#[test]
fn v1_one_shots_migrate_with_abort_on_reset_true() {
    // Version 1's reset always stopped a playing shot; the migration keeps that by data.
    let v1 = format!(
        r#"(
            parameters: {{"fire": Trigger}},
            nodes: {{
                "a": Clip(clip: "asset:{FILE}#clip/A"),
                "b": Clip(clip: "asset:{FILE}#clip/B", looping: false),
                "shot": OneShot(base: "a", shot: "b", request: "fire"),
            }},
            root: "shot",
        )"#
    );
    let g = read_animgraph(&v1).unwrap();
    assert_eq!(requests(&g), (None, None, true, false, 1.0, 0.0));

    // The new fields are version 2's: a v1 file using one is asked to declare version 2.
    for field in [
        r#"abort: Some("fire")"#,
        r#"fade_out_request: Some("fire")"#,
        "abort_on_reset: false",
        "autorestart: true",
        "autorestart_delay: 2.0",
        "autorestart_random_delay: 2.0",
    ] {
        let text = v1.replace(
            r#"request: "fire")"#,
            &format!(r#"request: "fire", {field})"#),
        );
        let e = read_animgraph(&text).expect_err(field);
        assert!(e.to_string().contains("version: 2"), "{field}: {e}");
    }
}
