//! State machine chains (M13 13.5b, ADR-0282): a machine takes up to `max_transitions_per_tick`
//! transitions on one tick (Unreal's "Max Transitions Per Frame"), stopping after one that starts a
//! cross-fade; version 1 machines take one, as before.

mod common;

use common::joint;
use concordia_anim::{
    AnimError, AnimGraphPlayer, AnimGraphState, BoundClip, BoundGraph, Pose, Skeleton,
};
use concordia_assets::{
    AdvanceMode, AnimGraph, AnimNode, AssetRef, Channel, ChannelPath, ClipData, FadeCurve,
    Interpolation, Parameter, StateTransition, SwitchMode, read_animgraph,
};
use concordia_core::math::Vec3;

const DT: f32 = 0.125;
const FILE: &str = "018bcfe5-6800-7000-a424-6c55076b137f";
/// States `a`..`e`, each holding `hip` at x = its index.
const STATES: [&str; 5] = ["a", "b", "c", "d", "e"];

fn clip_ref(name: &str) -> AssetRef {
    format!("asset:{FILE}#clip/{name}").parse().unwrap()
}

fn hold(name: &str, x: f32) -> ClipData {
    ClipData {
        name: name.to_owned(),
        duration: 1.0,
        frame_rate: None,
        events: Vec::new(),
        channels: vec![Channel {
            target: FILE.parse().unwrap(),
            target_name: "hip".to_owned(),
            path: ChannelPath::Translation,
            interpolation: Interpolation::Linear,
            times: vec![0.0, 1.0],
            values: vec![x, 0.0, 0.0, x, 0.0, 0.0],
        }],
    }
}

fn edge(from: &str, to: &str, advance: AdvanceMode, xfade: f32) -> StateTransition {
    StateTransition {
        from: from.to_owned(),
        to: to.to_owned(),
        switch: SwitchMode::Immediate,
        advance,
        condition: None,
        expression: None,
        xfade,
        curve: FadeCurve::Linear,
        reset: true,
        priority: 1,
        break_loop_at_end: true,
    }
}

/// `a -> b` waits for the trigger `go`; the rest of the chain is `links`.
fn graph(max: u32, links: Vec<StateTransition>) -> AnimGraph {
    let mut g = AnimGraph {
        root: "moves".into(),
        ..AnimGraph::default()
    };
    g.parameters.insert("go".into(), Parameter::Trigger);
    for s in STATES {
        g.nodes.insert(
            s.into(),
            AnimNode::Clip {
                clip: clip_ref(s),
                looping: true,
            },
        );
    }
    let mut transitions = vec![StateTransition {
        condition: Some("go".into()),
        ..edge("a", "b", AdvanceMode::Auto, 0.0)
    }];
    transitions.extend(links);
    g.nodes.insert(
        "moves".into(),
        AnimNode::StateMachine {
            states: STATES
                .iter()
                .map(|s| (s.to_string(), s.to_string()))
                .collect(),
            start: "a".into(),
            transitions,
            max_transitions_per_tick: max,
        },
    );
    g
}

/// `b -> c -> d -> e`, all `advance`, with `fade` on `c -> d`.
fn links(advance: AdvanceMode, fade: f32) -> Vec<StateTransition> {
    vec![
        edge("b", "c", advance, 0.0),
        edge("c", "d", advance, fade),
        edge("d", "e", advance, 0.0),
    ]
}

struct Run {
    graph: BoundGraph,
    skeleton: Skeleton,
    player: AnimGraphPlayer,
    state: AnimGraphState,
    pose: Pose,
}

impl Run {
    fn new(graph: &AnimGraph) -> Self {
        let skeleton = Skeleton::new(vec![joint("hip", None, Vec3::ZERO)]).unwrap();
        let clips: Vec<ClipData> = STATES
            .iter()
            .enumerate()
            .map(|(i, s)| hold(s, i as f32))
            .collect();
        let bound = BoundGraph::bind(graph, &skeleton, &mut |r| {
            let data = clips
                .iter()
                .find(|c| clip_ref(&c.name) == *r)
                .ok_or_else(|| AnimError::ClipHeader {
                    clip: r.to_string(),
                    reason: "not found".to_owned(),
                })?;
            BoundClip::bind(data, &skeleton)
        })
        .unwrap();
        Self {
            state: bound.initial_state(),
            pose: skeleton.rest_pose(),
            graph: bound,
            skeleton,
            player: AnimGraphPlayer::new(format!("asset:{FILE}").parse().unwrap()),
        }
    }

