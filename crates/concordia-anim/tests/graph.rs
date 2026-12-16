//! Graph evaluation (2.4.3): blends, one-shots, time scale, transitions and state machines, on a
//! hand-built two-bone skeleton with constant and ramp clips so every expected pose is hand-computed.

mod common;

use std::collections::BTreeMap;

use common::{close, joint};
use concordia_anim::curve::{Curve, CurveKey, Interp, Tangent};
use concordia_anim::{
    AnimError, AnimGraphPlayer, AnimGraphState, BoundClip, BoundGraph, Pose, Skeleton,
};
use concordia_assets::{
    ANIMGRAPH_VERSION, AdvanceMode, AnimGraph, AnimNode, AssetRef, Channel, ChannelPath, ClipData,
    CurvePoint, FadeCurve, Interpolation, Parameter, StateTransition, SwitchMode, TransitionInput,
};
use concordia_core::math::{Quat, Vec3};

/// Ticks of 1/8 s (exact in binary, so clip ends fall on ticks).
const DT: f32 = 0.125;
const EPS: f32 = 1e-5;
const FILE: &str = "018bcfe5-6800-7000-a424-6c55076b137f";

/// `hip` at the origin, `arm` above it.
fn skeleton() -> Skeleton {
    Skeleton::new(vec![
        joint("hip", None, Vec3::ZERO),
        joint("arm", Some(0), Vec3::Y),
    ])
    .unwrap()
}

fn clip_ref(name: &str) -> AssetRef {
    format!("asset:{FILE}#clip/{name}").parse().unwrap()
}

fn channel(bone: &str, path: ChannelPath, times: &[f32], values: &[f32]) -> Channel {
    Channel {
        target: FILE.parse().unwrap(),
        target_name: bone.to_owned(),
        path,
        interpolation: Interpolation::Linear,
        times: times.to_vec(),
        values: values.to_vec(),
    }
}

/// A clip of `duration` holding `hip` at x = `x` (and `arm` too, if `arm` is given).
fn hold(name: &str, duration: f32, x: f32, arm: Option<f32>) -> ClipData {
    let mut channels = vec![channel(
        "hip",
        ChannelPath::Translation,
        &[0.0, duration],
        &[x, 0.0, 0.0, x, 0.0, 0.0],
    )];
    if let Some(a) = arm {
        channels.push(channel(
            "arm",
            ChannelPath::Translation,
            &[0.0, duration],
            &[a, 0.0, 0.0, a, 0.0, 0.0],
        ));
    }
    ClipData {
        name: name.to_owned(),
        duration,
        frame_rate: None,
        events: Vec::new(),
        channels,
        properties: Vec::new(),
    }
}

/// A clip whose `hip` x is `offset` + its playback time (so the pose shows the clip's time).
fn ramp(name: &str, duration: f32, offset: f32) -> ClipData {
    ClipData {
        name: name.to_owned(),
        duration,
        frame_rate: None,
        events: Vec::new(),
        channels: vec![channel(
            "hip",
            ChannelPath::Translation,
            &[0.0, duration],
            &[offset, 0.0, 0.0, offset + duration, 0.0, 0.0],
        )],
        properties: Vec::new(),
    }
}

/// A clip holding `hip` at rotation `q` (and x = 0).
fn turn(name: &str, q: Quat) -> ClipData {
    let mut clip = hold(name, 1.0, 0.0, None);
    let v = q.to_array();
    clip.channels.push(channel(
        "hip",
        ChannelPath::Rotation,
        &[0.0, 1.0],
        &[v[0], v[1], v[2], v[3], v[0], v[1], v[2], v[3]],
    ));
    clip
}

/// Every fixture clip, by name.
fn clips() -> BTreeMap<AssetRef, ClipData> {
    let z90 = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    [
        hold("one", 1.0, 1.0, None),
        hold("three", 1.0, 3.0, None),
        hold("five", 1.0, 5.0, None),
        hold("ten", 1.0, 10.0, None),
        hold("shot", 1.0, 5.0, Some(5.0)),
        ramp("ramp", 2.0, 0.0),
        ramp("ramp10", 2.0, 10.0),
        ramp("ramp100", 2.0, 100.0),
        ramp("short", 0.5, 0.0),
        turn("still", Quat::IDENTITY),
        turn("turn", z90),
        turn("turn_neg", -z90),
    ]
    .into_iter()
    .map(|c| (clip_ref(&c.name), c))
    .collect()
}

fn clip_node(clip: &str, looping: bool) -> AnimNode {
    AnimNode::Clip {
        clip: clip_ref(clip),
        looping,
        start_position: 0.0,
    }
}

fn graph(parameters: &[(&str, Parameter)], nodes: Vec<(&str, AnimNode)>, root: &str) -> AnimGraph {
    AnimGraph {
        version: ANIMGRAPH_VERSION,
        parameters: parameters
            .iter()
            .map(|(n, p)| ((*n).to_owned(), *p))
            .collect(),
        nodes: nodes.into_iter().map(|(n, d)| (n.to_owned(), d)).collect(),
        root: root.to_owned(),
        layout: Default::default(),
    }
}

fn transition(from: &str, to: &str) -> StateTransition {
    StateTransition {
        from: from.to_owned(),
        to: to.to_owned(),
        switch: SwitchMode::Immediate,
        advance: AdvanceMode::Enabled,
        condition: None,
        expression: None,
        xfade: 0.0,
        curve: FadeCurve::Linear,
        reset: true,
        priority: 1,
        break_loop_at_end: true,
        trigger_time: None,
    }
}

fn auto(from: &str, to: &str, condition: Option<&str>) -> StateTransition {
    StateTransition {
        advance: AdvanceMode::Auto,
        condition: condition.map(str::to_owned),
        ..transition(from, to)
    }
}

fn machine(states: &[(&str, &str)], start: &str, transitions: Vec<StateTransition>) -> AnimNode {
    AnimNode::StateMachine {
        states: states
            .iter()
            .map(|(s, n)| ((*s).to_owned(), (*n).to_owned()))
            .collect(),
        start: start.to_owned(),
        transitions,
        max_transitions_per_tick: 1,
    }
}

fn bind(graph: &AnimGraph) -> Result<BoundGraph, AnimError> {
    let skeleton = skeleton();
    let all = clips();
    BoundGraph::bind(graph, &skeleton, &mut |r| {
        let data = all.get(r).ok_or_else(|| AnimError::ClipHeader {
            clip: r.to_string(),
            reason: "not found".to_owned(),
        })?;
        BoundClip::bind(data, &skeleton)
    })
}

/// A bound graph being played.
struct Run {
    graph: BoundGraph,
    skeleton: Skeleton,
    player: AnimGraphPlayer,
    state: AnimGraphState,
    pose: Pose,
}

