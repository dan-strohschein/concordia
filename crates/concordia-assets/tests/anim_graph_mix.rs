//! A one-shot's `mix` (M13 13.3b): `Blend` or `Add`, a version 2 field defaulting to `Blend`.

use concordia_assets::{AnimNode, MixMode, read_animgraph, write_animgraph};

const FILE: &str = "018bcfe5-6800-7000-a424-6c55076b137f";

/// A graph with one one-shot, `shot`; `version` and `extra` (one-shot fields) are spliced in.
fn text(version: &str, extra: &str) -> String {
    format!(
        r#"(
            {version}
            parameters: {{"fire": Trigger}},
            nodes: {{
                "base": Clip(clip: "asset:{FILE}#clip/Base"),
                "wave": Clip(clip: "asset:{FILE}#clip/Wave", looping: false),
                "shot": OneShot(base: "base", shot: "wave", request: "fire"{extra}),
            }},
            root: "shot",
        )"#
    )
}

fn mix(text: &str) -> MixMode {
    match read_animgraph(text).unwrap().node("shot") {
        Some(AnimNode::OneShot { mix, .. }) => *mix,
        other => panic!("shot is a one-shot: {other:?}"),
    }
}

#[test]
fn mix_is_validated_and_migrates_from_v1() {
    assert_eq!(MixMode::default(), MixMode::Blend);

    // Version 1 never had it: a v1 one-shot blends, and writing it makes `mix: Blend` explicit.
    let v1 = text("", "");
    assert_eq!(mix(&v1), MixMode::Blend);
    let written = write_animgraph(&read_animgraph(&v1).unwrap()).unwrap();
    assert!(written.contains("mix: Blend"), "{written}");

    // A v1 file using it is refused, naming the node and asking for version 2.
    let e = read_animgraph(&text("", ", mix: Add")).unwrap_err();
    assert_eq!(e.node(), Some("shot"), "{e}");
    assert!(
        e.to_string().contains("mix") && e.to_string().contains("version: 2"),
        "{e}"
    );

    // Version 2: absent is `Blend`; `Add` reads, writes and reads back.
    assert_eq!(mix(&text("version: 2,", "")), MixMode::Blend);
    let add = text("version: 2,", ", mix: Add");
    assert_eq!(mix(&add), MixMode::Add);
    let graph = read_animgraph(&add).unwrap();
    let written = write_animgraph(&graph).unwrap();
    assert!(written.contains("mix: Add"), "{written}");
    assert_eq!(
        read_animgraph(&written).unwrap(),
        graph,
        "text → graph → text"
    );

    // Only the two modes exist.
    let e = read_animgraph(&text("version: 2,", ", mix: Multiply"))
        .unwrap_err()
        .to_string();
    assert!(e.contains("Multiply"), "{e}");
}

/// An additive one-shot's `reference` (M5 5.5): a clip replacing the rest pose as the offset's
/// reference; version 2 only, and only with `mix: Add`.
#[test]
fn additive_reference_reads_validates_and_is_version_2_only() {
    let reference = format!(r#", mix: Add, reference: Some("asset:{FILE}#clip/Reset")"#);
    let graph = read_animgraph(&text("version: 2,", &reference)).unwrap();
    let Some(AnimNode::OneShot {
        reference: Some(r), ..
    }) = graph.node("shot")
    else {
        panic!("shot has a reference");
    };
    assert_eq!(r.to_string(), format!("asset:{FILE}#clip/Reset"));
    assert!(
        graph.clips().contains(r),
        "the reference is one of the graph's clips"
    );
    let written = write_animgraph(&graph).unwrap();
    assert_eq!(
        read_animgraph(&written).unwrap(),
        graph,
        "text → graph → text"
    );

    let blend = format!(r#", reference: Some("asset:{FILE}#clip/Reset")"#);
    let e = read_animgraph(&text("version: 2,", &blend)).unwrap_err();
    assert!(e.to_string().contains("mix: Add"), "{e}");

    let e = read_animgraph(&text("", &reference)).unwrap_err();
    assert!(e.to_string().contains("version: 2"), "{e}");

    // Without `mix`, version 1 still refuses it by name.
    let e = read_animgraph(&text("", &blend)).unwrap_err().to_string();
    assert!(e.contains("`reference` is a version 2 field"), "{e}");
}