    fn tick(&mut self) -> &mut Self {
        self.graph
            .evaluate(
                DT,
                &mut self.player,
                &mut self.state,
                &self.skeleton,
                &mut self.pose,
            )
            .unwrap();
        self
    }

    fn fire(&mut self) -> &mut Self {
        self.player.triggers.push("go".into());
        self
    }

    fn travel(&mut self, to: &str) -> &mut Self {
        self.player.travel.insert("moves".into(), to.into());
        self
    }

    fn state(&self) -> &str {
        self.graph.active_state(&self.state, "moves").unwrap()
    }

    fn x(&self) -> f32 {
        self.pose.bones[0].translation.x
    }
}

/// The states after each of `ticks` ticks, the first with `go` fired.
fn states(run: &mut Run, ticks: usize) -> Vec<String> {
    run.fire();
    (0..ticks).map(|_| run.tick().state().to_owned()).collect()
}

#[test]
fn machine_takes_up_to_max_transitions_per_tick() {
    let auto = |max| Run::new(&graph(max, links(AdvanceMode::Auto, 0.0)));
    assert_eq!(states(&mut auto(3), 2), ["d", "e"], "three, then the last");
    assert_eq!(states(&mut auto(1), 4), ["b", "c", "d", "e"], "one a tick");
    assert_eq!(states(&mut auto(10), 1), ["e"], "the whole chain");
    // The default is Unreal's.
    let text = format!(
        r#"(version: 2, nodes: {{"a": Clip(clip: "asset:{FILE}#clip/a"),
            "m": StateMachine(states: {{"a": "a"}}, start: "a")}}, root: "m")"#
    );
    let Some(AnimNode::StateMachine {
        max_transitions_per_tick,
        ..
    }) = read_animgraph(&text).unwrap().nodes.remove("m")
    else {
        panic!("a state machine");
    };
    assert_eq!(max_transitions_per_tick, 3);
}

#[test]
fn a_chain_stops_after_a_transition_that_starts_a_cross_fade() {
    // c -> d fades over 0.25 s: the tick takes a -> b -> c -> d and stops (Godot 4.7.2 agrees,
    // `state_machine_auto_chain`); d -> e waits for the next tick.
    let mut run = Run::new(&graph(10, links(AdvanceMode::Auto, 0.25)));
    run.fire().tick();
    assert_eq!(run.state(), "d");
    let x = run.x();
    assert!((x - 2.5).abs() < 1e-5, "half way from c (2) to d (3): {x}");
}

#[test]
fn travel_chains_up_to_max_transitions_per_tick() {
    // Godot 4.7.2 travels a -> d along three Enabled steps with no cross-fade on one tick
    // (`state_machine_travel_chain`).
    let mut run = Run::new(&graph(3, links(AdvanceMode::Enabled, 0.0)));
    run.travel("d").tick();
    assert_eq!(run.state(), "d");
    let mut run = Run::new(&graph(3, links(AdvanceMode::Enabled, 0.0)));
    run.travel("e").tick();
    assert_eq!(run.state(), "d", "three steps of four");
    run.tick();
    assert_eq!(run.state(), "e", "the last step next tick");
}

#[test]
fn v1_machines_take_one_transition_per_tick() {
    let text = format!(
        r#"(
            parameters: {{"go": Trigger}},
            nodes: {{
                "a": Clip(clip: "asset:{FILE}#clip/a"),
                "b": Clip(clip: "asset:{FILE}#clip/b"),
                "c": Clip(clip: "asset:{FILE}#clip/c"),
                "d": Clip(clip: "asset:{FILE}#clip/d"),
                "e": Clip(clip: "asset:{FILE}#clip/e"),
                "moves": StateMachine(
                    states: {{"a": "a", "b": "b", "c": "c", "d": "d", "e": "e"}},
                    start: "a",
                    transitions: [
                        (from: "a", to: "b", advance: Auto, condition: Some("go")),
                        (from: "b", to: "c", advance: Auto),
                        (from: "c", to: "d", advance: Auto),
                        (from: "d", to: "e", advance: Auto),
                    ],
                ),
            }},
            root: "moves",
        )"#
    );
    let graph = read_animgraph(&text).unwrap();
    let Some(AnimNode::StateMachine {
        max_transitions_per_tick,
        ..
    }) = graph.node("moves")
    else {
        panic!("a state machine");
    };
    assert_eq!(*max_transitions_per_tick, 1, "migrated with 1");
    assert_eq!(states(&mut Run::new(&graph), 4), ["b", "c", "d", "e"]);
}