impl Run {
    fn new(graph: &AnimGraph) -> Self {
        let bound = bind(graph).unwrap();
        let skeleton = skeleton();
        let state = bound.initial_state();
        let pose = skeleton.rest_pose();
        Self {
            graph: bound,
            skeleton,
            player: AnimGraphPlayer::new(format!("asset:{FILE}").parse().unwrap()),
            state,
            pose,
        }
    }

    fn tick(&mut self) -> &mut Self {
        self.graph
            .evaluate(
                DT,
                &concordia_anim::GraphSeed::new([0; 32], FILE.parse().unwrap()),
                &mut self.player,
                &mut self.state,
                &self.skeleton,
                &mut self.pose,
            )
            .unwrap();
        self
    }

    fn ticks(&mut self, n: usize) -> &mut Self {
        for _ in 0..n {
            self.tick();
        }
        self
    }

    fn x(&self) -> f32 {
        self.pose.bones[0].translation.x
    }

    fn arm(&self) -> Vec3 {
        self.pose.bones[1].translation
    }

    fn hip_rotation(&self) -> Quat {
        self.pose.bones[0].rotation
    }

    fn float(&mut self, name: &str, v: f32) -> &mut Self {
        self.player.floats.insert(name.to_owned(), v);
        self
    }

    fn int(&mut self, name: &str, v: i32) -> &mut Self {
        self.player.ints.insert(name.to_owned(), v);
        self
    }

    fn flag(&mut self, name: &str, v: bool) -> &mut Self {
        self.player.bools.insert(name.to_owned(), v);
        self
    }

    fn fire(&mut self, name: &str) -> &mut Self {
        self.player.triggers.push(name.to_owned());
        self
    }

    fn travel(&mut self, machine: &str, to: &str) -> &mut Self {
        self.player.travel.insert(machine.to_owned(), to.to_owned());
        self
    }

    fn state_of(&self, machine: &str) -> Option<&str> {
        self.graph.active_state(&self.state, machine)
    }

    #[track_caller]
    fn expect_x(&self, x: f32) {
        assert!((self.x() - x).abs() < EPS, "hip x {} != {x}", self.x());
    }
}

/// The angle of a rotation about +Z, in degrees.
fn z_degrees(q: Quat) -> f32 {
    let (axis, angle) = q.to_axis_angle();
    angle.to_degrees() * axis.z.signum()
}

/// `Blend2` of clips `a` and `b` by the float parameter `amount` (default 0.5).
fn blend2(a: &str, b: &str) -> AnimGraph {
    graph(
        &[("amount", Parameter::Float(0.5))],
        vec![
            ("a", clip_node(a, true)),
            ("b", clip_node(b, true)),
            (
                "root",
                AnimNode::Blend2 {
                    a: "a".into(),
                    b: "b".into(),
                    amount: "amount".into(),
                    filter: vec![],
                },
            ),
        ],
        "root",
    )
}

#[test]
fn blend2_at_half_weight_is_normalized_average_pose() {
    let mut run = Run::new(&blend2("one", "three"));
    run.tick().expect_x(2.0);
    assert!(
        close(run.arm(), Vec3::Y, EPS),
        "unanimated bones stay at rest"
    );
    run.float("amount", 0.25).tick().expect_x(1.5);
    run.float("amount", 1.5).tick().expect_x(3.0);
    run.float("amount", -1.0).tick().expect_x(1.0);

    let mut run = Run::new(&blend2("still", "turn"));
    run.tick();
    let half = z_degrees(run.hip_rotation());
    assert!((half - 45.0).abs() < 1e-3, "half way: {half}°");
    run.float("amount", 0.25).tick();
    let quarter = z_degrees(run.hip_rotation());
    // nlerp (ADR-0282 point 1): normalize(0.75·(0,0,0,1) + 0.25·(0,0,sin 45°,cos 45°)) is
    // 2·atan(0.1767767 / 0.9267767) = 21.598° (slerp would be 22.5°).
    assert!(
        (quarter - 21.598).abs() < 1e-3,
        "nlerp at a quarter is 21.598° (slerp would be 22.5°): {quarter}°"
    );
    assert!((run.hip_rotation().length() - 1.0).abs() < EPS);
}

#[test]
fn blend_n_clamps_weights_and_aligns_hemispheres() {
    let g = graph(
        &[
            ("w1", Parameter::Float(0.25)),
            ("w2", Parameter::Float(0.75)),
        ],
        vec![
            ("a", clip_node("one", true)),
            ("b", clip_node("three", true)),
            (
                "root",
                AnimNode::BlendN {
                    inputs: vec!["a".into(), "b".into()],
                    weights: vec!["w1".into(), "w2".into()],
                },
            ),
        ],
        "root",
    );
    let mut run = Run::new(&g);
    run.tick().expect_x(0.25 * 1.0 + 0.75 * 3.0);
    // Weights are not renormalized (ADR-0282 point 1): ½ and ¼ sum to ¾ of the poses.
    run.float("w1", 0.5)
        .float("w2", 0.25)
        .tick()
        .expect_x(0.5 * 1.0 + 0.25 * 3.0);
    // Each weight is clamped to 0..=1; all zero plays the first input in full.
    run.float("w1", 0.0).float("w2", 0.0).tick().expect_x(1.0);
    run.float("w1", 2.0).float("w2", -5.0).tick().expect_x(1.0);

    let rotations = |b: &str| {
        graph(
            &[
                ("w1", Parameter::Float(0.25)),
                ("w2", Parameter::Float(0.75)),
            ],
            vec![
                ("a", clip_node("still", true)),
                ("b", clip_node(b, true)),
                (
                    "root",
                    AnimNode::BlendN {
                        inputs: vec!["a".into(), "b".into()],
                        weights: vec!["w1".into(), "w2".into()],
                    },
                ),
            ],
            "root",
        )
    };
    // normalize(0.25 · (0, 0, 0, 1) + 0.75 · (0, 0, sin 45°, cos 45°)) = (0, 0, 0.53033, 0.78033) / 0.94348.
    let expected = Quat::from_xyzw(0.0, 0.0, 0.562_095, 0.827_070);
    for b in ["turn", "turn_neg"] {
        let mut run = Run::new(&rotations(b));
        run.tick();
        let q = run.hip_rotation();
        let same = q.dot(expected).abs();
        assert!(
            (same - 1.0).abs() < 1e-5,
            "{b}: weighted quaternion sum, flipped into the running sum's hemisphere: {q}"
        );
    }
}

