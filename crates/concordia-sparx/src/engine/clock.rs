//! The particle clock (ADR-0242 item 4): one particle step per simulation tick in play, by the
//! tick's scaled step; none while time is frozen. A frame simulates at most
//! `max_catch_up_ticks` steps: the newest ones; older steps are skipped and counted.

use std::collections::VecDeque;
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex, PoisonError};

/// One particle update: the step's number (1 for play's first unfrozen tick), the simulation
/// tick it ran on and its scaled seconds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParticleStep {
    /// Steps since play started, counting this one.
    pub step: u64,
    /// The simulation tick.
    pub tick: u64,
    /// Scaled seconds (always > 0).
    pub dt: f32,
}

/// The steps a frame should simulate, oldest first, and how many it skips.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FrameSteps {
    /// At most `max_catch_up_ticks` steps.
    pub steps: Vec<ParticleStep>,
    /// Steps dropped since the last frame because they didn't fit.
    pub skipped: u64,
}

/// Steps not yet simulated, bounded by the catch-up limit.
#[derive(Debug)]
struct Clock {
    max: NonZeroU32,
    steps: u64,
    queue: VecDeque<ParticleStep>,
    skipped: u64,
}

/// The play session's particle clock, shared by `vfx.triggers` (which advances it) and the
/// renderer (which takes each frame's steps); `Engine::play_state::<VfxPlay>()`.
#[derive(Debug, Clone)]
pub struct VfxPlay {
    clock: Arc<Mutex<Clock>>,
}

impl VfxPlay {
    /// A clock at step 0 keeping at most `max_catch_up_ticks` steps.
    pub fn new(max_catch_up_ticks: NonZeroU32) -> Self {
        Self {
            clock: Arc::new(Mutex::new(Clock {
                max: max_catch_up_ticks,
                steps: 0,
                queue: VecDeque::new(),
                skipped: 0,
            })),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Clock> {
        self.clock.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The number the next step will have.
    pub fn next_step(&self) -> u64 {
        self.lock().steps + 1
    }

    /// Steps run so far.
    pub fn steps(&self) -> u64 {
        self.lock().steps
    }

    /// The catch-up limit.
    pub fn max_catch_up_ticks(&self) -> NonZeroU32 {
        self.lock().max
    }

    /// Advances by tick `tick`'s scaled `dt`: a new step, or `None` when time is frozen
    /// (`dt` 0, or not finite).
    pub fn advance(&self, tick: u64, dt: f32) -> Option<ParticleStep> {
        if !(dt.is_finite() && dt > 0.0) {
            return None;
        }
        let mut clock = self.lock();
        clock.steps += 1;
        let step = ParticleStep {
            step: clock.steps,
            tick,
            dt,
        };
        clock.queue.push_back(step);
        while clock.queue.len() > clock.max.get() as usize {
            clock.queue.pop_front();
            clock.skipped += 1;
        }
        Some(step)
    }

    /// Takes the steps the next frame simulates.
    pub fn take_frame(&self) -> FrameSteps {
        let mut clock = self.lock();
        FrameSteps {
            steps: clock.queue.drain(..).collect(),
            skipped: std::mem::take(&mut clock.skipped),
        }
    }
}
