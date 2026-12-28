//! One-shot requests and autorestart (M13 13.2; ADR-0282 point 8): abort, a fade-out request from
//! the current weight, abort-on-reset, autorestart with its seeded random extra, and the events'
//! shares. A base holding the hip at x = 0 under shots holding it at x = 1, so x is the shot's
//! weight. dt = 1/8 s, so every expected value is hand-computed and exact.

mod common;

use std::collections::BTreeMap;

use common::joint;
use concordia_anim::{
    AnimGraphPlayer, AnimGraphState, BoundClip, BoundGraph, GraphSeed, NodeState, Pose, Skeleton,
};
use concordia_assets::{
    AdvanceMode, AnimGraph, AnimNode, AssetRef, Channel, ChannelPath, ClipData, ClipEvent,
    FadeCurve, Interpolation, Parameter, StateTransition, SwitchMode,
};
use concordia_core::id::EntityId;
use concordia_core::math::Vec3;

const DT: f32 = 0.125;
const EPS: f32 = 1e-5;
const FILE: &str = "018bcfe5-6800-7000-a424-6c55076b137f";
const ENTITY: &str = "018bcfe5-6800-7000-a424-6c55076b1380";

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

/// A clip of `duration` with the hip at x = `x0` + `slope` · time, raising `event` once per tick
/// (mid-tick) when it is given.
fn clip(name: &str, duration: f32, x0: f32, slope: f32, event: Option<&str>) -> ClipData {
    let x1 = x0 + slope * duration;
    let ticks = (duration / DT).round() as usize;
    ClipData {
        name: name.to_owned(),
        duration,
        frame_rate: None,
        channels: vec![Channel {
            target: FILE.parse().unwrap(),
            target_name: "hip".into(),
            path: ChannelPath::Translation,
            interpolation: Interpolation::Linear,
            times: vec![0.0, duration],
            values: vec![x0, 0.0, 0.0, x1, 0.0, 0.0],
        }],
        events: event
            .map(|e| {
                (0..ticks)
                    .map(|k| ClipEvent {
                        time: (k as f32 + 0.5) * DT,
                        name: e.to_owned(),
                    })
                    .collect()
            })
            .unwrap_or_default(),
        properties: Vec::new(),
    }
}