#[test]
fn blend_n_is_one_n_way_sum() {
    let g = graph(
        &[
            ("w1", Parameter::Float(0.5)),
            ("w2", Parameter::Float(0.3)),
            ("w3", Parameter::Float(0.4)),
        ],
        vec![
            ("a", clip_node("one", true)),
            ("b", clip_node("three", true)),
            ("c", clip_node("turn", true)),
            (
                "root",
                AnimNode::BlendN {
                    inputs: vec!["a".into(), "b".into(), "c".into()],
                    weights: vec!["w1".into(), "w2".into(), "w3".into()],
                },
            ),
        ],
        "root",
    );
    let mut run = Run::new(&g);
    run.tick();
    // One sum, weights as given (1.2 in all): x = 0.5·1 + 0.3·3 + 0.4·0, scale = 1.2.
    run.expect_x(1.4);
    let scale = run.pose.bones[0].scale;
    assert!(close(scale, Vec3::splat(1.2), EPS), "scale {scale}");
    // R = normalize(0.8·(0,0,0,1) + 0.4·(0,0,sin 45°,cos 45°)) = (0, 0, 0.282843, 1.082843) / 1.119173.
    let q = run.hip_rotation();
    let want = Quat::from_xyzw(0.0, 0.0, 0.252_725, 0.967_538);
    assert!(q.dot(want).abs() > 1.0 - 1e-6, "one nlerp sum: {q}");
}

