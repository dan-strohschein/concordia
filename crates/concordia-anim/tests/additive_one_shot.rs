//! A one-shot with `mix: Add` (M13 13.3b): the shot's offset from the skeleton's rest pose (Q7),
//! weighted by the fade, on top of the base (ADR-0282 point 7). dt = 1/8 s; every expected value
//! is hand-computed.

mod common;

use std::collections::BTreeMap;

use common::joint;
use concordia_anim::{
    AnimGraphPlayer, AnimGraphState, BoundClip, BoundGraph, Joint, Pose, Skeleton,
};
use concordia_assets::{
    AnimGraph, AnimNode, AssetRef, Channel, ChannelPath, ClipData, ClipEvent, FadeCurve,
    Interpolation, MixMode, Parameter,
};
use concordia_core::math::{Quat, Vec3};
use concordia_scene::builtin::Transform;

const DT: f32 = 0.125;
const EPS: f32 = 1e-5;
const FILE: &str = "018bcfe5-6800-7000-a424-6c55076b137f";

fn tr(translation: Vec3, rotation: Quat, scale: Vec3) -> Transform {
    Transform {
        translation,
        rotation,
        scale,
    }
}

/// The hip's rest (the additive reference): T (0.5, 0, -1), R 90° about X, S (1, 2, 0.5).
fn hip_rest() -> Transform {
    tr(
        Vec3::new(0.5, 0.0, -1.0),
        Quat::from_rotation_x(90f32.to_radians()),
        Vec3::new(1.0, 2.0, 0.5),
    )
}

/// The base clip's hip: T (1, 2, 3), R 30° about Z, S (2, 3, 4).
fn hip_base() -> Transform {
    tr(
        Vec3::new(1.0, 2.0, 3.0),
        Quat::from_rotation_z(30f32.to_radians()),
        Vec3::new(2.0, 3.0, 4.0),
    )
}

/// The shot's hip: the rest moved by (1, 2, 2), turned 60° about its own Y, scaled by
/// (2, 1.25, 3) (unequal ratios).
fn hip_shot() -> Transform {
    tr(
        Vec3::new(1.5, 2.0, 1.0),
        Quat::from_rotation_x(90f32.to_radians()) * Quat::from_rotation_y(60f32.to_radians()),
        Vec3::new(2.0, 2.5, 1.5),
    )
}

/// The shot's arm: its rest moved by (0, 0, 0.5).
fn arm_shot() -> Vec3 {
    Vec3::new(0.0, 1.0, 0.5)
}

/// The base's arm: its rest moved by (0.2, 0, 0).
fn arm_base() -> Transform {
    tr(Vec3::new(0.2, 1.0, 0.0), Quat::IDENTITY, Vec3::ONE)
}

/// `hip` (rest [`hip_rest`]) with `arm` (rest T (0, 1, 0)) under it.
fn skeleton() -> Skeleton {
    let hip = Joint {
        rest: hip_rest(),
        ..joint("hip", None, Vec3::ZERO)
    };
    Skeleton::new(vec![hip, joint("arm", Some(0), Vec3::Y)]).unwrap()
}

fn clip_ref(name: &str) -> AssetRef {
    format!("asset:{FILE}#clip/{name}").parse().unwrap()
}

/// A channel holding `value` over 0..`duration`.
fn held(bone: &str, path: ChannelPath, value: &[f32], duration: f32) -> Channel {
    Channel {
        target: FILE.parse().unwrap(),
        target_name: bone.to_owned(),
        path,
        interpolation: Interpolation::Linear,
        times: vec![0.0, duration],
        values: [value, value].concat(),
    }
}

/// A clip holding bone transforms, raising `event` at every 1/8 s from 0 to its end.
fn held_clip(name: &str, duration: f32, bones: &[(&str, Transform)], event: &str) -> ClipData {
    let mut channels = Vec::new();
    for (bone, t) in bones {
        channels.push(held(
            bone,
            ChannelPath::Translation,
            &t.translation.to_array(),
            duration,
        ));
        channels.push(held(
            bone,
            ChannelPath::Rotation,
            &t.rotation.to_array(),
            duration,
        ));
        channels.push(held(
            bone,
            ChannelPath::Scale,
            &t.scale.to_array(),
            duration,
        ));
    }
    let steps = (duration / DT).round() as usize;
    ClipData {
        name: name.to_owned(),
        duration,
        frame_rate: None,
        channels,
        events: (0..steps)
            .map(|k| ClipEvent {
                time: k as f32 * DT,
                name: event.to_owned(),
            })
            .collect(),
        properties: Vec::new(),
    }
}

