//! Advance expressions on state machine transitions (M13 13.5b, ADR-0280): an `Auto` transition
//! needs its condition and its expression to hold; an int division by zero is false for that tick
//! and recorded in the machine's state; travel doesn't read expressions.

mod common;

use std::collections::BTreeMap;

use common::joint;
use concordia_anim::{
    AnimError, AnimGraphPlayer, AnimGraphState, BoundClip, BoundGraph, ExpressionError,
    ExpressionResult, GraphParams, Pose, Skeleton,
};
use concordia_assets::anim_graph_expr::{EvalError, ParamValues};
use concordia_assets::{
    AdvanceMode, AnimGraph, AnimNode, AssetRef, Channel, ChannelPath, ClipData, FadeCurve,
    Interpolation, Parameter, StateTransition, SwitchMode,
};
use concordia_core::math::Vec3;

const DT: f32 = 0.125;
const FILE: &str = "018bcfe5-6800-7000-a424-6c55076b137f";

fn clip_ref(name: &str) -> AssetRef {
    format!("asset:{FILE}#clip/{name}").parse().unwrap()
}

/// A 1 s clip holding `hip` at x = `x`.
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
        properties: Vec::new(),
    }
}

fn skeleton() -> Skeleton {
    Skeleton::new(vec![joint("hip", None, Vec3::ZERO)]).unwrap()
}