/// A one-shot of `shot` (hip and arm at 5, 1 s) over `one` (hip at 1), fading in 0.25 s and out 0.5 s.
fn one_shot(curve: FadeCurve, filter: &[&str]) -> AnimGraph {
    graph(
        &[("attack", Parameter::Trigger)],
        vec![
            ("base", clip_node("one", true)),
            ("swing", clip_node("shot", false)),
            (
                "root",
                AnimNode::OneShot {
                    base: "base".into(),
                    shot: "swing".into(),
                    request: "attack".into(),
                    fade_in: 0.25,
                    fade_out: 0.5,
                    fade_in_curve: curve.clone(),
                    fade_out_curve: curve,
                    break_loop_at_end: false,
                    filter: filter.iter().map(|b| (*b).to_owned()).collect(),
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
        ],
        "root",
    )
}

#[test]
fn one_shot_overlays_then_fades_out_on_completion() {
    let mut run = Run::new(&one_shot(FadeCurve::Linear, &[]));
    run.ticks(2).expect_x(1.0);
    // Weight = min(elapsed / 0.25, remaining / 0.5): x = 1 + 4 · weight.
    run.fire("attack").tick().expect_x(3.0);
    assert!(
        run.player.triggers.is_empty(),
        "triggers clear after the evaluation"
    );
    for x in [5.0, 5.0, 5.0, 4.0, 3.0, 2.0] {
        run.tick().expect_x(x);
    }
    run.tick().expect_x(1.0);
    run.ticks(3).expect_x(1.0);

    // Firing again while active restarts the shot.
    run.fire("attack").ticks(3).expect_x(5.0);
    run.fire("attack").tick().expect_x(3.0);

    // Smoothstep: 3w² − 2w³ of the linear weight.
    let mut run = Run::new(&one_shot(FadeCurve::Smooth, &[]));
    run.fire("attack").tick().expect_x(3.0);
    run.ticks(4).expect_x(1.0 + 4.0 * 0.843_75);
    run.ticks(2).expect_x(1.0 + 4.0 * 0.156_25);

    // A bone filter: only the arm takes the shot; the hip keeps the base.
    let mut run = Run::new(&one_shot(FadeCurve::Linear, &["arm"]));
    run.fire("attack").tick();
    run.expect_x(1.0);
    assert!(
        close(run.arm(), Vec3::new(2.5, 0.5, 0.0), EPS),
        "half way from rest (0, 1, 0) to (5, 0, 0): {}",
        run.arm()
    );
    run.tick();
    run.expect_x(1.0);
    assert!(
        close(run.arm(), Vec3::new(5.0, 0.0, 0.0), EPS),
        "{}",
        run.arm()
    );
}

#[test]
fn time_scale_node_scales_playback_rate() {
    let g = graph(
        &[("speed", Parameter::Float(1.0))],
        vec![
            ("clip", clip_node("ramp", false)),
            (
                "root",
                AnimNode::TimeScale {
                    input: "clip".into(),
                    scale: "speed".into(),
                },
            ),
        ],
        "root",
    );
    let mut run = Run::new(&g);
    run.tick().expect_x(0.125);
    run.float("speed", 2.0).ticks(2).expect_x(0.625);
    run.float("speed", 0.5).ticks(2).expect_x(0.75);
    run.float("speed", 0.0).ticks(3).expect_x(0.75);
    run.float("speed", -1.0).tick().expect_x(0.625);
}

#[test]
fn transition_node_switches_input_with_xfade_and_reset() {
    let g = graph(
        &[("pick", Parameter::Int(0))],
        vec![
            ("ra", clip_node("ramp", true)),
            ("rb", clip_node("ramp10", true)),
            (
                "root",
                AnimNode::Transition {
                    inputs: vec![
                        TransitionInput {
                            node: "ra".into(),
                            reset: true,
                            break_loop_at_end: false,
                            auto_advance: false,
                        },
                        TransitionInput {
                            node: "rb".into(),
                            reset: false,
                            break_loop_at_end: false,
                            auto_advance: false,
                        },
                    ],
                    select: "pick".into(),
                    xfade: 0.25,
                    curve: FadeCurve::Linear,
                    allow_transition_to_self: false,
                    request: None,
                },
            ),
        ],
        "root",
    );
    let mut run = Run::new(&g);
    for x in [0.125, 0.25, 0.375, 0.5] {
        run.tick().expect_x(x);
    }
    // To rb (never played, so at 0): both advance, half way through the 0.25 s fade.
    run.int("pick", 1).tick().expect_x((0.625 + 10.125) / 2.0);
    run.tick().expect_x(10.25);
    // Back to ra, which resets.
    run.int("pick", 0).tick().expect_x((10.375 + 0.125) / 2.0);
    run.tick().expect_x(0.25);
    // To rb, which doesn't reset: it continues from 0.375.
    run.int("pick", 1).tick().expect_x((0.375 + 10.5) / 2.0);
    // An input that doesn't exist is ignored.
    run.int("pick", 7).tick().expect_x(10.625);
    run.int("pick", -1).tick().expect_x(10.75);
}

/// States `a`..`h`, `y` and `z` (hip at a distinct x each), joined so that several paths tie.
fn travel_graph() -> AnimGraph {
    let states = ["a", "b", "c", "d", "e", "f", "g", "h", "y", "z"];
    let mut nodes: Vec<(&str, AnimNode)> = Vec::new();
    let names: Vec<String> = states.iter().map(|s| format!("{s}_clip")).collect();
    let clip_for = [
        "one", "three", "five", "ten", "ramp", "ramp10", "ramp100", "short", "still", "turn",
    ];
    for (name, clip) in names.iter().zip(clip_for) {
        nodes.push((name.as_str(), clip_node(clip, true)));
    }
    let t = |from: &str, to: &str, priority: u32| StateTransition {
        priority,
        ..transition(from, to)
    };
    let transitions = vec![
        t("a", "b", 1),
        t("b", "c", 1),
        t("c", "d", 1),
        StateTransition {
            advance: AdvanceMode::Disabled,
            ..t("a", "c", 1)
        },
        t("a", "f", 1),
        t("f", "d", 1),
        t("a", "e", 1),
        t("e", "d", 1),
        t("a", "g", 0),
        t("g", "d", 1),
        t("f", "h", 1),
        t("e", "h", 1),
        t("d", "a", 1),
        t("h", "a", 1),
        t("a", "z", 1),
        t("z", "y", 1),
    ];
    let state_list: Vec<(&str, &str)> = states
        .iter()
        .zip(&names)
        .map(|(s, n)| (*s, n.as_str()))
        .collect();
    nodes.push(("moves", machine(&state_list, "a", transitions)));
    graph(&[], nodes, "moves")
}

#[test]
fn state_machine_travel_finds_shortest_transition_path() {
    let mut run = Run::new(&travel_graph());
    run.tick();
    assert_eq!(run.state_of("moves"), Some("a"));
    // a → d: a→b→c→d is 3 steps and a→c is disabled; a→f→d, a→e→d and a→g→d tie at 2,
    // and a→g has the lowest priority number.
    run.travel("moves", "d").tick();
    assert!(
        run.player.travel.is_empty(),
        "travel requests clear after the evaluation"
    );
    assert_eq!(run.state_of("moves"), Some("g"));
    run.tick();
    assert_eq!(run.state_of("moves"), Some("d"));
    run.tick();
    assert_eq!(
        run.state_of("moves"),
        Some("d"),
        "travel stops at its target"
    );
    run.travel("moves", "a").tick();
    assert_eq!(run.state_of("moves"), Some("a"));
    // a → h: a→f→h and a→e→h tie on length and priority; a→f comes first in the file.
    run.travel("moves", "h").tick();
    assert_eq!(run.state_of("moves"), Some("f"));
    run.tick();
    assert_eq!(run.state_of("moves"), Some("h"));
    // h → y: through a and z.
    run.travel("moves", "y").ticks(3);
    assert_eq!(run.state_of("moves"), Some("y"));
    // y has no way out: travel teleports, as Godot's does.
    run.travel("moves", "b").tick();
    assert_eq!(run.state_of("moves"), Some("b"));
    run.expect_x(3.0);
    // An unknown state is ignored.
    run.travel("moves", "nowhere").tick();
    assert_eq!(run.state_of("moves"), Some("b"));
}

/// `a` (hip at 1) and `b` (hip at 3); `go` fades a→b over 0.5 s, `back` fades b→a smoothly.
fn fading_graph() -> AnimGraph {
    graph(
        &[
            ("go", Parameter::Bool(false)),
            ("back", Parameter::Bool(false)),
        ],
        vec![
            ("one", clip_node("one", true)),
            ("three", clip_node("three", true)),
            (
                "moves",
                machine(
                    &[("a", "one"), ("b", "three")],
                    "a",
                    vec![
                        StateTransition {
                            xfade: 0.5,
                            ..auto("a", "b", Some("go"))
                        },
                        StateTransition {
                            xfade: 0.5,
                            curve: FadeCurve::Smooth,
                            ..auto("b", "a", Some("back"))
                        },
                    ],
                ),
            ),
        ],
        "moves",
    )
}

#[test]
fn transition_xfade_blends_over_configured_time() {
    let mut run = Run::new(&fading_graph());
    run.tick().expect_x(1.0);
    run.flag("go", true);
    for x in [1.5, 2.0, 2.5, 3.0, 3.0] {
        run.tick().expect_x(x);
    }
    assert_eq!(run.state_of("moves"), Some("b"));
    // Smoothstep over 0.5 s: at 0.125 s the weight is 3(¼)² − 2(¼)³ = 0.15625.
    run.flag("go", false).flag("back", true).tick();
    run.expect_x(3.0 - 2.0 * 0.156_25);

    // A transition taken mid-fade interrupts it: the old fade's source is dropped (Godot 4).
    let mut run = Run::new(&fading_graph());
    run.flag("go", true).ticks(2).expect_x(2.0);
    run.flag("go", false).flag("back", true).tick();
    assert_eq!(run.state_of("moves"), Some("a"));
    run.expect_x(3.0 - 2.0 * 0.156_25);
}

fn at_end_graph(looping: bool, switch: SwitchMode) -> AnimGraph {
    at_end_graph_breaking(looping, switch, true)
}

/// `a` (the 0.5 s `short` ramp) to `b` (hip at 10), `Auto`, with `switch` and `break_loop_at_end`.
fn at_end_graph_breaking(looping: bool, switch: SwitchMode, break_loop_at_end: bool) -> AnimGraph {
    graph(
        &[],
        vec![
            ("short", clip_node("short", looping)),
            ("ten", clip_node("ten", true)),
            (
                "moves",
                machine(
                    &[("a", "short"), ("b", "ten")],
                    "a",
                    vec![StateTransition {
                        switch,
                        break_loop_at_end,
                        ..auto("a", "b", None)
                    }],
                ),
            ),
        ],
        "moves",
    )
}

#[test]
fn at_end_switch_mode_waits_for_clip_end() {
    // `short` is a 0.5 s ramp: hip x shows its time.
    let mut run = Run::new(&at_end_graph(false, SwitchMode::AtEnd));
    for x in [0.125, 0.25, 0.375, 0.5] {
        run.tick().expect_x(x);
        assert_eq!(run.state_of("moves"), Some("a"));
    }
    run.tick().expect_x(10.0);
    assert_eq!(run.state_of("moves"), Some("b"));

    // A looping state ends when it wraps (`break_loop_at_end`'s default, Unreal's).
    let mut run = Run::new(&at_end_graph(true, SwitchMode::AtEnd));
    for x in [0.125, 0.25, 0.375, 0.0] {
        run.tick().expect_x(x);
    }
    assert_eq!(run.state_of("moves"), Some("a"));
    run.tick().expect_x(10.0);

    // Immediate doesn't wait.
    let mut run = Run::new(&at_end_graph(false, SwitchMode::Immediate));
    run.tick().expect_x(10.0);
}

#[test]
fn sync_switch_mode_seeks_to_the_current_position() {
    let g = |switch: SwitchMode, reset: bool| {
        graph(
            &[("go", Parameter::Bool(false))],
            vec![
                ("ramp", clip_node("ramp", true)),
                ("ramp100", clip_node("ramp100", true)),
                (
                    "moves",
                    machine(
                        &[("a", "ramp"), ("b", "ramp100")],
                        "a",
                        vec![
                            StateTransition {
                                switch,
                                reset,
                                ..auto("a", "b", Some("go"))
                            },
                            auto("b", "a", Some("back")),
                        ],
                    ),
                ),
            ],
            "moves",
        )
    };
    let with_back = |mut g: AnimGraph| {
        g.parameters.insert("back".into(), Parameter::Bool(false));
        g
    };
    // Sync: b starts at a's position (0.375), then advances this tick.
    let mut run = Run::new(&with_back(g(SwitchMode::Sync, true)));
    run.ticks(3).expect_x(0.375);
    run.flag("go", true).tick().expect_x(100.5);
    // Immediate with reset starts b from 0.
    let mut run = Run::new(&with_back(g(SwitchMode::Immediate, true)));
    run.ticks(3).flag("go", true).tick().expect_x(100.125);
    // Without reset, b continues from where it was: a second visit shows it.
    let mut run = Run::new(&with_back(g(SwitchMode::Immediate, false)));
    run.flag("go", true).ticks(2).expect_x(100.25);
    run.flag("go", false)
        .flag("back", true)
        .tick()
        .expect_x(0.125);
    run.flag("back", false)
        .flag("go", true)
        .tick()
        .expect_x(100.375);
}

#[test]
fn transition_allowed_is_not_transition_taken() {
    let g = graph(
        &[
            ("go", Parameter::Bool(true)),
            ("never", Parameter::Bool(false)),
        ],
        vec![
            ("one", clip_node("one", true)),
            ("three", clip_node("three", true)),
            ("five", clip_node("five", true)),
            ("ten", clip_node("ten", true)),
            (
                "moves",
                machine(
                    &[("a", "one"), ("b", "three"), ("c", "five"), ("d", "ten")],
                    "a",
                    vec![
                        StateTransition {
                            condition: Some("go".into()),
                            ..transition("a", "b")
                        },
                        auto("a", "c", Some("never")),
                        StateTransition {
                            advance: AdvanceMode::Disabled,
                            ..auto("a", "d", None)
                        },
                        transition("b", "d"),
                        transition("c", "a"),
                        transition("d", "a"),
                    ],
                ),
            ),
        ],
        "moves",
    );
    let mut run = Run::new(&g);
    run.ticks(5).expect_x(1.0);
    assert_eq!(
        run.state_of("moves"),
        Some("a"),
        "an enabled transition with a true condition is only for travel, and a disabled \
         auto transition is never taken"
    );
    // Travel to d avoids the disabled a→d.
    run.travel("moves", "d").tick();
    assert_eq!(run.state_of("moves"), Some("b"));
    run.tick();
    assert_eq!(run.state_of("moves"), Some("d"));
    run.travel("moves", "a").tick();
    run.flag("never", true).tick();
    assert_eq!(
        run.state_of("moves"),
        Some("c"),
        "an auto transition whose condition holds"
    );
}

#[test]
fn triggers_and_travel_requests_clear_after_every_evaluation() {
    let g = graph(
        &[("jump", Parameter::Trigger)],
        vec![
            ("short", clip_node("short", false)),
            ("one", clip_node("one", true)),
            ("three", clip_node("three", true)),
            (
                "moves",
                machine(
                    &[("a", "short"), ("b", "one"), ("c", "three")],
                    "a",
                    vec![
                        StateTransition {
                            switch: SwitchMode::AtEnd,
                            ..auto("a", "b", Some("jump"))
                        },
                        auto("b", "c", Some("jump")),
                        transition("c", "a"),
                    ],
                ),
            ),
        ],
        "moves",
    );
    let mut run = Run::new(&g);
    // Fired before `a` ends: not taken, and gone by the time `a` ends.
    run.fire("jump").tick();
    assert!(run.player.triggers.is_empty());
    run.ticks(6);
    assert_eq!(
        run.state_of("moves"),
        Some("a"),
        "a cleared trigger never fires later"
    );
    run.fire("jump").tick();
    assert_eq!(run.state_of("moves"), Some("b"));
    run.ticks(3);
    assert_eq!(
        run.state_of("moves"),
        Some("b"),
        "one trigger takes one transition"
    );
    run.fire("jump").fire("unknown").tick();
    assert_eq!(run.state_of("moves"), Some("c"));
    assert!(run.player.triggers.is_empty());
    run.travel("nobody", "a").tick();
    assert!(
        run.player.travel.is_empty(),
        "requests for unknown machines clear too"
    );
}

#[test]
fn invalid_graph_errors_name_the_node() {
    let unknown_clip = graph(&[], vec![("walk", clip_node("missing", true))], "walk");
    let e = bind(&unknown_clip).unwrap_err().to_string();
    assert!(e.contains("\"walk\"") && e.contains("missing"), "{e}");

    let unknown_state = graph(
        &[],
        vec![
            ("one", clip_node("one", true)),
            (
                "moves",
                machine(&[("a", "one")], "a", vec![transition("a", "nowhere")]),
            ),
        ],
        "moves",
    );
    let e = bind(&unknown_state).unwrap_err().to_string();
    assert!(e.contains("\"moves\"") && e.contains("nowhere"), "{e}");

    let cycle = graph(
        &[("t", Parameter::Float(1.0))],
        vec![
            (
                "x",
                AnimNode::TimeScale {
                    input: "y".into(),
                    scale: "t".into(),
                },
            ),
            (
                "y",
                AnimNode::TimeScale {
                    input: "x".into(),
                    scale: "t".into(),
                },
            ),
        ],
        "x",
    );
    let e = bind(&cycle).unwrap_err().to_string();
    assert!(e.contains("cycle") && e.contains("x -> y -> x"), "{e}");
}

#[test]
fn filter_bones_the_skeleton_lacks_are_reported() {
    let bound = bind(&one_shot(FadeCurve::Linear, &["arm", "tail", "wing"])).unwrap();
    assert_eq!(bound.unmatched(), ["tail", "wing"]);
}

#[test]
fn a_state_of_the_wrong_size_is_reset() {
    let mut run = Run::new(&fading_graph());
    run.flag("go", true).ticks(6);
    assert_eq!(run.state_of("moves"), Some("b"));
    run.state = AnimGraphState::default();
    run.flag("go", false).tick().expect_x(1.0);
    assert_eq!(
        run.state_of("moves"),
        Some("a"),
        "an empty state restarts the graph"
    );
}

#[test]
fn a_corrupt_state_is_reset_not_trusted() {
    let g = graph(
        &[("pick", Parameter::Int(0))],
        vec![
            ("ra", clip_node("ramp", true)),
            (
                "root",
                AnimNode::Transition {
                    inputs: vec![TransitionInput {
                        node: "ra".into(),
                        reset: true,
                        break_loop_at_end: false,
                        auto_advance: false,
                    }],
                    select: "pick".into(),
                    xfade: 0.25,
                    curve: FadeCurve::Linear,
                    allow_transition_to_self: false,
                    request: None,
                },
            ),
        ],
        "root",
    );
    let mut run = Run::new(&g);
    run.ticks(2).expect_x(0.25);
    run.state.nodes[1].current = 99;
    run.state.nodes[1].previous = Some(7);
    run.state.nodes[0].time = f32::NAN;
    run.tick().expect_x(0.125);
    assert_eq!(run.state.nodes[1].current, 0);
    assert_eq!(run.state.nodes[1].previous, None);

    let mut run = Run::new(&travel_graph());
    // Nodes in name order: a_clip..h_clip (0–7), moves (8), y_clip, z_clip.
    let moves = 8;
    run.state.nodes[moves].path = vec![500];
    run.state.nodes[moves].via = Some(400);
    run.tick();
    assert_eq!(run.state_of("moves"), Some("a"));
}

/// Godot `Curve` points (unequal spacing and tangents, starting after 0 so it holds there).
fn fade_points() -> Vec<CurvePoint> {
    vec![
        CurvePoint {
            x: 0.1,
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

fn fade_out_points() -> Vec<CurvePoint> {
    vec![
        CurvePoint {
            x: 0.0,
            y: 0.0,
            left: 0.0,
            right: 3.0,
        },
        CurvePoint {
            x: 0.6,
            y: 0.9,
            left: 0.2,
            right: 0.2,
        },
        CurvePoint {
            x: 1.0,
            y: 1.0,
            left: 0.0,
            right: 0.0,
        },
    ]
}

/// The same points as M12's keyed curve (cubic, user slopes), which owns the Hermite.
fn anim_curve(points: &[CurvePoint]) -> Curve {
    Curve::new(
        points
            .iter()
            .map(|p| CurveKey {
                x: p.x,
                value: p.y,
                interp: Interp::Cubic,
                tangent: Tangent::User(p.left, p.right),
            })
            .collect(),
    )
    .unwrap()
}

#[test]
fn unit_curve_fade_wraps_the_anim_curve() {
    let (fade_in, fade_out) = (anim_curve(&fade_points()), anim_curve(&fade_out_points()));

    // One-shot (base x 1, shot x 5, 1 s; fade in 0.25, out 0.5): x = 1 + 4 · weight, the fade-in
    // curve while fading in, the fade-out curve while fading out.
    let mut g = one_shot(FadeCurve::Linear, &[]);
    if let Some(AnimNode::OneShot {
        fade_in_curve,
        fade_out_curve,
        ..
    }) = g.nodes.get_mut("root")
    {
        *fade_in_curve = FadeCurve::Curve(fade_points());
        *fade_out_curve = FadeCurve::Curve(fade_out_points());
    }
    let mut run = Run::new(&g);
    run.fire("attack")
        .tick()
        .expect_x(1.0 + 4.0 * fade_in.sample(0.5));
    run.tick().expect_x(5.0);
    run.ticks(3).expect_x(1.0 + 4.0 * fade_out.sample(0.75));
    run.tick().expect_x(1.0 + 4.0 * fade_out.sample(0.5));
    run.tick().expect_x(1.0 + 4.0 * fade_out.sample(0.25));
    run.tick().expect_x(1.0);

    // A transition node's cross-fade (one → five over 0.5 s).
    let g = graph(
        &[("pick", Parameter::Int(0))],
        vec![
            ("a", clip_node("one", true)),
            ("b", clip_node("five", true)),
            (
                "root",
                AnimNode::Transition {
                    inputs: ["a", "b"]
                        .map(|n| TransitionInput {
                            node: n.into(),
                            reset: true,
                            break_loop_at_end: false,
                            auto_advance: false,
                        })
                        .to_vec(),
                    select: "pick".into(),
                    xfade: 0.5,
                    curve: FadeCurve::Curve(fade_points()),
                    allow_transition_to_self: false,
                    request: None,
                },
            ),
        ],
        "root",
    );
    let mut run = Run::new(&g);
    run.tick().expect_x(1.0);
    run.int("pick", 1);
    for progress in [0.25, 0.5, 0.75] {
        run.tick().expect_x(1.0 + 4.0 * fade_in.sample(progress));
    }
    run.tick().expect_x(5.0);

    // A state machine transition's cross-fade (one → three over 0.5 s).
    let mut g = fading_graph();
    if let Some(AnimNode::StateMachine { transitions, .. }) = g.nodes.get_mut("moves") {
        transitions[0].curve = FadeCurve::Curve(fade_out_points());
    }
    let mut run = Run::new(&g);
    run.tick().flag("go", true);
    for progress in [0.25, 0.5, 0.75] {
        run.tick().expect_x(1.0 + 2.0 * fade_out.sample(progress));
    }
    run.tick().expect_x(3.0);
}

/// A one-shot of the looping `shot` clip (1 s, x 5) over `one` (x 1), fading in 0.25 s and out
/// 0.5 s, with `break_loop_at_end`.
fn looping_shot(break_loop_at_end: bool) -> AnimGraph {
    let mut g = one_shot(FadeCurve::Linear, &[]);
    g.nodes.insert("swing".into(), clip_node("shot", true));
    if let Some(AnimNode::OneShot {
        break_loop_at_end: b,
        ..
    }) = g.nodes.get_mut("root")
    {
        *b = break_loop_at_end;
    }
    g
}

#[test]
fn break_loop_at_end_waits_for_the_loop_end_only_when_set() {
    // State machine `AtEnd` from a looping state (the 0.5 s `short` ramp): without the flag the
    // wraps never end it (Godot's default); with it the first wrap does.
    let mut run = Run::new(&at_end_graph_breaking(true, SwitchMode::AtEnd, false));
    run.ticks(4).expect_x(0.0);
    run.ticks(12);
    assert_eq!(run.state_of("moves"), Some("a"), "a loop never ends");
    let mut run = Run::new(&at_end_graph_breaking(true, SwitchMode::AtEnd, true));
    run.ticks(5).expect_x(10.0);
    assert_eq!(run.state_of("moves"), Some("b"));
    // A clip that doesn't loop ends at its end either way.
    let mut run = Run::new(&at_end_graph_breaking(false, SwitchMode::AtEnd, false));
    run.ticks(5).expect_x(10.0);

    // One-shot of a looping clip: without the flag it never fades out or ends.
    let mut run = Run::new(&looping_shot(false));
    run.fire("attack").tick().expect_x(3.0);
    for _ in 0..24 {
        run.tick().expect_x(5.0);
    }
    // With it, it fades out before the wrap and ends on it, like a clip that doesn't loop.
    let mut run = Run::new(&looping_shot(true));
    run.fire("attack").tick().expect_x(3.0);
    for x in [5.0, 5.0, 5.0, 4.0, 3.0, 2.0, 1.0, 1.0] {
        run.tick().expect_x(x);
    }

    // A transition input's flag is for auto-advance (13.4): it doesn't end the node's looping
    // playback for the machine above it, whose own flag decides.
    let pick = |input_breaks: bool, machine_breaks: bool| {
        graph(
            &[("pick", Parameter::Int(0))],
            vec![
                ("short", clip_node("short", true)),
                ("ten", clip_node("ten", true)),
                (
                    "inputs",
                    AnimNode::Transition {
                        inputs: vec![TransitionInput {
                            node: "short".into(),
                            reset: true,
                            break_loop_at_end: input_breaks,
                            auto_advance: false,
                        }],
                        select: "pick".into(),
                        xfade: 0.0,
                        curve: FadeCurve::Linear,
                        allow_transition_to_self: false,
                        request: None,
                    },
                ),
                (
                    "moves",
                    machine(
                        &[("a", "inputs"), ("b", "ten")],
                        "a",
                        vec![StateTransition {
                            switch: SwitchMode::AtEnd,
                            break_loop_at_end: machine_breaks,
                            ..auto("a", "b", None)
                        }],
                    ),
                ),
            ],
            "moves",
        )
    };
    let mut run = Run::new(&pick(true, false));
    run.ticks(16);
    assert_eq!(run.state_of("moves"), Some("a"));
    let mut run = Run::new(&pick(false, true));
    run.ticks(5).expect_x(10.0);
}

#[test]
fn overlapping_fades_tie_goes_to_the_fade_in_curve() {
    // The 0.5 s `short` ramp shot (hip x = its time) over `one` (x 1), fading in and out over
    // 0.5 s: at 0.25 s both ramps are exactly 0.5. The fade-in curve shapes the tie (13.1's rule;
    // the 13.0 oracle's overlap case decides it against Godot).
    let (fade_in, fade_out) = (anim_curve(&fade_points()), anim_curve(&fade_out_points()));
    assert_ne!(
        fade_in.sample(0.5),
        fade_out.sample(0.5),
        "the curves differ"
    );
    let mut g = one_shot(FadeCurve::Linear, &[]);
    g.nodes.insert("swing".into(), clip_node("short", false));
    if let Some(AnimNode::OneShot {
        fade_in: fi,
        fade_out: fo,
        fade_in_curve,
        fade_out_curve,
        ..
    }) = g.nodes.get_mut("root")
    {
        (*fi, *fo) = (0.5, 0.5);
        *fade_in_curve = FadeCurve::Curve(fade_points());
        *fade_out_curve = FadeCurve::Curve(fade_out_points());
    }
    let mut run = Run::new(&g);
    run.fire("attack").tick();
    run.tick()
        .expect_x(1.0 + (0.25 - 1.0) * fade_in.sample(0.5));
}

/// A machine whose `mix` state is `blend` over `inputs` (of the non-looping `long` (`ramp`, 2 s),
/// `short` (0.5 s) and `medium` (`one`, 1 s)), with an `AtEnd` transition to `after` (the `ten`
/// hold).
fn pass_through_graph(
    blend: AnimNode,
    inputs: &[&str],
    parameters: &[(&str, Parameter)],
) -> AnimGraph {
    let clips = [("long", "ramp"), ("short", "short"), ("medium", "one")];
    let mut nodes: Vec<(&str, AnimNode)> = clips
        .into_iter()
        .filter(|(node, _)| inputs.contains(node))
        .map(|(node, clip)| (node, clip_node(clip, false)))
        .collect();
    nodes.push(("blend", blend));
    nodes.push(("after", clip_node("ten", true)));
    nodes.push((
        "moves",
        machine(
            &[("mix", "blend"), ("after", "after")],
            "mix",
            vec![StateTransition {
                switch: SwitchMode::AtEnd,
                ..auto("mix", "after", None)
            }],
        ),
    ));
    graph(parameters, nodes, "moves")
}

/// The tick on which the machine leaves `mix` (1-based), within `limit` ticks.
fn switch_tick(run: &mut Run, limit: usize) -> Option<usize> {
    (1..=limit).find(|_| run.tick().state_of("moves") == Some("after"))
}

#[test]
fn blend_playback_passes_through_like_godot() {
    // Blend2 reports `b`'s playback above an amount of 0.5, else `a`'s (Godot's pass-through): at
    // 0.8 the 0.5 s `short` ends on tick 4 and the machine switches on tick 5; at 0.2 the 2 s
    // `long` ends on tick 16 and it switches on tick 17. The oracle case
    // `blend_playback_pass_through` checks the same against Godot.
    let blend2 = AnimNode::Blend2 {
        a: "long".into(),
        b: "short".into(),
        amount: "amount".into(),
        filter: vec![],
    };
    // At exactly 0.5 `a` wins (`w > 0.5` picks `b`): `long` ends on tick 16.
    for (amount, tick) in [(0.8, 5), (0.2, 17), (0.5, 17)] {
        let mut run = Run::new(&pass_through_graph(
            blend2.clone(),
            &["long", "short"],
            &[("amount", Parameter::Float(amount))],
        ));
        assert_eq!(switch_tick(&mut run, 40), Some(tick), "Blend2 at {amount}");
    }

    // BlendN reports its heaviest input's playback: `short` (0.5 s) at weights 0.2/0.5/0.3, then
    // `medium` (1 s, ends on tick 8) at 0.2/0.3/0.5.
    let blend_n = AnimNode::BlendN {
        inputs: vec!["long".into(), "short".into(), "medium".into()],
        weights: vec!["w0".into(), "w1".into(), "w2".into()],
    };
    // Equal heaviest weights: the first of them wins (`long` at 0.4/0.4/0.2, `short` at
    // 0.2/0.4/0.4).
    let cases = [
        ([0.2, 0.5, 0.3], 5),
        ([0.2, 0.3, 0.5], 9),
        ([0.4, 0.4, 0.2], 17),
        ([0.2, 0.4, 0.4], 5),
    ];
    for (weights, tick) in cases {
        let parameters = [
            ("w0", Parameter::Float(weights[0])),
            ("w1", Parameter::Float(weights[1])),
            ("w2", Parameter::Float(weights[2])),
        ];
        let inputs = ["long", "short", "medium"];
        let mut run = Run::new(&pass_through_graph(blend_n.clone(), &inputs, &parameters));
        assert_eq!(
            switch_tick(&mut run, 40),
            Some(tick),
            "BlendN at {weights:?}"
        );
    }
}

/// `a` (the 0.5 s `short` ramp) to `b` (hip at 10): `AtEnd`, `Auto`, a 0.25 s cross-fade.
fn at_end_fading(looping: bool, break_loop_at_end: bool, trigger_time: Option<f32>) -> AnimGraph {
    graph(
        &[],
        vec![
            ("short", clip_node("short", looping)),
            ("ten", clip_node("ten", true)),
            (
                "moves",
                machine(
                    &[("a", "short"), ("b", "ten")],
                    "a",
                    vec![StateTransition {
                        switch: SwitchMode::AtEnd,
                        xfade: 0.25,
                        break_loop_at_end,
                        trigger_time,
                        ..auto("a", "b", None)
                    }],
                ),
            ),
        ],
        "moves",
    )
}

#[test]
fn at_end_fires_a_crossfade_before_the_end() {
    // Default trigger time (none, or negative): the cross-fade, 0.25 s. After tick 2, 0.25 s is
    // left, so tick 3 takes the transition; the fade is half done while `a` plays on to 0.375,
    // and complete on tick 4, as `a` reaches its end (0.5).
    for (looping, trigger) in [(false, None), (true, None), (false, Some(-1.0))] {
        let mut run = Run::new(&at_end_fading(looping, true, trigger));
        run.tick().expect_x(0.125);
        run.tick().expect_x(0.25);
        assert_eq!(run.state_of("moves"), Some("a"));
        run.tick().expect_x(0.5 * 0.375 + 0.5 * 10.0);
        assert_eq!(run.state_of("moves"), Some("b"), "looping {looping}");
        run.tick().expect_x(10.0);
    }

    // An explicit trigger time of 0.125 s fires a tick later; the fade then overruns the end.
    let mut run = Run::new(&at_end_fading(false, true, Some(0.125)));
    run.ticks(3).expect_x(0.375);
    assert_eq!(run.state_of("moves"), Some("a"));
    run.tick().expect_x(0.5 * 0.5 + 0.5 * 10.0);
    assert_eq!(run.state_of("moves"), Some("b"));
    run.tick().expect_x(10.0);

    // A trigger time of 0 waits for the end itself, as before 13.1b.
    let mut run = Run::new(&at_end_fading(false, true, Some(0.0)));
    run.ticks(4).expect_x(0.5);
    assert_eq!(run.state_of("moves"), Some("a"));
    run.tick();
    assert_eq!(run.state_of("moves"), Some("b"));

    // A loop whose wrap doesn't count never comes near its end.
    let mut run = Run::new(&at_end_fading(true, false, None));
    run.ticks(12);
    assert_eq!(run.state_of("moves"), Some("a"));
}

#[test]
fn a_filtered_blend2_leaves_bones_outside_the_filter_at_its_first_input() {
    // `one` holds hip at x = 1 (arm at rest, (0, 1, 0)); `shot` holds hip and arm at x = 5.
    let g = graph(
        &[("amount", Parameter::Float(0.5))],
        vec![
            ("a", clip_node("one", true)),
            ("b", clip_node("shot", true)),
            (
                "root",
                AnimNode::Blend2 {
                    a: "a".into(),
                    b: "b".into(),
                    amount: "amount".into(),
                    filter: vec!["arm".into()],
                },
            ),
        ],
        "root",
    );
    let mut run = Run::new(&g);
    run.tick().expect_x(1.0);
    let arm = run.arm();
    assert!(
        close(arm, Vec3::new(2.5, 0.5, 0.0), EPS),
        "the arm is half way: {arm}"
    );
}

/// A traced evaluation (the editor's preview) plays exactly like a plain one, and its weights are
/// each node's share of the pose: 1 at the root, split across a cross-fade and a blend.
#[test]
fn traced_evaluation_reports_weights_and_changes_nothing() {
    let seed = concordia_anim::GraphSeed::new([0; 32], FILE.parse().unwrap());
    let mut plain = Run::new(&fading_graph());
    let mut traced = Run::new(&fading_graph());
    let names = traced.graph.node_names().to_vec();
    assert_eq!(names, ["moves", "one", "three"]);
    let mut shares = Vec::new();
    for tick in 0..8 {
        let go = tick >= 2;
        plain.flag("go", go);
        traced.flag("go", go);
        let events = plain
            .graph
            .evaluate(
                DT,
                &seed,
                &mut plain.player,
                &mut plain.state,
                &plain.skeleton,
                &mut plain.pose,
            )
            .unwrap();
        let (traced_events, weights) = traced.graph.evaluate_traced(
            DT,
            &seed,
            &mut traced.player,
            &mut traced.state,
            &traced.skeleton,
            &mut traced.pose,
        );
        assert_eq!(events, traced_events, "tick {tick}");
        assert_eq!(plain.pose, traced.pose, "tick {tick}");
        assert_eq!(plain.state, traced.state, "tick {tick}");
        assert_eq!(plain.player, traced.player, "tick {tick}");
        assert_eq!(weights.len(), names.len());
        assert!(near(weights[0], 1.0, EPS), "the root is the whole pose");
        assert!(
            near(weights[1] + weights[2], 1.0, EPS),
            "tick {tick}: {weights:?}"
        );
        shares.push(weights[2]);
    }
    // Idle until `go`, then a 0.5 s cross-fade in 1/8 s ticks, then all "three".
    for (tick, want) in [0.0, 0.0, 0.25, 0.5, 0.75, 1.0, 1.0, 1.0]
        .iter()
        .enumerate()
    {
        assert!(near(shares[tick], *want, EPS), "tick {tick}: {shares:?}");
    }

    let mut blend = Run::new(&blend2("one", "three"));
    blend.float("amount", 0.25);
    let (_, weights) = blend.graph.evaluate_traced(
        DT,
        &seed,
        &mut blend.player,
        &mut blend.state,
        &blend.skeleton,
        &mut blend.pose,
    );
    assert_eq!(blend.graph.node_names(), ["a", "b", "root"]);
    for (got, want) in weights.iter().zip([0.75, 0.25, 1.0]) {
        assert!(near(*got, want, EPS), "{weights:?}");
    }
}

fn near(a: f32, b: f32, eps: f32) -> bool {
    (a - b).abs() <= eps
}
