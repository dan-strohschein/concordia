//! Process mode (M21 21.87, ADR-0523): Godot's `AnimationMixer.callback_mode_process` against
//! the engine's fixed tick, over a run whose frame time varies. Godot's class reference: the
//! physics mode processes animation in physics frames (fixed `physics_ticks_per_second` steps),
//! the idle mode in process frames (each rendered frame's delta). The engine samples players on
//! its tick and draws once per tick (ADR-0063, the render module's `after_sim`).

use std::time::Duration;

use concordia_anim::advance;
use concordia_core::time::{Accumulator, TickRate};

/// A looping clip's length (s).
const CLIP: f32 = 1.3;
/// Ticks per second, Godot's default `physics_ticks_per_second` and the engine's default.
const HZ: u32 = 60;
/// Frame times in µs: steady, hitches, fast frames, never tick-aligned and never past Godot's
/// default 8 physics steps per frame.
const FRAMES_US: [u64; 12] = [
    16_667, 16_900, 33_100, 8_300, 6_944, 50_000, 7_100, 16_000, 99_000, 4_200, 21_500, 13_333,
];
/// The run's length in frames (the pattern repeats).
const RUN: usize = 600;

/// One frame of the run: its end (s) and the engine's clip time after it.
struct Frame {
    at: f64,
    engine: f32,
    ticks: u64,
}

/// The engine over the run: real frame times into the accumulator, each due tick advancing the
/// clip by the fixed step, as `anim.sample` does.
fn engine_run() -> Vec<Frame> {
    let mut acc = Accumulator::new(TickRate::from_hz(HZ).unwrap());
    let dt = 1.0 / HZ as f32;
    let (mut at_us, mut time, mut ticks) = (0u64, 0.0f32, 0u64);
    let mut out = Vec::with_capacity(RUN);
    for us in FRAMES_US.iter().cycle().take(RUN) {
        at_us += us;
        let steps = acc.push(Duration::from_micros(*us));
        assert_eq!(steps.dropped, 0, "the run stays under the catch-up cap");
        for _ in 0..steps.steps {
            time = advance(time, dt, CLIP, true);
        }
        ticks += u64::from(steps.steps);
        out.push(Frame {
            at: at_us as f64 / 1e6,
            engine: time,
            ticks,
        });
    }
    out
}

/// The distance between two clip times on the loop.
fn on_loop(a: f64, b: f32) -> f64 {
    let d = (a - f64::from(b)).rem_euclid(f64::from(CLIP));
    d.min(f64::from(CLIP) - d)
}

/// Godot's physics mode: a frame shows the clip at the physics frames run so far, `⌊t·hz⌋ / hz`.
/// The engine matches it at every frame of the run.
#[test]
fn physics_mode_matches_the_fixed_tick_at_every_frame() {
    let worst = engine_run()
        .iter()
        .map(|f| {
            let godot_ticks = (f.at * f64::from(HZ) + 1e-9).floor();
            assert_eq!(f.ticks as f64, godot_ticks, "tick count at {}s", f.at);
            on_loop(godot_ticks / f64::from(HZ), f.engine)
        })
        .fold(0.0, f64::max);
    assert!(worst < 1e-4, "worst clip-time error {worst}s");
}

/// Godot's idle mode: a frame shows the clip at the frame's own time `t`. The engine draws once
/// per tick, so at every instant it draws (a tick, `k / hz`) it shows exactly Godot's idle pose
/// there; at Godot's frames between ticks, which the engine doesn't draw, the clip time it last
/// drew trails by the time since that tick, under one step.
#[test]
fn idle_mode_matches_at_every_drawn_tick_and_trails_by_under_a_step_between() {
    let step = 1.0 / f64::from(HZ);
    let mut drawn_worst = 0.0f64;
    let mut between_worst = 0.0f64;
    for f in engine_run() {
        let tick_at = f.ticks as f64 * step;
        drawn_worst = drawn_worst.max(on_loop(tick_at, f.engine));
        between_worst = between_worst.max(on_loop(f.at, f.engine));
    }
    assert!(drawn_worst < 1e-4, "at the drawn ticks: {drawn_worst}s");
    assert!(
        between_worst < step,
        "between ticks the drawn pose trails by under a step: {between_worst}s"
    );
    assert!(
        between_worst > 0.5 * step,
        "the run has frames between ticks"
    );
}