/// A `RESET`-style reference: the arm's translation alone, (0, 1, 0.25).
fn reset_clip() -> ClipData {
    ClipData {
        name: "reset".to_owned(),
        duration: 1.0,
        frame_rate: None,
        channels: vec![held(
            "arm",
            ChannelPath::Translation,
            &[0.0, 1.0, 0.25],
            1.0,
        )],
        events: Vec::new(),
        properties: Vec::new(),
    }
}

fn clips() -> BTreeMap<AssetRef, ClipData> {
    let arm_shot = tr(arm_shot(), Quat::IDENTITY, Vec3::ONE);
    [
        held_clip(
            "base",
            1.0,
            &[("hip", hip_base()), ("arm", arm_base())],
            "b",
        ),
        held_clip("shot", 1.0, &[("hip", hip_shot()), ("arm", arm_shot)], "s"),
        held_clip("short", 0.5, &[("hip", hip_shot())], "s"),
        reset_clip(),
    ]
    .into_iter()
    .map(|c| (clip_ref(&c.name), c))
    .collect()
}

/// A one-shot `root` playing clip `shot` over the looping `base`.
fn graph(shot: &str, mix: MixMode, fades: (f32, f32), filter: &[&str]) -> AnimGraph {
    let clip = |name: &str, looping| AnimNode::Clip {
        clip: clip_ref(name),
        looping,
        start_position: 0.0,
    };
    AnimGraph {
        parameters: BTreeMap::from([("fire".to_owned(), Parameter::Trigger)]),
        nodes: BTreeMap::from([
            ("base".to_owned(), clip("base", true)),
            ("shot".to_owned(), clip(shot, false)),
            (
                "root".to_owned(),
                AnimNode::OneShot {
                    base: "base".into(),
                    shot: "shot".into(),
                    request: "fire".into(),
                    fade_in: fades.0,
                    fade_out: fades.1,
                    fade_in_curve: FadeCurve::Linear,
                    fade_out_curve: FadeCurve::Linear,
                    break_loop_at_end: true,
                    filter: filter.iter().map(|b| (*b).to_owned()).collect(),
                    abort: None,
                    fade_out_request: None,
                    abort_on_reset: false,
                    autorestart: false,
                    autorestart_delay: 1.0,
                    autorestart_random_delay: 0.0,
                    mix,
                    reference: None,
                },
            ),
        ]),
        root: "root".into(),
        ..AnimGraph::default()
    }
}

/// Plays a graph tick by tick.
struct Run {
    graph: BoundGraph,
    player: AnimGraphPlayer,
    state: AnimGraphState,
    skeleton: Skeleton,
    pose: Pose,
}

impl Run {
    fn new(graph: &AnimGraph) -> Self {
        Self::with_clips(graph, clips())
    }

    fn with_clips(graph: &AnimGraph, clips: BTreeMap<AssetRef, ClipData>) -> Self {
        let skeleton = skeleton();
        let bound = BoundGraph::bind(graph, &skeleton, &mut |c| {
            BoundClip::bind(&clips[c], &skeleton)
        })
        .unwrap();
        Self {
            state: bound.initial_state(),
            pose: skeleton.rest_pose(),
            player: AnimGraphPlayer::new(format!("asset:{FILE}").parse().unwrap()),
            graph: bound,
            skeleton,
        }
    }

    fn fire(&mut self) -> &mut Self {
        self.player.triggers.push("fire".into());
        self
    }

    /// One tick: its events as sorted (name, share).
    fn tick(&mut self) -> Vec<(String, f32)> {
        let events = self
            .graph
            .evaluate(
                DT,
                &concordia_anim::GraphSeed::new([0; 32], FILE.parse().unwrap()),
                &mut self.player,
                &mut self.state,
                &self.skeleton,
                &mut self.pose,
            )
            .unwrap();
        let mut events: Vec<(String, f32)> =
            events.into_iter().map(|e| (e.name, e.weight)).collect();
        events.sort_by(|a, b| a.0.cmp(&b.0));
        events
    }
}

#[track_caller]
fn assert_bone(got: &Transform, want: &Transform, what: &str) {
    assert!(
        got.translation.abs_diff_eq(want.translation, EPS),
        "{what}: translation {} != {}",
        got.translation,
        want.translation
    );
    assert!(
        got.scale.abs_diff_eq(want.scale, EPS),
        "{what}: scale {} != {}",
        got.scale,
        want.scale
    );
    assert!(
        got.rotation.dot(want.rotation).abs() > 1.0 - EPS,
        "{what}: rotation {} != {}",
        got.rotation,
        want.rotation
    );
}

