//! M13 13.7: the `TimeSeek` node (Godot's `AnimationNodeTimeSeek`). A request ≥ 0 lands its input
//! subtree exactly there on that tick, once, and the evaluator writes −1 back; `explicit_elapse`
//! fires the events between the old and new times (Unreal's explicit-time players without
//! teleport), and a teleport fires none. dt = 1/8 s; `ramp`'s `hip` x is its playback time.

mod common;

use std::collections::BTreeMap;

use common::joint;
use concordia_anim::{
    AnimGraphPlayer, AnimGraphState, AnimLibrary, BoundClip, BoundGraph, Pose, Skeleton,
    graph_report,
};
use concordia_assets::{
    AnimGraph, AnimNode, AssetRef, Channel, ChannelPath, ClipData, ClipEvent, Interpolation,
    Parameter, StateTransition, TransitionInput,
};
use concordia_core::math::Vec3;

const DT: f32 = 0.125;
const EPS: f32 = 1e-5;
const FILE: &str = "018bcfe5-6800-7000-a424-6c55076b137f";
const IDLE: f32 = -1.0;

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

/// A 2 s clip whose `hip` x is `offset` + its playback time, with events a, b, c, d at 0.25, 0.5,
/// 1 and 1.5 s.
fn ramp(name: &str, offset: f32) -> ClipData {
    ClipData {
        name: name.to_owned(),
        duration: 2.0,
        frame_rate: None,
        channels: vec![Channel {
            target: FILE.parse().unwrap(),
            target_name: "hip".into(),
            path: ChannelPath::Translation,
            interpolation: Interpolation::Linear,
            times: vec![0.0, 2.0],
            values: vec![offset, 0.0, 0.0, offset + 2.0, 0.0, 0.0],
        }],
        events: [(0.25, "a"), (0.5, "b"), (1.0, "c"), (1.5, "d")]
            .into_iter()
            .map(|(time, name)| ClipEvent {
                time,
                name: name.into(),
            })
            .collect(),
        properties: Vec::new(),
    }
}

/// A zero-length clip holding `hip` at x = 7.
fn still() -> ClipData {
    ClipData {
        name: "still".into(),
        duration: 0.0,
        frame_rate: None,
        channels: vec![Channel {
            target: FILE.parse().unwrap(),
            target_name: "hip".into(),
            path: ChannelPath::Translation,
            interpolation: Interpolation::Linear,
            times: vec![0.0],
            values: vec![7.0, 0.0, 0.0],
        }],
        events: Vec::new(),
        properties: Vec::new(),
    }
}

