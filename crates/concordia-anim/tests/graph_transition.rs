//! Transition node extras (M13 13.4, Godot `AnimationNodeTransition`): per-input auto-advance
//! with `break_loop_at_end`, the select write-back (G7) and transition to self. Hand-computed on a
//! two-bone skeleton whose clips ramp the hip's x with their playback time.

mod common;

use std::collections::BTreeMap;

use common::joint;
use concordia_anim::{
    AnimError, AnimGraphPlayer, AnimGraphState, BoundClip, BoundGraph, NodeState, Pose, Skeleton,
};
use concordia_assets::{
    ANIMGRAPH_VERSION, AnimGraph, AnimNode, AssetRef, Channel, ChannelPath, ClipData, FadeCurve,
    Interpolation, Parameter, TransitionInput,
};
use concordia_core::math::Vec3;

/// Ticks of 1/8 s (exact in binary, so clip ends fall on ticks).
const DT: f32 = 0.125;
const EPS: f32 = 1e-5;
const FILE: &str = "018bcfe5-6800-7000-a424-6c55076b137f";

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

/// A clip whose hip x is `offset` + its playback time.
fn ramp(name: &str, duration: f32, offset: f32) -> ClipData {
    ClipData {
        name: name.to_owned(),
        duration,
        frame_rate: None,
        events: Vec::new(),
        channels: vec![Channel {
            target: FILE.parse().unwrap(),
            target_name: "hip".to_owned(),
            path: ChannelPath::Translation,
            interpolation: Interpolation::Linear,
            times: vec![0.0, duration],
            values: vec![offset, 0.0, 0.0, offset + duration, 0.0, 0.0],
        }],
        properties: Vec::new(),
    }
}

/// `r0`, `r10`, `r20`: 0.5 s ramps from x = 0, 10 and 20; `long`: a 2 s ramp from 0.
fn clips() -> BTreeMap<AssetRef, ClipData> {
    [
        ramp("r0", 0.5, 0.0),
        ramp("r10", 0.5, 10.0),
        ramp("r20", 0.5, 20.0),
        ramp("long", 2.0, 0.0),
    ]
    .into_iter()
    .map(|c| (clip_ref(&c.name), c))
    .collect()
}

/// One transition input's settings.
#[derive(Clone, Copy)]
struct In {
    clip: &'static str,
    looping: bool,
    reset: bool,
    auto_advance: bool,
    break_loop_at_end: bool,
}

/// An input playing `clip` once (no loop), resetting, without auto-advance.
fn input(clip: &'static str) -> In {
    In {
        clip,
        looping: false,
        reset: true,
        auto_advance: false,
        break_loop_at_end: true,
    }
}

impl In {
    fn auto(self) -> Self {
        Self {
            auto_advance: true,
            ..self
        }
    }

    fn looping(self, break_loop_at_end: bool) -> Self {
        Self {
            looping: true,
            break_loop_at_end,
            ..self
        }
    }

    fn keep(self) -> Self {
        Self {
            reset: false,
            ..self
        }
    }
}

/// The transition node's own settings.
#[derive(Clone, Copy, Default)]
struct Node {
    xfade: f32,
    allow_transition_to_self: bool,
    request: bool,
}

/// Inputs `a`, `b`, `c` (as many as given) under a transition `root` selected by `pick`, with an
/// `again` trigger as its request when `node.request`.
fn transition_graph(inputs: &[In], node: Node) -> AnimGraph {
    let names = ["a", "b", "c"];
    let mut nodes: BTreeMap<String, AnimNode> = inputs
        .iter()
        .zip(names)
        .map(|(i, name)| {
            let clip = AnimNode::Clip {
                clip: clip_ref(i.clip),
                looping: i.looping,
                start_position: 0.0,
            };
            (name.to_owned(), clip)
        })
        .collect();
    nodes.insert(
        "root".to_owned(),
        AnimNode::Transition {
            inputs: inputs
                .iter()
                .zip(names)
                .map(|(i, name)| TransitionInput {
                    node: name.to_owned(),
                    reset: i.reset,
                    break_loop_at_end: i.break_loop_at_end,
                    auto_advance: i.auto_advance,
                })
                .collect(),
            select: "pick".to_owned(),
            xfade: node.xfade,
            curve: FadeCurve::Linear,
            allow_transition_to_self: node.allow_transition_to_self,
            request: node.request.then(|| "again".to_owned()),
        },
    );
    let mut parameters = BTreeMap::from([("pick".to_owned(), Parameter::Int(0))]);
    if node.request {
        parameters.insert("again".to_owned(), Parameter::Trigger);
    }
    AnimGraph {
        version: ANIMGRAPH_VERSION,
        parameters,
        nodes,
        root: "root".to_owned(),
        layout: Default::default(),
    }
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
        let skeleton = skeleton();
        let all = clips();
        let bound = BoundGraph::bind(graph, &skeleton, &mut |r| {
            let data = all.get(r).ok_or_else(|| AnimError::ClipHeader {
                clip: r.to_string(),
                reason: "not found".to_owned(),
            })?;
            BoundClip::bind(data, &skeleton)
        })
        .unwrap();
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

    #[track_caller]
    fn expect_x(&mut self, x: f32) -> &mut Self {
        let got = self.pose.bones[0].translation.x;
        assert!((got - x).abs() < EPS, "hip x {got}, expected {x}");
        self
    }

    /// The transition node's playback (nodes are in name order, so `root` is last).
    fn root(&self) -> &NodeState {
        self.state.nodes.last().unwrap()
    }

    /// The input the transition node plays.
    fn current(&self) -> u32 {
        self.root().current
    }

    /// The select parameter as the player holds it (`None`: never written, so the default).
    fn pick(&self) -> Option<i32> {
        self.player.ints.get("pick").copied()
    }

    fn int(&mut self, name: &str, v: i32) -> &mut Self {
        self.player.ints.insert(name.to_owned(), v);
        self
    }

    fn fire(&mut self, name: &str) -> &mut Self {
        self.player.triggers.push(name.to_owned());
        self
    }
}

