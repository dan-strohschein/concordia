//! M21 21.30: the SDK's tweens. `create_tween` hands out non-zero handles that differ within a run
//! and repeat for the same seed; `play_tween` records one `TweenControl::Start` signal carrying the
//! laid-out timeline, `kill_tween` and `control_tween` their ops; a bad tween records nothing.

use concordia_core::id::{DeterministicIdGen, IdSource};
use concordia_reflect::Reflect;
use concordia_reflect::wire::WireColumn;
use concordia_script_guest::protocol::{Batch, Command, Target, TickContext, Value};
use concordia_script_guest::{RunCtx, Transition, TweenControl, TweenOp};

fn control(value: &Value) -> TweenControl {
    assert_eq!(value.name, TweenControl::type_info().name);
    let column = WireColumn::from_bytes(TweenControl::type_info(), 1, value.data.clone()).unwrap();
    column.read(0).unwrap()
}

fn signals(commands: &[Command]) -> Vec<(Target, TweenControl)> {
    commands
        .iter()
        .map(|c| match c {
            Command::Signal(target, value) => (*target, control(value)),
            other => panic!("not a signal: {other:?}"),
        })
        .collect()
}

fn ids(seed: u64) -> Vec<u64> {
    let batch = Batch::default();
    let mut sink = |_: &str| {};
    let tick = TickContext {
        seed,
        ..TickContext::default()
    };
    let mut ctx = RunCtx::new(tick, &batch, &mut sink);
    (0..64).map(|_| ctx.create_tween().id()).collect()
}

#[test]
fn handles_are_non_zero_unique_in_a_run_and_repeat_for_a_seed() {
    let first = ids(42);
    let mut sorted = first.clone();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), first.len());
    assert!(first.iter().all(|id| *id != 0));
    assert_eq!(first, ids(42), "deterministic");
    assert_ne!(first, ids(43), "per processor and tick");
}

#[test]
fn play_kill_and_control_record_tween_control_signals() {
    let owner = DeterministicIdGen::new(1).next_id().unwrap();
    let batch = Batch::default();
    let mut sink = |_: &str| {};
    let mut ctx = RunCtx::new(TickContext::default(), &batch, &mut sink);

    let mut tween = ctx.create_tween();
    tween
        .tween_property(None, "Transform", "/scale", &[2.0, 2.0, 2.0], 0.3)
        .trans(Transition::Back);
    tween.chain().tween_callback(None, "queue_free", "");
    let id = ctx.play_tween(owner, &tween).unwrap();
    ctx.kill_tween(owner, id).unwrap();
    ctx.control_tween(owner, id, TweenOp::SetPlayRate(2.0))
        .unwrap();

    let mut empty = ctx.create_tween();
    empty.set_loops(2);
    assert!(ctx.play_tween(owner, &empty).is_err(), "no tweeners");

    let recorded = signals(&ctx.finish().commands);
    assert_eq!(recorded.len(), 3, "the bad tween recorded nothing");
    assert!(
        recorded
            .iter()
            .all(|(t, c)| *t == Target::Entity(owner) && c.timeline == id)
    );
    let TweenOp::Start(timeline) = &recorded[0].1.op else {
        panic!("a start: {:?}", recorded[0].1.op)
    };
    assert_eq!((timeline.id, timeline.tracks.len()), (id, 2));
    assert!((timeline.length - 0.3).abs() < 1e-6);
    assert_eq!(recorded[1].1.op, TweenOp::Kill);
    assert_eq!(recorded[2].1.op, TweenOp::SetPlayRate(2.0));
}