/// A transition from `from` to `to` (Immediate, no fade).
fn edge(from: &str, to: &str, advance: AdvanceMode) -> StateTransition {
    StateTransition {
        from: from.to_owned(),
        to: to.to_owned(),
        switch: SwitchMode::Immediate,
        advance,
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

fn auto(from: &str, to: &str, expression: &str) -> StateTransition {
    StateTransition {
        expression: Some(expression.to_owned()),
        ..edge(from, to, AdvanceMode::Auto)
    }
}

/// Parameters `speed` (float), `stance` (int), `ready` (bool) and `jump` (trigger), and a
/// machine `moves` over states `idle` (x = 1), `run` (x = 3) and `fly` (x = 5).
fn graph(transitions: Vec<StateTransition>) -> AnimGraph {
    let mut g = AnimGraph {
        root: "moves".into(),
        ..AnimGraph::default()
    };
    for (name, p) in [
        ("speed", Parameter::Float(0.0)),
        ("stance", Parameter::Int(0)),
        ("ready", Parameter::Bool(false)),
        ("jump", Parameter::Trigger),
    ] {
        g.parameters.insert(name.into(), p);
    }
    for (state, clip) in [("idle", "one"), ("run", "three"), ("fly", "five")] {
        g.nodes.insert(
            state.into(),
            AnimNode::Clip {
                clip: clip_ref(clip),
                looping: true,
                start_position: 0.0,
            },
        );
    }
    g.nodes.insert(
        "moves".into(),
        AnimNode::StateMachine {
            states: [("idle", "idle"), ("run", "run"), ("fly", "fly")]
                .into_iter()
                .map(|(s, n)| (s.to_owned(), n.to_owned()))
                .collect(),
            start: "idle".into(),
            transitions,
            max_transitions_per_tick: 1,
        },
    );
    g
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
        let clips: BTreeMap<AssetRef, ClipData> =
            [hold("one", 1.0), hold("three", 3.0), hold("five", 5.0)]
                .into_iter()
                .map(|c| (clip_ref(&c.name), c))
                .collect();
        let bound = BoundGraph::bind(graph, &skeleton, &mut |r| {
            let data = clips.get(r).ok_or_else(|| AnimError::ClipHeader {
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
                &concordia_anim::GraphSeed::new([0; 32], FILE.parse().unwrap()),
                &mut self.player,
                &mut self.state,
                &self.skeleton,
                &mut self.pose,
            )
            .unwrap();
        self
    }

    fn speed(&mut self, v: f32) -> &mut Self {
        self.player.floats.insert("speed".into(), v);
        self
    }

    fn stance(&mut self, v: i32) -> &mut Self {
        self.player.ints.insert("stance".into(), v);
        self
    }

    fn ready(&mut self, v: bool) -> &mut Self {
        self.player.bools.insert("ready".into(), v);
        self
    }

    fn fire(&mut self, trigger: &str) -> &mut Self {
        self.player.triggers.push(trigger.to_owned());
        self
    }

    fn travel(&mut self, to: &str) -> &mut Self {
        self.player.travel.insert("moves".into(), to.to_owned());
        self
    }

    fn state(&self) -> &str {
        self.graph.active_state(&self.state, "moves").unwrap()
    }

    /// The machine's playback (`moves` is node 2 of `fly`, `idle`, `moves`, `run`).
    fn machine(&self) -> &concordia_anim::NodeState {
        &self.state.nodes[2]
    }

    #[track_caller]
    fn expect(&self, state: &str, x: f32) {
        assert_eq!(self.state(), state);
        let at = self.pose.bones[0].translation.x;
        assert!((at - x).abs() < 1e-5, "hip x {at} != {x}");
    }
}

#[test]
fn advance_expression_gates_an_auto_transition() {
    let mut run = Run::new(&graph(vec![
        auto("idle", "run", "speed > 1.5 || jump"),
        auto("run", "idle", "speed <= 1.5 && stance == 0"),
        edge("run", "fly", AdvanceMode::Enabled),
    ]));
    run.tick().expect("idle", 1.0);
    run.speed(1.5).tick().expect("idle", 1.0);
    run.speed(2.0).tick().expect("run", 3.0);
    run.tick().expect("run", 3.0);
    run.stance(1).speed(0.0).tick().expect("run", 3.0);
    run.stance(0).tick().expect("idle", 1.0);
    run.fire("jump").tick().expect("run", 3.0);
    // The trigger lasted one tick, so the way back holds again.
    run.tick().expect("idle", 1.0);
    // Ints and floats mix by promotion; ints divide toward zero (7 / 2 == 3).
    let mut run = Run::new(&graph(vec![
        auto("idle", "run", "stance / 2 == 3 && speed * stance > 6.5"),
        edge("run", "idle", AdvanceMode::Enabled),
        edge("run", "fly", AdvanceMode::Enabled),
    ]));
    run.stance(7).speed(0.9).tick().expect("idle", 1.0);
    run.speed(1.0).tick().expect("run", 3.0);
}

#[test]
fn condition_and_expression_must_both_hold() {
    let both = StateTransition {
        condition: Some("ready".into()),
        ..auto("idle", "run", "speed > 1")
    };
    for (ready, speed, taken) in [
        (false, 0.0, false),
        (true, 0.0, false),
        (false, 2.0, false),
        (true, 2.0, true),
    ] {
        let mut run = Run::new(&graph(vec![
            both.clone(),
            edge("run", "idle", AdvanceMode::Enabled),
            edge("run", "fly", AdvanceMode::Enabled),
        ]));
        run.ready(ready).speed(speed).tick();
        let want = if taken { "run" } else { "idle" };
        assert_eq!(run.state(), want, "ready {ready}, speed {speed}");
    }
    // A disabled or travel-only transition is never taken by its expression.
    for advance in [AdvanceMode::Disabled, AdvanceMode::Enabled] {
        let mut transitions = vec![
            StateTransition {
                advance,
                ..auto("idle", "run", "true")
            },
            auto("idle", "fly", "speed > 100"),
            edge("fly", "run", AdvanceMode::Enabled),
            edge("run", "idle", AdvanceMode::Enabled),
        ];
        if advance == AdvanceMode::Disabled {
            transitions.push(edge("fly", "idle", AdvanceMode::Enabled));
        }
        let mut run = Run::new(&graph(transitions));
        run.tick().tick().expect("idle", 1.0);
    }
}

#[test]
fn travel_ignores_advance_expressions() {
    // Godot 4.7: Enabled transitions are "only used during travel()", and the class reference
    // ties advance conditions and expressions to Auto alone; our conditions never gated travel.
    let mut run = Run::new(&graph(vec![
        StateTransition {
            expression: Some("speed > 100".into()),
            ..edge("idle", "run", AdvanceMode::Enabled)
        },
        edge("run", "fly", AdvanceMode::Enabled),
        edge("fly", "idle", AdvanceMode::Enabled),
    ]));
    run.travel("run").tick().expect("run", 3.0);
}

#[test]
fn division_by_zero_is_false_and_reported() {
    let mut run = Run::new(&graph(vec![
        auto("idle", "run", "10 / stance > 1 || jump"),
        auto("idle", "fly", "speed > 100"),
        edge("run", "idle", AdvanceMode::Enabled),
        edge("fly", "idle", AdvanceMode::Enabled),
    ]));
    run.tick().expect("idle", 1.0);
    assert_eq!(
        run.machine().expressions,
        [
            ExpressionResult {
                transition: 0,
                value: false,
                error: Some(ExpressionError::DivisionByZero { column: 4 }),
            },
            ExpressionResult {
                transition: 1,
                value: false,
                error: None,
            },
        ],
        "both Auto expressions out of idle, in transition order"
    );
    // `||` doesn't short-circuit past an error on its left: the tick is still false.
    run.fire("jump").tick().expect("idle", 1.0);
    run.stance(4).tick().expect("run", 3.0);
    assert_eq!(
        run.machine().expressions,
        [
            ExpressionResult {
                transition: 0,
                value: true,
                error: None,
            },
            ExpressionResult {
                transition: 1,
                value: false,
                error: None,
            },
        ],
        "every Auto expression out of the state the tick started in",
    );
    run.tick();
    assert!(
        run.machine().expressions.is_empty(),
        "run has no Auto transitions"
    );
}

#[test]
fn a_non_finite_float_reads_as_its_default() {
    let mut g = graph(vec![
        auto("idle", "run", "speed > 1.5 && speed < 3"),
        edge("run", "fly", AdvanceMode::Enabled),
        edge("fly", "idle", AdvanceMode::Enabled),
    ]);
    g.parameters.insert("speed".into(), Parameter::Float(2.0));
    for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        Run::new(&g).speed(v).tick().expect("run", 3.0);
    }
    // A finite value is read as set.
    Run::new(&g).speed(5.0).tick().expect("idle", 1.0);
}

#[test]
fn a_bool_reads_its_value_never_a_fired_name() {
    // A player may list any name in `triggers`; only a Trigger parameter fires.
    let g = graph(vec![
        auto("idle", "run", "ready && jump"),
        edge("run", "fly", AdvanceMode::Enabled),
        edge("fly", "idle", AdvanceMode::Enabled),
    ]);
    let mut player = AnimGraphPlayer::new(format!("asset:{FILE}").parse().unwrap());
    player.triggers = vec!["ready".into(), "jump".into()];
    let params = GraphParams::new(&g.parameters, &player);
    assert!(!params.fired("ready"), "ready is a Bool, not a Trigger");
    assert!(params.fired("jump"));
    assert_eq!(params.bool("ready"), Some(false));

    let mut run = Run::new(&g);
    run.fire("ready").fire("jump").tick().expect("idle", 1.0);
    run.ready(true).fire("jump").tick().expect("run", 3.0);
}

#[test]
fn only_auto_transitions_record_expressions() {
    let mut run = Run::new(&graph(vec![
        StateTransition {
            advance: AdvanceMode::Enabled,
            ..auto("idle", "run", "true")
        },
        StateTransition {
            advance: AdvanceMode::Disabled,
            ..auto("idle", "fly", "true")
        },
        auto("idle", "fly", "speed > 100"),
        edge("run", "idle", AdvanceMode::Enabled),
        edge("fly", "idle", AdvanceMode::Enabled),
    ]));
    run.tick().expect("idle", 1.0);
    assert_eq!(
        run.machine().expressions,
        [ExpressionResult {
            transition: 2,
            value: false,
            error: None,
        }],
        "the Enabled and Disabled transitions out of idle record nothing"
    );
}

#[test]
fn eval_errors_keep_their_kind_and_column() {
    // `ExpressionError` is public; each `EvalError` maps to its own variant.
    assert_eq!(
        ExpressionError::from(EvalError::MissingParameter { column: 7 }),
        ExpressionError::MissingParameter { column: 7 }
    );
    assert_eq!(
        ExpressionError::from(EvalError::DivisionByZero { column: 3 }),
        ExpressionError::DivisionByZero { column: 3 }
    );
}