#[test]
fn auto_advance_moves_to_the_next_input_after_one_play_and_wraps() {
    let inputs = [input("r0").auto(), input("r10").auto(), input("r20").auto()];
    let mut run = Run::new(&transition_graph(&inputs, Node::default()));
    // `a` plays once (0.5 s): on its last tick it asks for `b`, which plays from the next tick.
    for x in [0.125, 0.25, 0.375, 0.5] {
        run.tick().expect_x(x);
    }
    assert_eq!(run.current(), 0, "the switch happens on the next tick");
    for x in [10.125, 10.25, 10.375, 10.5] {
        run.tick().expect_x(x);
        assert_eq!(run.current(), 1);
    }
    for x in [20.125, 20.25, 20.375, 20.5] {
        run.tick().expect_x(x);
        assert_eq!(run.current(), 2);
    }
    // After the last input, the first again (it resets).
    run.tick().expect_x(0.125);
    assert_eq!(run.current(), 0, "wraps after the last input");
    assert_eq!(run.pick(), Some(0));

    // An input without auto-advance holds at its end.
    let inputs = [input("r0"), input("r10").auto()];
    let mut run = Run::new(&transition_graph(&inputs, Node::default()));
    run.ticks(12).expect_x(0.5);
    assert_eq!(run.current(), 0);
    assert_eq!(run.pick(), None, "nothing was written");
}

#[test]
fn auto_advance_writes_the_select_parameter_back() {
    let inputs = [input("r0").auto(), input("r10")];
    let node = Node {
        xfade: 0.25,
        ..Node::default()
    };
    let mut run = Run::new(&transition_graph(&inputs, node));
    run.tick().expect_x(0.125);
    assert_eq!(run.pick(), None);
    // 0.25 s left, which is the cross-fade: it advances now, so the fade ends as `a` does.
    run.tick().expect_x(0.25);
    assert_eq!(
        run.pick(),
        Some(1),
        "the new index is written back to `select`"
    );
    assert_eq!(run.current(), 0);
    // Next tick: `b` from its start, half way through the 0.25 s fade from `a`.
    run.tick().expect_x((0.375 + 10.125) / 2.0);
    assert_eq!(run.current(), 1);
    run.tick().expect_x(10.25);
    // The written index holds: the node doesn't switch back to `a`.
    run.ticks(8).expect_x(10.5);
    assert_eq!(run.current(), 1);
    assert_eq!(run.pick(), Some(1));

    // Gameplay may still pick: back to `a`, which advances again after one play.
    run.int("pick", 0).tick().expect_x((10.5 + 0.125) / 2.0);
    run.tick().expect_x(0.25);
    assert_eq!(run.pick(), Some(1));
}

#[test]
fn auto_advance_with_break_loop_at_end_ends_a_looping_input() {
    // With the flag, a looping input's wrap is its end: `a` wraps on tick 4 and asks for `b`.
    let inputs = [input("r0").looping(true).auto(), input("r10")];
    let mut run = Run::new(&transition_graph(&inputs, Node::default()));
    for x in [0.125, 0.25, 0.375, 0.0] {
        run.tick().expect_x(x);
    }
    assert_eq!(run.pick(), Some(1));
    run.tick().expect_x(10.125);
    assert_eq!(run.current(), 1);

    // With a cross-fade, it advances once the cycle's remaining time is within the fade.
    let node = Node {
        xfade: 0.25,
        ..Node::default()
    };
    let mut run = Run::new(&transition_graph(&inputs, node));
    run.tick();
    assert_eq!(run.pick(), None);
    run.tick();
    assert_eq!(run.pick(), Some(1));

    // Without it, a looping input never advances.
    let inputs = [input("r0").looping(false).auto(), input("r10")];
    let mut run = Run::new(&transition_graph(&inputs, node));
    for _ in 0..24 {
        run.tick();
        assert_eq!(run.current(), 0, "a loop never ends");
    }
    run.expect_x(0.0);
    assert_eq!(run.pick(), None);
}