#[track_caller]
fn assert_events(got: &[(String, f32)], want: &[(&str, f32)], what: &str) {
    let names: Vec<&str> = got.iter().map(|(n, _)| n.as_str()).collect();
    let wanted: Vec<&str> = want.iter().map(|(n, _)| *n).collect();
    assert_eq!(names, wanted, "{what}: {got:?}");
    for ((_, a), (_, b)) in got.iter().zip(want) {
        assert!((a - b).abs() < EPS, "{what}: share {a} vs {b} in {got:?}");
    }
}

#[test]
fn additive_one_shot_adds_the_shots_offset_to_the_base() {
    let mut run = Run::new(&graph("shot", MixMode::Add, (0.25, 0.0), &[]));
    run.tick();
    assert_bone(&run.pose.bones[0], &hip_base(), "before the shot, the base");

    // The firing tick: the shot has run 1/8 s of a 1/4 s fade-in, so w = 0.5.
    // T: (1, 2, 3) + 0.5 · (1, 2, 2). S (multiplicative, ADR-0282 point 7): ratios shot/rest are
    // (2, 1.25, 3), so (2, 3, 4) · (1 + 0.5 · (1, 0.25, 2)) = (3, 3.375, 8). R: rotZ(30°) ·
    // rotY(30°); with s = sin 15°, c = cos 15° that is (-s², c·s, c·s, c²).
    run.fire().tick();
    let half = tr(
        Vec3::new(1.5, 3.0, 4.0),
        Quat::from_xyzw(-0.066_987_3, 0.25, 0.25, 0.933_012_7),
        Vec3::new(3.0, 3.375, 8.0),
    );
    assert_bone(&run.pose.bones[0], &half, "w = 0.5");
    // The arm adds half the shot's (0, 0, 0.5) to the base's arm.
    assert_bone(
        &run.pose.bones[1],
        &tr(Vec3::new(0.2, 1.0, 0.25), Quat::IDENTITY, Vec3::ONE),
        "the arm at w = 0.5",
    );

    // Fully in: the whole offset. S (2, 3, 4) · (2, 1.25, 3) = (4, 3.75, 12).
    run.tick();
    let full = tr(
        Vec3::new(2.0, 4.0, 5.0),
        Quat::from_rotation_z(30f32.to_radians()) * Quat::from_rotation_y(60f32.to_radians()),
        Vec3::new(4.0, 3.75, 12.0),
    );
    assert_bone(&run.pose.bones[0], &full, "w = 1");

    // The same graph with `mix: Blend` replaces the base instead (the shot's own hip at w = 1).
    let mut blend = Run::new(&graph("shot", MixMode::Blend, (0.25, 0.0), &[]));
    blend.tick();
    blend.fire().tick();
    blend.tick();
    assert_bone(&blend.pose.bones[0], &hip_shot(), "Blend at w = 1");
}

#[test]
fn additive_one_shot_respects_its_filter() {
    // Filtered to the arm: the hip keeps the base exactly; the arm's base (0.2, 1, 0) takes the
    // shot's offset (0, 0, 0.5) from its rest (a blend would move it toward (0, 1, 0.5) instead).
    let mut run = Run::new(&graph("shot", MixMode::Add, (0.25, 0.0), &["arm"]));
    run.tick();
    assert_bone(
        &run.pose.bones[1],
        &arm_base(),
        "no shot yet, the base's arm",
    );
    run.fire().tick();
    assert_bone(
        &run.pose.bones[0],
        &hip_base(),
        "the hip is filtered out (w = 0.5)",
    );
    assert_bone(
        &run.pose.bones[1],
        &tr(Vec3::new(0.2, 1.0, 0.25), Quat::IDENTITY, Vec3::ONE),
        "the arm at w = 0.5",
    );
    run.tick();
    assert_bone(
        &run.pose.bones[0],
        &hip_base(),
        "the hip is filtered out (w = 1)",
    );
    assert_bone(
        &run.pose.bones[1],
        &tr(Vec3::new(0.2, 1.0, 0.5), Quat::IDENTITY, Vec3::ONE),
        "the arm at w = 1",
    );
}

