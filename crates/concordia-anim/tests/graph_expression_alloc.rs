//! Advance expressions allocate nothing per tick (M13 13.5b): a counting global allocator watches
//! an expression read through the player's parameters, and a state machine taking expression
//! transitions back and forth.

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};

use common::joint;
use concordia_anim::{AnimGraphPlayer, BoundClip, BoundGraph, GraphParams, Skeleton};
use concordia_assets::anim_graph_expr::Expr;
use concordia_assets::{
    AdvanceMode, AnimGraph, AnimNode, AssetRef, Channel, ChannelPath, ClipData, FadeCurve,
    Interpolation, Parameter, StateTransition, SwitchMode,
};
use concordia_core::math::Vec3;

/// Counts allocations made on a thread while it is watching.
struct Counting;

static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static WATCHING: Cell<bool> = const { Cell::new(false) };
}

fn note() {
    if WATCHING.try_with(Cell::get).unwrap_or(false) {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
    }
}

// SAFETY: every call is forwarded unchanged to the system allocator; counting has no effect on
// the memory handed out.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note();
        // SAFETY: the caller upholds `alloc`'s contract, which `System` shares.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note();
        // SAFETY: as for `alloc`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        note();
        // SAFETY: `ptr` came from this allocator, which is `System` underneath.
        unsafe { System.realloc(ptr, layout, new_size) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` came from this allocator, which is `System` underneath.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: Counting = Counting;

/// Allocations `f` makes on this thread.
fn allocations(f: impl FnOnce()) -> usize {
    let before = ALLOCATIONS.load(Ordering::Relaxed);
    WATCHING.with(|w| w.set(true));
    f();
    WATCHING.with(|w| w.set(false));
    ALLOCATIONS.load(Ordering::Relaxed) - before
}

const FILE: &str = "018bcfe5-6800-7000-a424-6c55076b137f";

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
        properties: Vec::new(),
    }
}

fn auto(from: &str, to: &str, expression: &str) -> StateTransition {
    StateTransition {
        from: from.to_owned(),
        to: to.to_owned(),
        switch: SwitchMode::Immediate,
        advance: AdvanceMode::Auto,
        condition: None,
        expression: Some(expression.to_owned()),
        xfade: 0.0,
        curve: FadeCurve::Linear,
        reset: true,
        priority: 1,
        break_loop_at_end: true,
        trigger_time: None,
    }
}

fn parameters() -> AnimGraph {
    let mut g = AnimGraph {
        root: "moves".into(),
        ..AnimGraph::default()
    };
    for (name, p) in [
        ("speed", Parameter::Float(0.0)),
        ("stance", Parameter::Int(3)),
        ("ready", Parameter::Bool(true)),
        ("jump", Parameter::Trigger),
    ] {
        g.parameters.insert(name.into(), p);
    }
    g
}

fn player() -> AnimGraphPlayer {
    let mut player = AnimGraphPlayer::new(format!("asset:{FILE}").parse().unwrap());
    player.floats.insert("speed".into(), 2.5);
    player.triggers.push("jump".into());
    player
}

#[test]
fn expression_evaluation_allocates_nothing() {
    let graph = parameters();
    let player = player();
    let params = GraphParams::new(&graph.parameters, &player);
    let checked = Expr::parse("(speed * stance > 7 || jump) && ready && 10 / (stance - 3) > 0")
        .unwrap()
        .check(&graph.parameters)
        .unwrap();
    let fine = Expr::parse("-speed / 2 < stance && !(jump && !ready)")
        .unwrap()
        .check(&graph.parameters)
        .unwrap();
    let count = allocations(|| {
        for _ in 0..100 {
            assert!(checked.eval(&params).is_err(), "10 / 0");
            assert_eq!(fine.eval(&params), Ok(true));
        }
    });
    assert_eq!(
        count, 0,
        "reading parameters and evaluating allocate nothing"
    );
}

#[test]
fn a_machine_taking_expression_transitions_allocates_nothing_per_tick() {
    let mut graph = parameters();
    for state in ["idle", "run"] {
        graph.nodes.insert(
            state.into(),
            AnimNode::Clip {
                clip: clip_ref(state),
                looping: true,
                start_position: 0.0,
            },
        );
    }
    graph.nodes.insert(
        "moves".into(),
        AnimNode::StateMachine {
            states: [("idle", "idle"), ("run", "run")]
                .into_iter()
                .map(|(s, n)| (s.to_owned(), n.to_owned()))
                .collect(),
            start: "idle".into(),
            transitions: vec![
                auto("idle", "run", "speed > 1 && 10 / stance > 1"),
                auto("run", "idle", "speed <= 1 || stance == 0"),
            ],
            max_transitions_per_tick: 1,
        },
    );
    let skeleton = Skeleton::new(vec![joint("hip", None, Vec3::ZERO)]).unwrap();
    let clips = [hold("idle", 1.0), hold("run", 3.0)];
    let bound = BoundGraph::bind(&graph, &skeleton, &mut |r| {
        let data = clips.iter().find(|c| clip_ref(&c.name) == *r).unwrap();
        BoundClip::bind(data, &skeleton)
    })
    .unwrap();
    let mut player = AnimGraphPlayer::new(format!("asset:{FILE}").parse().unwrap());
    let mut state = bound.initial_state();
    let mut pose = skeleton.rest_pose();
    // Speeds that switch every other tick, and stances that divide by zero now and then.
    let script: Vec<(f32, i32)> = (0..64).map(|i| ((i % 4) as f32, i % 3)).collect();
    let seed = concordia_anim::GraphSeed::new([0; 32], FILE.parse().unwrap());
    let mut tick = |player: &mut AnimGraphPlayer, (speed, stance): (f32, i32)| {
        *player.floats.get_mut("speed").unwrap() = speed;
        *player.ints.get_mut("stance").unwrap() = stance;
        bound
            .evaluate(0.125, &seed, player, &mut state, &skeleton, &mut pose)
            .unwrap();
    };
    player.floats.insert("speed".into(), 0.0);
    player.ints.insert("stance".into(), 0);
    for step in script.iter().take(8) {
        tick(&mut player, *step);
    }
    let count = allocations(|| {
        for step in &script {
            tick(&mut player, *step);
        }
    });
    assert_eq!(count, 0, "a warmed-up machine allocates nothing per tick");
}