fn clips() -> BTreeMap<AssetRef, ClipData> {
    [ramp("ramp", 0.0), ramp("ramp10", 10.0), still()]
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

fn time_seek(input: &str, explicit_elapse: bool) -> AnimNode {
    AnimNode::TimeSeek {
        input: input.into(),
        seek_request: "seek".into(),
        explicit_elapse,
    }
}

fn graph(parameters: &[(&str, Parameter)], nodes: Vec<(&str, AnimNode)>, root: &str) -> AnimGraph {
    AnimGraph {
        parameters: parameters
            .iter()
            .map(|(n, p)| ((*n).to_owned(), *p))
            .collect(),
        nodes: nodes.into_iter().map(|(n, d)| (n.to_owned(), d)).collect(),
        root: root.to_owned(),
        ..AnimGraph::default()
    }
}

/// `root` = TimeSeek(`seek`) over one ramp clip.
fn seek_over_clip(explicit_elapse: bool, looping: bool, default: f32) -> AnimGraph {
    graph(
        &[("seek", Parameter::Float(default))],
        vec![
            ("root", time_seek("walk", explicit_elapse)),
            ("walk", clip_node("ramp", looping)),
        ],
        "root",
    )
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
        let skeleton = skeleton();
        let clips = clips();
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

    /// One tick: `hip`'s x and the events fired (name, weight).
    fn tick(&mut self) -> (f32, Vec<(String, f32)>) {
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
        (
            self.pose.bones[0].translation.x,
            events.into_iter().map(|e| (e.name, e.weight)).collect(),
        )
    }

    fn x(&mut self) -> f32 {
        self.tick().0
    }

    fn fired(&mut self) -> Vec<String> {
        self.tick().1.into_iter().map(|(name, _)| name).collect()
    }

    fn request(&mut self, at: f32) {
        self.player.floats.insert("seek".into(), at);
    }

    fn pending(&self) -> Option<f32> {
        self.player.floats.get("seek").copied()
    }
}

fn close(got: f32, want: f32, what: &str) {
    assert!((got - want).abs() < EPS, "{what}: {got} vs {want}");
}

#[test]
fn time_seek_seeks_once_then_plays_on() {
    let mut run = Run::new(&seek_over_clip(true, true, IDLE));
    close(run.x(), 0.125, "tick 1 plays");
    close(run.x(), 0.25, "tick 2 plays");
    run.request(1.5);
    close(
        run.x(),
        1.5,
        "the seek tick lands exactly on the request (no dt)",
    );
    close(run.x(), 1.625, "then plays on from there");
    close(run.x(), 1.75, "once: the request isn't repeated");

    // A looping input wraps a request past its end; one that doesn't loop holds its end.
    run.request(2.25);
    close(run.x(), 0.25, "a looping clip wraps the request");
    let mut held = Run::new(&seek_over_clip(true, false, IDLE));
    held.request(5.0);
    close(held.x(), 2.0, "a clip that doesn't loop clamps the request");
    close(held.x(), 2.0, "and holds its end");

    // The whole input subtree seeks: both inputs of a blend land on the request.
    let mut blend = Run::new(&graph(
        &[
            ("seek", Parameter::Float(IDLE)),
            ("mix", Parameter::Float(0.5)),
        ],
        vec![
            ("root", time_seek("both", true)),
            (
                "both",
                AnimNode::Blend2 {
                    a: "low".into(),
                    b: "high".into(),
                    amount: "mix".into(),
                    filter: Vec::new(),
                },
            ),
            ("low", clip_node("ramp", true)),
            ("high", clip_node("ramp10", true)),
        ],
        "root",
    ));
    close(blend.x(), 5.125, "half of 0.125 and 10.125");
    blend.request(1.0);
    close(blend.x(), 6.0, "both inputs at 1.0: half of 1 and 11");
    close(blend.x(), 6.125, "both play on");

    // Clips outside the TimeSeek don't seek.
    let mut outside = Run::new(&graph(
        &[
            ("seek", Parameter::Float(IDLE)),
            ("mix", Parameter::Float(0.5)),
        ],
        vec![
            (
                "root",
                AnimNode::Blend2 {
                    a: "sought".into(),
                    b: "free".into(),
                    amount: "mix".into(),
                    filter: Vec::new(),
                },
            ),
            ("sought", time_seek("low", true)),
            ("low", clip_node("ramp", true)),
            ("free", clip_node("ramp10", true)),
        ],
        "root",
    ));
    close(outside.x(), 5.125, "both play");
    outside.request(1.0);
    close(
        outside.x(),
        5.625,
        "half of 1.0 (sought) and of 10.25 (played on)",
    );
}

#[test]
fn negative_seek_request_is_idle() {
    let mut run = Run::new(&seek_over_clip(true, true, IDLE));
    close(run.x(), 0.125, "the default −1 is idle");
    for (i, idle) in [-1.0, -0.5, -0.0001, f32::NEG_INFINITY, f32::NAN]
        .into_iter()
        .enumerate()
    {
        run.request(idle);
        let want = 0.125 * (i + 2) as f32;
        close(run.x(), want, &format!("request {idle} plays on"));
        let left = run.pending().unwrap();
        assert!(
            left.to_bits() == idle.to_bits(),
            "an idle request {idle} is left as it was, not {left}"
        );
    }
    // −0.0 is ≥ 0 (as Godot's `>= 0` test): it seeks to the start.
    run.request(-0.0);
    close(run.x(), 0.0, "−0 seeks to 0");
}

#[test]
fn seek_request_is_reset_after_use() {
    let mut run = Run::new(&seek_over_clip(true, true, IDLE));
    run.x();
    run.request(0.75);
    close(run.x(), 0.75, "seeks");
    assert_eq!(
        run.pending(),
        Some(IDLE),
        "the player's request is reset to −1"
    );
    close(run.x(), 0.875, "and stays idle");
    assert_eq!(run.pending(), Some(IDLE));

    // A graph default ≥ 0 seeks on the first tick, then the written −1 overrides it.
    let mut first = Run::new(&seek_over_clip(true, true, 0.5));
    close(first.x(), 0.5, "the default seeks");
    assert_eq!(first.pending(), Some(IDLE));
    close(first.x(), 0.625, "once");

    // A TimeSeek that isn't played keeps its request until it is.
    let mut waiting = Run::new(&graph(
        &[
            ("seek", Parameter::Float(IDLE)),
            ("pick", Parameter::Int(0)),
        ],
        vec![
            (
                "root",
                AnimNode::Transition {
                    inputs: vec![
                        transition_input("other", true),
                        transition_input("sought", false),
                    ],
                    select: "pick".into(),
                    xfade: 0.0,
                    curve: Default::default(),
                    allow_transition_to_self: false,
                    request: None,
                },
            ),
            ("other", clip_node("ramp10", true)),
            ("sought", time_seek("walk", true)),
            ("walk", clip_node("ramp", true)),
        ],
        "root",
    ));
    close(waiting.x(), 10.125, "input 0 plays");
    waiting.request(1.25);
    close(waiting.x(), 10.25, "the TimeSeek isn't played");
    assert_eq!(waiting.pending(), Some(1.25), "so its request waits");
    waiting.player.ints.insert("pick".into(), 1);
    close(waiting.x(), 1.25, "played, it seeks");
    assert_eq!(waiting.pending(), Some(IDLE));
}

/// A transition input; the format's other fields keep their defaults.
fn transition_input(node: &str, reset: bool) -> TransitionInput {
    serde_json::from_value(serde_json::json!({"node": node, "reset": reset})).unwrap()
}

#[test]
fn explicit_elapse_controls_events_between_seeks() {
    for explicit in [true, false] {
        let what = |s: &str| format!("explicit_elapse {explicit}: {s}");
        let mut run = Run::new(&seek_over_clip(explicit, true, IDLE));
        assert!(
            run.fired().is_empty(),
            "{}",
            what("[0, 0.125) has no event")
        );

        // Forward, 0.125 → 1.25: [0.125, 1.25) holds a, b and c.
        run.request(1.25);
        let (x, events) = run.tick();
        close(x, 1.25, &what("seeks"));
        if explicit {
            assert_eq!(
                events,
                vec![("a".into(), 1.0), ("b".into(), 1.0), ("c".into(), 1.0)],
                "{}",
                what("the events between fire, in order, at full share")
            );
        } else {
            assert!(events.is_empty(), "{}", what("a teleport fires nothing"));
        }
        assert!(
            run.fired().is_empty(),
            "{}",
            what("[1.25, 1.375) has no event")
        );

        // Backward, 1.375 → 0.375: (0.375, 1.375] holds c then b, crossed in reverse.
        run.request(0.375);
        let fired = run.fired();
        if explicit {
            assert_eq!(fired, ["c", "b"], "{}", what("backward crosses in reverse"));
        } else {
            assert!(fired.is_empty(), "{}", what("a teleport fires nothing"));
        }

        // An event exactly at the request fires on the next tick, in both modes, once.
        run.request(1.5);
        let fired = run.fired();
        if explicit {
            assert_eq!(
                fired,
                ["b", "c"],
                "{}",
                what("[0.375, 1.5) excludes d at 1.5")
            );
        } else {
            assert!(fired.is_empty(), "{}", what("a teleport fires nothing"));
        }
        assert_eq!(
            run.fired(),
            ["d"],
            "{}",
            what("the next step starts at 1.5")
        );
    }

    // Seek events share the pose like any other: a TimeSeek under a half blend gives half.
    let mut shared = Run::new(&graph(
        &[
            ("seek", Parameter::Float(IDLE)),
            ("mix", Parameter::Float(0.5)),
        ],
        vec![
            (
                "root",
                AnimNode::Blend2 {
                    a: "free".into(),
                    b: "sought".into(),
                    amount: "mix".into(),
                    filter: Vec::new(),
                },
            ),
            ("free", clip_node("ramp10", true)),
            ("sought", time_seek("low", true)),
            ("low", clip_node("ramp", true)),
        ],
        "root",
    ));
    shared.tick();
    shared.request(0.375);
    let (_, events) = shared.tick();
    assert_eq!(
        events,
        vec![("a".to_owned(), 0.5)],
        "the seek's share is the blend's"
    );
}

#[test]
fn seek_tick_takes_no_time_below_the_time_seek() {
    // A cross-fade under the TimeSeek doesn't advance on the seek tick: only the clips move.
    let mut run = Run::new(&graph(
        &[
            ("seek", Parameter::Float(IDLE)),
            ("pick", Parameter::Int(0)),
        ],
        vec![
            ("root", time_seek("fade", true)),
            (
                "fade",
                AnimNode::Transition {
                    inputs: vec![
                        transition_input("low", true),
                        transition_input("high", true),
                    ],
                    select: "pick".into(),
                    xfade: 0.5,
                    curve: Default::default(),
                    allow_transition_to_self: false,
                    request: None,
                },
            ),
            ("low", clip_node("ramp", true)),
            ("high", clip_node("ramp10", true)),
        ],
        "root",
    ));
    close(run.x(), 0.125, "input 0 plays");
    run.player.ints.insert("pick".into(), 1);
    close(
        run.x(),
        0.75 * 0.25 + 0.25 * 10.125,
        "the fade is a quarter in",
    );
    run.request(1.0);
    close(
        run.x(),
        0.75 * 1.0 + 0.25 * 11.0,
        "both clips at 1.0, the fade still a quarter in",
    );
    close(
        run.x(),
        0.5 * 1.125 + 0.5 * 11.125,
        "then the fade and the clips advance",
    );
}

/// A state machine playing `sought` (a TimeSeek over `walk`) until it ends, then `after`.
fn seek_then_at_end(walk: AnimNode) -> AnimGraph {
    let at_end: StateTransition = serde_json::from_value(serde_json::json!({
        "from": "play", "to": "done", "switch": "AtEnd", "advance": "Auto",
    }))
    .unwrap();
    graph(
        &[("seek", Parameter::Float(IDLE))],
        vec![
            (
                "root",
                AnimNode::StateMachine {
                    states: [
                        ("play".to_owned(), "sought".to_owned()),
                        ("done".to_owned(), "after".to_owned()),
                    ]
                    .into(),
                    start: "play".into(),
                    transitions: vec![at_end],
                    max_transitions_per_tick: 1,
                },
            ),
            ("sought", time_seek("walk", true)),
            ("walk", walk),
            ("after", clip_node("ramp10", true)),
        ],
        "root",
    )
}

/// A one-shot (no fades, ending at a loop's wrap) over `base`, whose shot is a TimeSeek over `walk`.
fn seek_in_one_shot(walk: AnimNode) -> AnimGraph {
    let one_shot: AnimNode = serde_json::from_value(serde_json::json!({"OneShot": {
        "base": "base", "shot": "sought", "request": "go", "break_loop_at_end": true,
    }}))
    .unwrap();
    graph(
        &[("seek", Parameter::Float(IDLE)), ("go", Parameter::Trigger)],
        vec![
            ("root", one_shot),
            ("base", clip_node("ramp10", true)),
            ("sought", time_seek("walk", true)),
            ("walk", walk),
        ],
        "root",
    )
}

#[test]
fn a_seek_to_a_clips_end_ends_it_only_when_it_does_not_loop() {
    // A clip that doesn't loop, sought exactly to its end, has ended: AtEnd switches next tick.
    let mut held = Run::new(&seek_then_at_end(clip_node("ramp", false)));
    close(held.x(), 0.125, "plays");
    held.request(2.0);
    close(held.x(), 2.0, "sought to its end");
    close(held.x(), 10.125, "AtEnd switched on the next tick");

    // A looping clip sought to its end wraps to 0: a seek is not a wrap, so it never ends.
    let mut looped = Run::new(&seek_then_at_end(clip_node("ramp", true)));
    looped.x();
    looped.request(2.0);
    close(looped.x(), 0.0, "wrapped to its start");
    close(looped.x(), 0.125, "still playing");

    // A one-shot ends with its shot on the tick the shot ends (wraps included): a seek to the end
    // of a clip that doesn't loop ends the shot at once; even a zero-length loop, whose every time
    // is its end, isn't ended by a seek. (A state machine's `AtEnd` would switch on either anyway:
    // none of the cycle is left, ADR-0282 point 6.)
    let mut ending = Run::new(&seek_in_one_shot(clip_node("ramp", false)));
    close(ending.x(), 10.125, "the base plays");
    ending.player.triggers.push("go".into());
    ending.request(2.0);
    close(
        ending.x(),
        10.25,
        "the shot, sought to its end, ended at once",
    );

    let mut still = Run::new(&seek_in_one_shot(clip_node("still", true)));
    close(still.x(), 10.125, "the base plays");
    still.player.triggers.push("go".into());
    still.request(0.0);
    close(still.x(), 7.0, "the shot, sought, plays in full");
    close(still.x(), 7.0, "not ended: the shot plays on");
}

#[test]
fn time_seek_is_inspected() {
    let mut nodes = vec![
        ("root", time_seek("walk", false)),
        ("walk", clip_node("ramp", true)),
    ];
    let run = Run::new(&graph(
        &[("seek", Parameter::Float(IDLE))],
        nodes.clone(),
        "root",
    ));
    let skin: AssetRef = format!("asset:{FILE}#skin/0").parse().unwrap();
    let report = |run: &Run| {
        graph_report(
            &run.graph,
            &run.player,
            &run.state,
            &AnimLibrary::default(),
            &skin,
        )
    };
    let mut run = run;
    run.request(1.25);
    let seen = report(&run);
    let root = &seen.nodes[0];
    assert_eq!(root.name, "root");
    assert_eq!(root.kind, "TimeSeek");
    assert_eq!(
        root.seek_request,
        Some(1.25),
        "the player's pending request"
    );
    assert_eq!(root.explicit_elapse, Some(false));
    let walk = &seen.nodes[1];
    assert_eq!(
        (walk.kind.as_str(), walk.seek_request, walk.explicit_elapse),
        ("Clip", None, None)
    );
    run.x();
    assert_eq!(
        report(&run).nodes[0].seek_request,
        Some(IDLE),
        "used, then reset"
    );

    nodes[0].1 = time_seek("walk", true);
    let run = Run::new(&graph(&[("seek", Parameter::Float(0.5))], nodes, "root"));
    let root = &report(&run).nodes[0];
    assert_eq!(
        root.seek_request,
        Some(0.5),
        "the graph's default when the player has none"
    );
    assert_eq!(root.explicit_elapse, Some(true));
}

/// M21 21.25: a clip's `start_position` (Unreal's sequence player `StartPosition`, Godot's custom
/// timeline `start_offset`) is where it starts; a looping clip wraps it, a one-shot clamps it.
#[test]
fn clip_start_position_is_where_playback_starts() {
    let start_at = |start_position: f32, looping: bool| {
        let node = AnimNode::Clip {
            clip: clip_ref("ramp"),
            looping,
            start_position,
        };
        Run::new(&graph(&[], vec![("root", node)], "root"))
    };
    let mut run = start_at(0.5, true);
    close(run.x(), 0.625, "tick 1 plays on from 0.5 s");
    close(run.x(), 0.75, "tick 2");
    close(
        start_at(2.5, true).x(),
        0.625,
        "a looping clip wraps its start (2.5 s → 0.5 s)",
    );
    close(
        start_at(5.0, false).x(),
        2.0,
        "a one-shot's start clamps to its end",
    );
    close(start_at(0.0, true).x(), 0.125, "the default starts at 0");
}

/// M21 21.105: `hip`'s x over `ticks` ticks of the ramp (x = clip seconds) played through a clip
/// node with custom timeline `timeline`, and the events each tick fired.
fn windowed(
    timeline: concordia_anim::ClipTimeline,
    ticks: usize,
) -> (Run, Vec<f32>, Vec<Vec<String>>) {
    let mut run = Run::new(&graph(&[], vec![("cast", clip_node("ramp", true))], "cast"));
    run.player.timelines.insert("cast".into(), timeline);
    let (mut xs, mut events) = (Vec::new(), Vec::new());
    for _ in 0..ticks {
        let (x, fired) = run.tick();
        xs.push(x);
        events.push(fired.into_iter().map(|(n, _)| n).collect());
    }
    (run, xs, events)
}

fn timeline(start: f32, length: f32, looping: bool) -> concordia_anim::ClipTimeline {
    concordia_anim::ClipTimeline::new(start, length, looping).unwrap()
}

/// M21 21.105 (Godot's custom timeline with `stretch_time_scale` off, Unreal's start position
/// and section length): a looping window of 0.5 s from 0.5 s plays only clip seconds 0.5..1.0,
/// wrapping to 0.5, and fires only the window's events, once per lap.
#[test]
fn a_looping_custom_timeline_plays_only_its_window() {
    let (_, xs, events) = windowed(timeline(0.5, 0.5, true), 8);
    let want = [0.625, 0.75, 0.875, 0.5, 0.625, 0.75, 0.875, 0.5];
    for (i, (x, w)) in xs.iter().zip(want).enumerate() {
        close(*x, w, &format!("tick {}", i + 1));
    }
    let fired: Vec<&str> = events.iter().flatten().map(String::as_str).collect();
    // 'b' at 0.5 starts each lap; 'c' at 1.0 is the window's end, the next lap's start.
    assert_eq!(fired, ["b", "b"]);
}

/// A window that doesn't loop holds its last pose (clip second 0.75); its events are those in
/// 0.5..=0.75, so only 'b' at its start.
#[test]
fn a_one_shot_custom_timeline_holds_its_last_pose() {
    let (_, xs, events) = windowed(timeline(0.5, 0.25, false), 4);
    for (i, w) in [0.625, 0.75, 0.75, 0.75].into_iter().enumerate() {
        close(xs[i], w, &format!("tick {}", i + 1));
    }
    let fired: Vec<&str> = events.iter().flatten().map(String::as_str).collect();
    assert_eq!(fired, ["b"]);
}

/// A looping window past the clip's end wraps the clip time (1.75 → 2.0 → 0.25), and dropping
/// the timeline plays the whole clip again from the node's time.
#[test]
fn a_custom_timeline_past_the_clip_end_wraps_and_clears() {
    let (mut run, xs, _) = windowed(timeline(1.75, 0.5, true), 3);
    close(xs[0], 1.875, "tick 1");
    close(xs[2], 0.125, "tick 3: clip time 2.125 wraps to 0.125");
    run.player.timelines.clear();
    close(run.x(), 0.5, "node time 0.375 + 0.125 on the whole clip");
}

/// Invalid timelines are refused.
#[test]
fn clip_timeline_refuses_bad_values() {
    use concordia_anim::ClipTimeline;
    assert!(ClipTimeline::new(-0.1, 1.0, true).is_err());
    assert!(ClipTimeline::new(f32::NAN, 1.0, true).is_err());
    assert!(ClipTimeline::new(0.0, 0.0, true).is_err());
    assert!(ClipTimeline::new(0.0, f32::INFINITY, false).is_err());
}