fn clips() -> BTreeMap<AssetRef, ClipData> {
    [
        clip("base", 1.0, 0.0, 0.0, None),
        clip("other", 1.0, -1.0, 0.0, None),
        clip("shot", 2.0, 1.0, 0.0, None),
        clip("one", 1.0, 1.0, 0.0, None),
        clip("short", 0.5, 1.0, 0.0, None),
        // x = 10 + the shot's playback time, so a pose shows where the shot is.
        clip("ramp", 2.0, 10.0, 1.0, None),
        clip("base_marked", 1.0, 0.0, 0.0, Some("b")),
        clip("shot_marked", 2.0, 1.0, 0.0, Some("s")),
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

/// A one-shot's settings; `shot` names its shot clip.
#[derive(Clone)]
struct Shot {
    shot: &'static str,
    base: &'static str,
    fade_in: f32,
    fade_out: f32,
    fade_out_curve: FadeCurve,
    abort_on_reset: bool,
    autorestart: bool,
    delay: f32,
    random_delay: f32,
    filter: Vec<String>,
}

impl Shot {
    fn new(shot: &'static str) -> Self {
        Self {
            shot,
            base: "base",
            fade_in: 0.0,
            fade_out: 0.0,
            fade_out_curve: FadeCurve::Linear,
            abort_on_reset: false,
            autorestart: false,
            delay: 1.0,
            random_delay: 0.0,
            filter: Vec::new(),
        }
    }

    fn fades(mut self, fade_in: f32, fade_out: f32) -> Self {
        self.fade_in = fade_in;
        self.fade_out = fade_out;
        self
    }

    fn restarts(mut self, delay: f32, random_delay: f32) -> Self {
        self.autorestart = true;
        self.delay = delay;
        self.random_delay = random_delay;
        self
    }

    fn node(&self) -> AnimNode {
        AnimNode::OneShot {
            base: "base".into(),
            shot: "swing".into(),
            request: "fire".into(),
            fade_in: self.fade_in,
            fade_out: self.fade_out,
            fade_in_curve: FadeCurve::Linear,
            fade_out_curve: self.fade_out_curve.clone(),
            break_loop_at_end: true,
            filter: self.filter.clone(),
            abort: Some("abort".into()),
            fade_out_request: Some("fade".into()),
            abort_on_reset: self.abort_on_reset,
            autorestart: self.autorestart,
            autorestart_delay: self.delay,
            autorestart_random_delay: self.random_delay,
            mix: concordia_assets::MixMode::Blend,
            reference: None,
        }
    }

    fn graph(&self) -> AnimGraph {
        graph(
            vec![
                ("base", clip_node(self.base, true)),
                ("swing", clip_node(self.shot, false)),
                ("root", self.node()),
            ],
            "root",
        )
    }

    /// The one-shot as state `shooting` of a machine whose state `away` holds x = −1; `go_away`
    /// and `go_back` (with reset) switch between them at once.
    fn in_machine(&self) -> AnimGraph {
        let edge = |from: &str, to: &str, condition: &str| StateTransition {
            from: from.into(),
            to: to.into(),
            switch: SwitchMode::Immediate,
            advance: AdvanceMode::Auto,
            condition: Some(condition.into()),
            expression: None,
            xfade: 0.0,
            curve: FadeCurve::Linear,
            reset: true,
            priority: 1,
            break_loop_at_end: true,
            trigger_time: None,
        };
        graph(
            vec![
                ("base", clip_node(self.base, true)),
                ("swing", clip_node(self.shot, false)),
                ("shooting", self.node()),
                ("away", clip_node("other", true)),
                (
                    "root",
                    AnimNode::StateMachine {
                        states: [("shooting", "shooting"), ("away", "away")]
                            .into_iter()
                            .map(|(s, n)| (s.to_owned(), n.to_owned()))
                            .collect(),
                        start: "shooting".into(),
                        transitions: vec![
                            edge("shooting", "away", "go_away"),
                            edge("away", "shooting", "go_back"),
                        ],
                        max_transitions_per_tick: 1,
                    },
                ),
            ],
            "root",
        )
    }
}

fn graph(nodes: Vec<(&str, AnimNode)>, root: &str) -> AnimGraph {
    let parameters = [
        ("fire", Parameter::Trigger),
        ("abort", Parameter::Trigger),
        ("fade", Parameter::Trigger),
        ("go_away", Parameter::Trigger),
        ("go_back", Parameter::Trigger),
    ];
    AnimGraph {
        version: concordia_assets::ANIMGRAPH_VERSION,
        parameters: parameters
            .iter()
            .map(|(n, p)| ((*n).to_owned(), *p))
            .collect(),
        nodes: nodes.into_iter().map(|(n, d)| (n.to_owned(), d)).collect(),
        root: root.to_owned(),
        layout: Default::default(),
    }
}

fn entity(text: &str) -> EntityId {
    text.parse().unwrap()
}

/// A bound graph being played by one entity of a world seeded with `seed`.
struct Run {
    graph: BoundGraph,
    skeleton: Skeleton,
    player: AnimGraphPlayer,
    state: AnimGraphState,
    pose: Pose,
    seed: GraphSeed,
    events: Vec<(String, f32)>,
}

impl Run {
    fn new(graph: &AnimGraph) -> Self {
        Self::seeded(graph, GraphSeed::new([7; 32], entity(ENTITY)))
    }

    fn seeded(graph: &AnimGraph, seed: GraphSeed) -> Self {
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
            seed,
            events: Vec::new(),
        }
    }

    fn tick(&mut self) -> &mut Self {
        self.events = self
            .graph
            .evaluate(
                DT,
                &self.seed,
                &mut self.player,
                &mut self.state,
                &self.skeleton,
                &mut self.pose,
            )
            .unwrap()
            .into_iter()
            .map(|e| (e.name, e.weight))
            .collect();
        self
    }

    fn ticks(&mut self, n: usize) -> &mut Self {
        for _ in 0..n {
            self.tick();
        }
        self
    }

    fn fire(&mut self, trigger: &str) -> &mut Self {
        self.player.triggers.push(trigger.to_owned());
        self
    }

    fn x(&self) -> f32 {
        self.pose.bones[0].translation.x
    }

    /// The one-shot node's state. Nodes are indexed in name order: `base`, `root`, `swing`; in
    /// the machine `away`, `base`, `root`, `shooting`, `swing`.
    fn shot_state(&self) -> &NodeState {
        let index = if self.state.nodes.len() == 5 { 3 } else { 1 };
        &self.state.nodes[index]
    }

    #[track_caller]
    fn expect_x(&self, x: f32) -> &Self {
        assert!((self.x() - x).abs() < EPS, "hip x {} != {x}", self.x());
        self
    }

    /// Ticks once per expected x.
    #[track_caller]
    fn expect_xs(&mut self, xs: &[f32]) -> &mut Self {
        for (i, x) in xs.iter().enumerate() {
            self.tick();
            assert!(
                (self.x() - x).abs() < EPS,
                "tick {} of {xs:?}: hip x {} != {x}",
                i + 1,
                self.x()
            );
        }
        self
    }

    #[track_caller]
    fn expect_events(&self, want: &[(&str, f32)]) {
        let got = &self.events;
        assert_eq!(got.len(), want.len(), "events {got:?}, want {want:?}");
        for ((name, w), (want_name, want_w)) in got.iter().zip(want) {
            assert_eq!(name, want_name, "events {got:?}, want {want:?}");
            assert!((w - want_w).abs() < EPS, "events {got:?}, want {want:?}");
        }
    }
}

#[test]
fn abort_stops_the_shot_at_once() {
    let mut run = Run::new(&Shot::new("shot").fades(0.25, 0.5).graph());
    // Fade-in: weight = elapsed / 0.25.
    run.fire("fire").expect_xs(&[0.5, 1.0, 1.0]);
    run.fire("abort").tick().expect_x(0.0);
    assert!(!run.shot_state().active, "an abort ends the shot");
    run.expect_xs(&[0.0, 0.0]);

    // Abort wins over a fire on the same tick (one request per tick: abort, fade-out, fire).
    run.fire("fire").fire("abort").tick().expect_x(0.0);
    assert!(!run.shot_state().active);

    // An abort with nothing playing changes nothing; a later fire plays from the start.
    run.fire("abort").tick().expect_x(0.0);
    run.fire("fire").expect_xs(&[0.5, 1.0]);
}

#[test]
fn fade_out_request_fades_from_the_current_weight_over_fade_out() {
    // From full weight: w = 1 · (1 − fade / 0.5), counting this tick's dt; it ends at 0.
    let mut run = Run::new(&Shot::new("shot").fades(0.25, 0.5).graph());
    run.fire("fire").expect_xs(&[0.5, 1.0, 1.0]);
    run.fire("fade").tick().expect_x(0.75);
    assert_eq!(run.shot_state().fading_out, Some(1.0), "fading from 1");
    run.expect_xs(&[0.5, 0.25, 0.0]);
    assert!(!run.shot_state().active, "the fade-out ended the shot");
    assert_eq!(run.shot_state().fading_out, None);

    // From part-way through the fade-in (Unreal's montage stop; Godot jumps to 1): the weight on
    // the request tick, 0.375, scaled down over 0.5 s.
    let mut run = Run::new(&Shot::new("shot").fades(1.0, 0.5).graph());
    run.fire("fire").expect_xs(&[0.125, 0.25]);
    run.fire("fade").tick().expect_x(0.375 * 0.75);
    assert_eq!(run.shot_state().fading_out, Some(0.375));
    run.expect_xs(&[0.375 * 0.5, 0.375 * 0.25, 0.0]);

    // The fade-out curve shapes it: smoothstep of the fade's remaining fraction.
    let mut shot = Shot::new("shot").fades(0.25, 0.5);
    shot.fade_out_curve = FadeCurve::Smooth;
    let mut run = Run::new(&shot.graph());
    run.fire("fire").ticks(3);
    run.fire("fade").expect_xs(&[0.843_75, 0.5, 0.156_25, 0.0]);

    // Near the shot's own end its natural fade-out is lower, and the lower weight wins: a 1 s shot
    // fading out over 1 s, asked at 0.5 s (weight 0.5).
    let mut run = Run::new(&Shot::new("one").fades(0.0, 1.0).graph());
    run.fire("fire").expect_xs(&[0.875, 0.75, 0.625]);
    run.fire("fade")
        .expect_xs(&[0.4375, 0.375, 0.25, 0.125, 0.0]);

    // A zero fade-out stops at once; with nothing playing a request changes nothing.
    let mut run = Run::new(&Shot::new("shot").fades(0.0, 0.0).graph());
    run.fire("fire").expect_xs(&[1.0]);
    run.fire("fade").tick().expect_x(0.0);
    assert!(!run.shot_state().active);
    run.fire("fade").tick().expect_x(0.0);
    assert!(!run.shot_state().active, "a request never starts a shot");

    // A fire during a fade-out plays the shot again from its start (Godot), fading in anew.
    let mut run = Run::new(&Shot::new("shot").fades(0.25, 0.5).graph());
    run.fire("fire").ticks(3);
    run.fire("fade").expect_xs(&[0.75]);
    run.fire("fire").expect_xs(&[0.5, 1.0, 1.0]);
    assert_eq!(run.shot_state().fading_out, None);
}

#[test]
fn a_second_fade_out_request_is_ignored() {
    let mut run = Run::new(&Shot::new("shot").fades(0.25, 0.5).graph());
    run.fire("fire").ticks(3);
    run.fire("fade").expect_xs(&[0.75]);
    run.fire("fade").expect_xs(&[0.5]);
    assert_eq!(run.shot_state().fading_out, Some(1.0), "still the first");
    run.fire("fade").expect_xs(&[0.25, 0.0]);
    // A fire beside a fade-out request is ignored too: the fade-out wins.
    let mut run = Run::new(&Shot::new("shot").fades(0.25, 0.5).graph());
    run.fire("fire").ticks(3);
    run.fire("fade").fire("fire").expect_xs(&[0.75, 0.5]);
}

#[test]
fn autorestart_replays_after_its_delay() {
    // A 0.5 s shot ends on tick 4; 0.5 s later (ticks 5–8 count it down) it plays again on tick
    // 9, from its start, and again on tick 17.
    let mut run = Run::new(&Shot::new("short").restarts(0.5, 0.0).graph());
    run.fire("fire").expect_xs(&[1.0, 1.0, 1.0]);
    assert_eq!(run.shot_state().fires, 1);
    run.tick().expect_x(0.0);
    assert_eq!(run.shot_state().restart_in, Some(0.5), "armed at the end");
    run.expect_xs(&[0.0, 0.0, 0.0, 0.0]);
    assert_eq!(run.shot_state().restart_in, Some(0.0));
    run.expect_xs(&[1.0, 1.0, 1.0, 0.0]);
    assert_eq!(run.shot_state().fires, 2, "a replay counts as a fire");
    run.expect_xs(&[0.0, 0.0, 0.0, 0.0, 1.0]);
    assert_eq!(run.shot_state().fires, 3);

    // No delay: the next tick.
    let mut run = Run::new(&Shot::new("short").restarts(0.0, 0.0).graph());
    run.fire("fire").expect_xs(&[1.0, 1.0, 1.0, 0.0, 1.0]);

    // The end of a requested fade-out arms it too (Godot).
    let mut run = Run::new(
        &Shot::new("shot")
            .fades(0.0, 0.25)
            .restarts(0.5, 0.0)
            .graph(),
    );
    run.fire("fire").expect_xs(&[1.0, 1.0]);
    run.fire("fade").expect_xs(&[0.5, 0.0]);
    assert_eq!(run.shot_state().restart_in, Some(0.5));
    run.expect_xs(&[0.0, 0.0, 0.0, 0.0, 1.0]);

    // Without autorestart the shot plays once.
    let mut run = Run::new(&Shot::new("short").graph());
    run.fire("fire").ticks(3);
    run.expect_xs(&[0.0; 12]);
    assert_eq!(run.shot_state().restart_in, None);
}

/// A delay the ticks don't divide ends at 0 seconds left, never below, then the shot replays.
#[test]
fn a_restart_countdown_stops_at_zero() {
    let mut run = Run::new(&Shot::new("short").restarts(0.3, 0.0).graph());
    run.fire("fire").ticks(4);
    run.expect_xs(&[0.0, 0.0, 0.0]);
    assert_eq!(run.shot_state().restart_in, Some(0.0));
    run.expect_xs(&[1.0]);
}

#[test]
fn abort_cancels_a_pending_restart_but_fire_resumes_it() {
    let mut run = Run::new(&Shot::new("short").restarts(0.5, 0.0).graph());
    run.fire("fire").ticks(4);
    assert_eq!(run.shot_state().restart_in, Some(0.5));
    run.tick();
    run.fire("abort").tick();
    assert_eq!(run.shot_state().restart_in, None, "abort cancels it");
    run.expect_xs(&[0.0; 6]);
    // Autorestart is still on: a fire plays, and its end arms the next replay.
    run.fire("fire").expect_xs(&[1.0, 1.0, 1.0, 0.0]);
    assert_eq!(run.shot_state().restart_in, Some(0.5));
    run.expect_xs(&[0.0, 0.0, 0.0, 0.0, 1.0]);

    // A fade-out request while waiting cancels the replay too (Godot).
    let mut run = Run::new(&Shot::new("short").restarts(0.5, 0.0).graph());
    run.fire("fire").ticks(5);
    run.fire("fade").tick();
    assert_eq!(run.shot_state().restart_in, None);
    run.expect_xs(&[0.0; 6]);
}

#[test]
fn abort_on_reset_behaves_as_documented() {
    // A reset is the parent restarting the node: here the machine re-entering `shooting` with
    // `reset`. The shot (x = 10 + its time) leaves at 0.25 s and returns three ticks later.
    for abort_on_reset in [false, true] {
        let mut shot = Shot::new("ramp");
        shot.abort_on_reset = abort_on_reset;
        let mut run = Run::new(&shot.in_machine());
        run.fire("fire").expect_xs(&[10.125, 10.25]);
        run.fire("go_away").expect_xs(&[-1.0, -1.0, -1.0]);
        run.fire("go_back").tick();
        if abort_on_reset {
            // Stopped as by an abort: the base plays.
            run.expect_x(0.0);
            assert!(!run.shot_state().active);
        } else {
            // Godot's default: the shot carries on where it was.
            run.expect_x(10.375);
            assert!(run.shot_state().active);
        }
    }

    // A shot fading out when reset stops either way (Godot ends a fade on a reset).
    for abort_on_reset in [false, true] {
        let mut shot = Shot::new("ramp").fades(0.0, 0.5);
        shot.abort_on_reset = abort_on_reset;
        let mut run = Run::new(&shot.in_machine());
        run.fire("fire").ticks(1);
        run.fire("fade").ticks(1);
        run.fire("go_away").ticks(2);
        run.fire("go_back").tick().expect_x(0.0);
        assert!(!run.shot_state().active, "abort_on_reset {abort_on_reset}");
        assert_eq!(run.shot_state().fading_out, None);
    }

    // A pending replay and the fire count survive a reset either way; the countdown resumes on
    // the reset tick.
    for abort_on_reset in [false, true] {
        let mut shot = Shot::new("short").restarts(1.0, 0.0);
        shot.abort_on_reset = abort_on_reset;
        let mut run = Run::new(&shot.in_machine());
        run.fire("fire").ticks(4);
        assert_eq!(run.shot_state().restart_in, Some(1.0));
        run.fire("go_away").ticks(1);
        run.fire("go_back").tick();
        assert_eq!(run.shot_state().restart_in, Some(0.875));
        assert_eq!(run.shot_state().fires, 1);
        run.ticks(7).expect_x(0.0);
        run.tick().expect_x(1.0);
        assert_eq!(run.shot_state().fires, 2, "abort_on_reset {abort_on_reset}");
    }
}

#[test]
fn abort_and_fade_out_event_shares() {
    // The base raises "b" and the shot "s" once per tick; shares are the one-shot's blend.
    let mut shot = Shot::new("shot_marked").fades(0.25, 0.5);
    shot.base = "base_marked";
    let mut run = Run::new(&shot.graph());
    run.fire("fire").tick();
    run.expect_events(&[("b", 0.5), ("s", 0.5)]);
    run.tick();
    run.expect_events(&[("s", 1.0)]);
    run.fire("fade").tick();
    run.expect_events(&[("b", 0.25), ("s", 0.75)]);
    run.tick();
    run.expect_events(&[("b", 0.5), ("s", 0.5)]);
    run.tick();
    run.expect_events(&[("b", 0.75), ("s", 0.25)]);
    // The tick the fade-out ends: the shot's share is 0, so its events are dropped.
    run.tick();
    run.expect_events(&[("b", 1.0)]);

    // An abort: the shot doesn't play that tick, so only the base raises, at full share.
    run.fire("fire").tick();
    run.expect_events(&[("b", 0.5), ("s", 0.5)]);
    run.fire("abort").tick();
    run.expect_events(&[("b", 1.0)]);

    // Filtered: the base keeps its full share throughout (the M2 rule).
    let mut shot = Shot::new("shot_marked").fades(0.25, 0.5);
    shot.base = "base_marked";
    shot.filter = vec!["arm".into()];
    let mut run = Run::new(&shot.graph());
    run.fire("fire").ticks(2);
    run.fire("fade").tick();
    run.expect_events(&[("b", 1.0), ("s", 0.75)]);
    run.fire("abort").tick();
    run.expect_events(&[("b", 1.0)]);
}

/// The random extra Q9 specifies: blake3(sim seed ‖ entity id ‖ node index ‖ fires), its first
/// 24 bits as a fraction of 1.
fn draw(seed: &[u8; 32], entity: EntityId, node: u32, fires: u32) -> f32 {
    let mut hasher = blake3::Hasher::new();
    hasher.update(seed);
    hasher.update(entity.as_uuid().as_bytes());
    hasher.update(&node.to_le_bytes());
    hasher.update(&fires.to_le_bytes());
    let bytes = hasher.finalize();
    let word = u32::from_le_bytes(bytes.as_bytes()[..4].try_into().unwrap());
    (word >> 8) as f32 / (1u32 << 24) as f32
}

#[test]
fn random_restart_delay_is_seeded_by_world_entity_node_and_fire() {
    let graph = Shot::new("short").restarts(0.5, 2.0).graph();
    let restart = |seed: [u8; 32], id: &str| {
        let mut run = Run::seeded(&graph, GraphSeed::new(seed, entity(id)));
        run.fire("fire").ticks(4);
        let first = run.shot_state().restart_in.unwrap();
        // Wait out the delay and the next play; return both draws.
        while run.shot_state().fires < 2 {
            run.tick();
        }
        run.ticks(3);
        (first, run.shot_state().restart_in.unwrap())
    };
    let other = "018bcfe5-6800-7000-a424-6c55076b1381";
    // The one-shot `root` is node 1 (name order: base, root, swing).
    for (seed, id) in [([7; 32], ENTITY), ([7; 32], other), ([9; 32], ENTITY)] {
        let (first, second) = restart(seed, id);
        let want = |fires| 0.5 + 2.0 * draw(&seed, entity(id), 1, fires);
        assert!((first - want(1)).abs() < EPS, "{first} vs {}", want(1));
        assert!((second - want(2)).abs() < EPS, "{second} vs {}", want(2));
        assert!((0.5..2.5).contains(&first) && (0.5..2.5).contains(&second));
    }
    assert_ne!(restart([7; 32], ENTITY), restart([7; 32], other));
    assert_ne!(restart([7; 32], ENTITY), restart([9; 32], ENTITY));
    assert_eq!(
        restart([7; 32], ENTITY),
        restart([7; 32], ENTITY),
        "replays exactly"
    );
}

#[test]
fn a_corrupt_one_shot_state_is_reset_not_trusted() {
    let graph = Shot::new("short").restarts(0.5, 0.0).graph();
    for corrupt in [
        NodeState {
            restart_in: Some(f32::NAN),
            ..NodeState::default()
        },
        NodeState {
            active: true,
            fading_out: Some(f32::INFINITY),
            ..NodeState::default()
        },
        NodeState {
            active: true,
            fading_out: Some(1.5),
            ..NodeState::default()
        },
    ] {
        let mut run = Run::new(&graph);
        run.state.nodes[1] = corrupt.clone();
        run.tick().expect_x(0.0);
        assert_eq!(run.state.nodes[1], NodeState::default(), "{corrupt:?}");
    }
}

#[test]
fn abort_beats_a_fade_out_request_on_the_same_tick() {
    // One request per tick, abort over fade-out (ADR-0282 point 8: an abort stops at once).
    let mut run = Run::new(&Shot::new("shot").fades(0.25, 0.5).graph());
    run.fire("fire").expect_xs(&[0.5, 1.0, 1.0]);
    run.fire("fade").fire("abort").tick().expect_x(0.0);
    assert!(!run.shot_state().active, "stopped at once, not fading");
    assert_eq!(run.shot_state().fading_out, None);
    run.expect_xs(&[0.0, 0.0]);
}

#[test]
fn a_reset_restarts_the_one_shots_base() {
    // The base shows its own time (x = 10 + t). The machine re-enters `shooting` with `reset`.
    let mut shot = Shot::new("short");
    shot.base = "ramp";
    let mut run = Run::new(&shot.in_machine());
    run.expect_xs(&[10.125, 10.25, 10.375]);
    run.fire("go_away").expect_xs(&[-1.0, -1.0, -1.0]);
    // Restarted at 0 and advanced one tick, not resumed at 0.375.
    run.fire("go_back").tick().expect_x(10.125);
}

/// The one-shot's live state is the bool `<node>-active` (Godot's `parameters/<node>/active`,
/// Unreal's `Montage_IsActive`): true from the fire through its fade-out, false after (M21 21.67).
#[test]
fn active_is_readable_through_play_and_fade_out() {
    let mut run = Run::new(&Shot::new("shot").fades(0.25, 0.5).graph());
    run.tick();
    assert!(!run.player.one_shot_playing("root"), "not fired yet");
    assert_eq!(run.player.bools.get("root-active"), Some(&false));
    run.fire("fire").ticks(3);
    assert!(run.player.one_shot_playing("root"), "playing");
    run.fire("fade").tick().expect_x(0.75);
    assert!(run.player.one_shot_playing("root"), "fading out");
    run.expect_xs(&[0.5, 0.25]);
    assert!(run.player.one_shot_playing("root"), "still fading");
    run.expect_xs(&[0.0]);
    assert!(!run.player.one_shot_playing("root"), "faded out");

    // A shot played to its end: active over its 2 s, false the tick it ends.
    let mut run = Run::new(&Shot::new("shot").graph());
    run.fire("fire").ticks(15);
    assert!(run.player.one_shot_playing("root"));
    run.ticks(1);
    assert!(!run.player.one_shot_playing("root"), "ended");
}