#[test]
fn blend_one_shot_at_partial_weight_respects_its_filter() {
    // `mix: Blend`, filtered to the arm, at w = 0.5: the hip keeps the base exactly; the arm is
    // nlerped halfway from the base's (0.2, 1, 0) to the shot's (0, 1, 0.5), so (0.1, 1, 0.25).
    let mut run = Run::new(&graph("shot", MixMode::Blend, (0.25, 0.0), &["arm"]));
    run.tick();
    run.fire().tick();
    assert_bone(
        &run.pose.bones[0],
        &hip_base(),
        "the hip is filtered out (w = 0.5)",
    );
    assert_bone(
        &run.pose.bones[1],
        &tr(Vec3::new(0.1, 1.0, 0.25), Quat::IDENTITY, Vec3::ONE),
        "the arm blended at w = 0.5",
    );
}

#[test]
fn additive_event_shares() {
    // Base "b" and shot "s" are each raised once per tick. Additive, the base drives the whole
    // pose throughout (share 1, as a filtered blend's base); the shot's share is its weight.
    // The 0.5 s shot fades in and out over 0.25 s.
    let mut run = Run::new(&graph("short", MixMode::Add, (0.25, 0.25), &[]));
    run.tick();
    assert_events(
        &run.fire().tick(),
        &[("b", 1.0), ("s", 0.5)],
        "the firing tick",
    );
    assert_events(&run.tick(), &[("b", 1.0), ("s", 1.0)], "fully in");
    assert_events(&run.tick(), &[("b", 1.0), ("s", 0.5)], "fading out");
    // The tick the shot ends: its share is 0, so its event is dropped.
    assert_events(&run.tick(), &[("b", 1.0)], "the end tick");
    assert_events(&run.tick(), &[("b", 1.0)], "after the shot");

    // `Blend` for contrast: the base gives up the shot's share.
    let mut run = Run::new(&graph("short", MixMode::Blend, (0.25, 0.25), &[]));
    run.tick();
    assert_events(
        &run.fire().tick(),
        &[("b", 0.5), ("s", 0.5)],
        "Blend firing tick",
    );
}

#[test]
fn additive_reference_clip_replaces_the_rest_pose_where_it_has_tracks() {
    // M5 5.5: Godot's RESET animation is the additive reference. The reference keys only the
    // arm's translation, (0, 1, 0.25): fully in, the arm adds (0, 1, 0.5) − (0, 1, 0.25) to the
    // base's (0.2, 1, 0); the hip, which the reference doesn't key, still adds against its rest.
    let mut graph = graph("shot", MixMode::Add, (0.25, 0.0), &[]);
    if let Some(AnimNode::OneShot { reference, .. }) = graph.nodes.get_mut("root") {
        *reference = Some(clip_ref("reset"));
    }
    assert!(
        graph.clips().contains(&clip_ref("reset")),
        "the library loads the reference"
    );
    let mut run = Run::new(&graph);
    run.tick();
    run.fire().tick();
    run.tick();
    assert_bone(
        &run.pose.bones[1],
        &tr(Vec3::new(0.2, 1.0, 0.25), Quat::IDENTITY, Vec3::ONE),
        "the arm against the reference",
    );
    let full = tr(
        Vec3::new(2.0, 4.0, 5.0),
        Quat::from_rotation_z(30f32.to_radians()) * Quat::from_rotation_y(60f32.to_radians()),
        Vec3::new(4.0, 3.75, 12.0),
    );
    assert_bone(&run.pose.bones[0], &full, "the hip against its rest");

    // Only the reference's first frame counts (Godot reads RESET at time 0): a reference that
    // moves on to (0, 1, 1.25) by 1 s gives the same arm.
    let mut library = clips();
    let reset = library.get_mut(&clip_ref("reset")).unwrap();
    reset.channels[0].values = vec![0.0, 1.0, 0.25, 0.0, 1.0, 1.25];
    let mut moving = Run::with_clips(&graph, library);
    moving.tick();
    moving.fire().tick();
    moving.tick();
    assert_bone(
        &moving.pose.bones[1],
        &tr(Vec3::new(0.2, 1.0, 0.25), Quat::IDENTITY, Vec3::ONE),
        "the arm against the reference's first frame",
    );

    // A reference only means something to an additive one-shot.
    if let Some(AnimNode::OneShot { mix, .. }) = graph.nodes.get_mut("root") {
        *mix = MixMode::Blend;
    }
    let err = graph.validate().unwrap_err().to_string();
    assert!(err.contains("reference applies only"), "{err}");
}
