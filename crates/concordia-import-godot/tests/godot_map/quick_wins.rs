//! M21 21.25: a model clip's `.import` loop mode loops it (AnimSequence `bLoop`), and an
//! `AnimationTree` clip's custom timeline maps onto the clip node's loop flag and start position
//! (a sequence player's `bLoopAnimation` and `StartPosition`).

use std::time::{Duration, Instant};

use concordia_assets::{AnimGraph, AnimNode};
use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::{IxDocument, Severity};

use crate::support::Project;

const SCENE: &str = r#"[gd_scene format=3]

[ext_resource type="PackedScene" path="res://models/hero.glb" id="1_hero"]

{subs}

[node name="Root" type="Node3D"]

[node name="Hero" parent="." instance=ExtResource("1_hero")]

[node name="Tree" type="AnimationTree" parent="."]
tree_root = SubResource("root")
anim_player = NodePath("../Hero/AnimationPlayer")
"#;

/// The skinned hero (clip `wave`), its `.import` holding `import` (none: no file), played by a
/// tree whose root clip node carries `clip` settings.
fn project(import: Option<&str>, clip: &str) -> Project {
    let p = Project::new();
    p.skinned_glb("models/hero.glb");
    if let Some(params) = import {
        p.write(
            "models/hero.glb.import",
            &format!("[remap]\n\nimporter=\"scene\"\n\n[params]\n\n{params}\n"),
        );
    }
    let subs = format!(
        "[sub_resource type=\"AnimationNodeAnimation\" id=\"root\"]\nanimation = &\"wave\"\n{clip}\n"
    );
    p.write("scenes/main.tscn", &SCENE.replace("{subs}", &subs));
    p
}

fn wave_loops(doc: &IxDocument) -> bool {
    doc.animations
        .iter()
        .find(|a| a.name == "wave")
        .expect("the model's clip is in the document")
        .looping
}

fn graph(doc: &IxDocument) -> &AnimGraph {
    &doc.anim_graphs.first().expect("one graph").graph
}

/// The root clip node's loop flag and start position.
fn clip_node(doc: &IxDocument) -> (bool, f32) {
    match &graph(doc).nodes[&graph(doc).root] {
        AnimNode::Clip {
            looping,
            start_position,
            ..
        } => (*looping, *start_position),
        other => panic!("the root is a clip: {other:?}"),
    }
}

const LOOPED: &str = "_subresources={\n\"animations\": {\n\"wave\": {\n\"settings/loop_mode\": 1,\n\"slices/amount\": 0\n}\n}\n}";

#[test]
fn import_loop_mode_loops_the_model_clip() {
    let plain = project(None, "").read();
    assert!(
        !wave_loops(&plain),
        "a clip not named *loop/*cycle plays once by default"
    );

    let p = project(Some(LOOPED), "");
    let doc = p.read();
    assert!(wave_loops(&doc), "loop_mode 1 on import loops the clip");
    assert!(
        clip_node(&doc).0,
        "the tree's clip node follows the clip's loop"
    );
    let needs: Vec<_> = doc
        .report
        .entries
        .iter()
        .filter(|e| e.severity == Severity::NeedsAgent && e.source_ref.file.contains("hero.glb"))
        .collect();
    assert!(needs.is_empty(), "the loop flag needs no agent: {needs:#?}");
    assert_no_silent_drop(&doc, &p.lower(&doc));

    // Ping-pong loops forward, reported; loop mode 0 keeps the clip's own (by name).
    let ping = project(
        Some(&LOOPED.replace("loop_mode\": 1", "loop_mode\": 2")),
        "",
    )
    .read();
    assert!(wave_loops(&ping));
    assert!(ping.report.entries.iter().any(|e| e.feature == "loop_mode"
        && e.severity == Severity::Approximated
        && e.message.contains("ping-pongs")));
    let none = project(
        Some(&LOOPED.replace("loop_mode\": 1", "loop_mode\": 0")),
        "",
    )
    .read();
    assert!(!wave_loops(&none));
}

