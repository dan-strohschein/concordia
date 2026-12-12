//! The world's three clocks (M21 21.33; Unreal's `GetTimeSeconds`, `GetUnpausedTimeSeconds` and
//! `GetRealTimeSeconds`): game time is dilated and stops while paused, unpaused time is dilated,
//! real time is neither; time dilation clamps as Unreal's does.

use std::num::NonZeroUsize;

use concordia_core::jobs::JobSystem;
use concordia_core::time::TickRate;
use concordia_terra::{GamePause, Schedule, SimClock, SimLoop, TimeScale, World};

const STEP: f64 = 1.0 / 60.0;

fn run(world: &mut World, sim: &mut SimLoop, ticks: u32) {
    let jobs = JobSystem::new(NonZeroUsize::new(1).unwrap()).unwrap();
    sim.step(world, &jobs, ticks);
}

fn clock(world: &World) -> SimClock {
    *world.resource::<SimClock>().unwrap()
}

fn close(got: f64, expected: f64, what: &str) {
    assert!(
        (got - expected).abs() < 1e-12,
        "{what}: {got} != {expected}"
    );
}

#[test]
fn game_time_stops_while_paused_and_real_time_ignores_dilation() {
    let mut world = World::new();
    let mut sim = SimLoop::new(TickRate::HZ_60, Schedule::new(), &mut world).unwrap();
    run(&mut world, &mut sim, 2);
    world.resource_mut::<SimClock>().unwrap().time_scale = TimeScale::new(0.5).unwrap();
    run(&mut world, &mut sim, 2);
    world.insert_resource(GamePause { paused: true });
    run(&mut world, &mut sim, 3);
    world.insert_resource(GamePause { paused: false });
    run(&mut world, &mut sim, 1);

    let c = clock(&world);
    assert_eq!(c.tick.0, 8);
    close(c.real_time, 8.0 * STEP, "real time: every tick, unscaled");
    close(
        c.time,
        2.0 * STEP + 6.0 * 0.5 * STEP,
        "unpaused time: every tick, dilated",
    );
    close(
        c.game_time,
        2.0 * STEP + 3.0 * 0.5 * STEP,
        "game time: unpaused ticks, dilated",
    );
    close(c.step_seconds(), STEP, "one fixed step");
}

#[test]
fn a_frozen_clock_still_counts_real_time() {
    let mut world = World::new();
    let mut sim = SimLoop::new(TickRate::HZ_60, Schedule::new(), &mut world).unwrap();
    world.resource_mut::<SimClock>().unwrap().time_scale = TimeScale::new(0.0).unwrap();
    run(&mut world, &mut sim, 6);
    let c = clock(&world);
    assert_eq!((c.time, c.game_time), (0.0, 0.0), "hit-stop freezes them");
    close(c.real_time, 6.0 * STEP, "real time runs on");
}

#[test]
fn time_dilation_clamps_like_unreal() {
    assert_eq!(TimeScale::clamped(0.25).unwrap().get(), 0.25);
    assert_eq!(TimeScale::clamped(-3.0).unwrap().get(), 0.0);
    assert_eq!(TimeScale::clamped(500.0).unwrap().get(), TimeScale::MAX);
    assert_eq!(
        TimeScale::clamped(f32::INFINITY).unwrap().get(),
        TimeScale::MAX
    );
    assert!(TimeScale::clamped(f32::NAN).is_err());
}