#[test]
fn transition_to_self_restarts_only_when_allowed() {
    let allowed = Node {
        xfade: 0.25,
        allow_transition_to_self: true,
        request: true,
    };
    let inputs = [input("long"), input("r10").keep()];
    let mut run = Run::new(&transition_graph(&inputs, allowed));
    run.ticks(3).expect_x(0.375);
    // The request with `select` on the current input restarts it (it resets): no cross-fade.
    run.fire("again").tick().expect_x(0.125);
    assert!(run.root().previous.is_none());
    run.tick().expect_x(0.25);
    // An input that doesn't reset isn't restarted, but the request ends its cross-fade at once.
    run.int("pick", 1).tick().expect_x((0.375 + 10.125) / 2.0);
    run.fire("again").tick().expect_x(10.25);
    assert!(run.root().previous.is_none(), "the fade is cut");
    run.fire("again").tick().expect_x(10.375);

    // Not allowed: the request does nothing (here with a 0.375 s fade, a third per tick).
    let refused = Node {
        xfade: 0.375,
        allow_transition_to_self: false,
        ..allowed
    };
    let mut run = Run::new(&transition_graph(&inputs, refused));
    run.ticks(3).expect_x(0.375);
    run.fire("again").tick().expect_x(0.5);
    // ...and doesn't cut a fade either.
    run.int("pick", 1)
        .tick()
        .expect_x(0.625 * 2.0 / 3.0 + 10.125 / 3.0);
    run.fire("again")
        .tick()
        .expect_x(0.75 / 3.0 + 10.25 * 2.0 / 3.0);

    // A lone auto-advancing input advances to itself: it restarts only when allowed.
    let lone = [input("r0").auto()];
    let no_fade = |allow_transition_to_self| Node {
        xfade: 0.0,
        allow_transition_to_self,
        request: false,
    };
    let mut run = Run::new(&transition_graph(&lone, no_fade(true)));
    run.ticks(4).expect_x(0.5);
    run.tick().expect_x(0.125);
    let mut run = Run::new(&transition_graph(&lone, no_fade(false)));
    run.ticks(4).expect_x(0.5);
    run.ticks(4).expect_x(0.5);
}

#[test]
fn auto_advance_waits_for_the_cross_fade_to_finish() {
    // `b` (0.5 s) is shorter than the 0.75 s fade into it: its remaining time is within the fade
    // from the first tick, but it doesn't advance while the fade from `a` runs.
    let inputs = [input("long"), input("r0").auto()];
    let node = Node {
        xfade: 0.75,
        ..Node::default()
    };
    let mut run = Run::new(&transition_graph(&inputs, node));
    run.int("pick", 1);
    for tick in 1..=5 {
        run.tick();
        assert!(run.root().previous.is_some(), "tick {tick}: still fading");
        assert_eq!(run.pick(), Some(1), "tick {tick}: no write while fading");
        assert_eq!(run.root().pending, None, "tick {tick}");
    }
    // The fade completes on tick 6 (6 × 0.125 = 0.75); `b` has ended, so it advances then.
    run.tick();
    assert!(run.root().previous.is_none());
    assert_eq!(run.pick(), Some(0), "wraps to `a` once the fade is done");
    assert_eq!(run.root().pending, Some(0));
}

#[test]
fn switches_without_a_cross_fade_leave_no_fade_behind() {
    // With no cross-fade a switch starts no fade: nothing fades out and no fade time runs, and
    // the next auto-advance isn't held back. Two plays, two advances on consecutive plays.
    let inputs = [input("r0").auto(), input("r10").auto()];
    let mut run = Run::new(&transition_graph(&inputs, Node::default()));
    run.ticks(4);
    assert_eq!(run.pick(), Some(1));
    run.tick().expect_x(10.125);
    assert_eq!(run.current(), 1);
    assert_eq!(run.root().previous, None, "no input fades out");
    assert_eq!(run.root().fade, 0.0, "no fade time runs");
    run.ticks(3).expect_x(10.5);
    assert_eq!(run.pick(), Some(0), "the next play advances too");
    run.tick().expect_x(0.125);
    assert_eq!((run.current(), run.root().previous), (0, None));
    assert_eq!(run.root().fade, 0.0);
}