#[test]
fn custom_timeline_maps_loop_and_start_offset() {
    let timeline = "use_custom_timeline = true\ntimeline_length = 1.0\nstretch_time_scale = false\nstart_offset = 0.25\nloop_mode = 1";
    let p = project(None, timeline);
    let doc = p.read();
    assert_eq!(clip_node(&doc), (true, 0.25), "loop and start offset map");
    let entries = &doc.report.entries;
    assert!(
        !entries.iter().any(|e| e.feature == "use_custom_timeline"),
        "the timeline is no longer NeedsAgent: {entries:#?}"
    );
    assert!(
        !entries.iter().any(|e| e.feature == "timeline_length"),
        "the model clip's length (1 s, its last key) is the timeline's, so nothing differs: \
         {entries:#?}"
    );
    // A timeline of another length, unstretched, is reported against the clip's known length.
    let longer = project(
        None,
        &timeline.replace("timeline_length = 1.0", "timeline_length = 1.5"),
    )
    .read();
    assert!(
        longer
            .report
            .entries
            .iter()
            .any(|e| e.feature == "timeline_length"
                && e.severity == Severity::Approximated
                && e.message.contains("differs from the clip's"))
    );
    let wave = longer.animations.iter().find(|a| a.name == "wave").unwrap();
    assert_eq!(
        wave.duration_s, 1.0,
        "the model clip carries its own length"
    );
    // Lowered, the start position is written and reads back through the engine's graph reader.
    let plan = p.lower(&doc);
    let text = crate::anim::file(&plan, ".animgraph.ron");
    assert!(text.contains("start_position: 0.25"), "{text}");
    let back = concordia_assets::read_animgraph(text).unwrap();
    assert!(back.validate().is_ok());

    // Off: the clip's own loop, from the start; a stretched timeline is reported.
    let off = project(None, "use_custom_timeline = false\nstart_offset = 0.5").read();
    assert_eq!(clip_node(&off), (false, 0.0));
    let stretch = project(
        None,
        // Stretched to its own length (1 s) is no change; to 2 s it is reported.
        "use_custom_timeline = true\ntimeline_length = 2.0\nstretch_time_scale = true",
    )
    .read();
    assert!(
        stretch
            .report
            .entries
            .iter()
            .any(|e| e.feature == "timeline_length" && e.message.contains("stretches"))
    );
    // A negative offset on a clip that doesn't loop starts it at 0, reported.
    let negative = project(None, "use_custom_timeline = true\nstart_offset = -1.0").read();
    assert_eq!(clip_node(&negative), (false, 0.0));
    assert!(
        negative
            .report
            .entries
            .iter()
            .any(|e| e.feature == "start_offset")
    );
}

#[test]
fn start_position_is_validated_and_plays_from_the_offset() {
    let mut g = AnimGraph::default();
    let clip = |start_position| AnimNode::Clip {
        clip: "asset:018bcfe5-6800-7000-a424-6c55076b137f#clip/a"
            .parse()
            .unwrap(),
        looping: true,
        start_position,
    };
    g.nodes.insert("a".into(), clip(-1.0));
    g.root = "a".into();
    assert!(
        g.validate().is_err(),
        "a negative start position is refused"
    );
    g.nodes.insert("a".into(), clip(f32::NAN));
    assert!(g.validate().is_err(), "a NaN start position is refused");
    g.nodes.insert("a".into(), clip(0.5));
    assert!(g.validate().is_ok());
    let text = concordia_assets::write_animgraph(&g).unwrap();
    assert!(text.contains("start_position: 0.5"));
    g.nodes.insert("a".into(), clip(0.0));
    let zero = concordia_assets::write_animgraph(&g).unwrap();
    assert!(
        zero.contains("start_position: 0.0"),
        "the default is written, as the postcard artifact needs every field: {zero}"
    );
}

#[test]
fn quick_win_mapping_stays_fast() {
    let p = project(
        Some(LOOPED),
        "use_custom_timeline = true\nstart_offset = 0.25\nloop_mode = 1",
    );
    let start = Instant::now();
    for _ in 0..10 {
        let doc = p.read();
        assert!(wave_loops(&doc));
    }
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "ten reads of a small project took {:?}",
        start.elapsed()
    );
}
