//! The deterministic fixed-step simulation loop.

use std::time::Duration;

use concordia_core::jobs::JobSystem;
use concordia_core::time::{Accumulator, Steps, Tick, TickRate};

use crate::net_side::{NetRunRole, PredictedRun};
use crate::schedule::{Schedule, SystemCtx};
use crate::world::World;

/// How fast simulated time runs relative to ticks: 1 is normal, 0 freezes it (hit-stop). Unreal's
/// global time dilation (`SetGlobalTimeDilation`), Godot's `Engine.time_scale`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimeScale(f32);

impl TimeScale {
    /// Normal speed.
    pub const ONE: TimeScale = TimeScale(1.0);
    /// The fastest scale gameplay may set (Unreal's default `MaxGlobalTimeDilation`).
    pub const MAX: f32 = 20.0;

    /// `scale` clamped to 0..=[`Self::MAX`], as Unreal clamps time dilation; NaN is an error.
    pub fn clamped(scale: f32) -> Result<Self, crate::error::EcsError> {
        match scale.is_nan() {
            true => Self::new(scale),
            false => Self::new(scale.clamp(0.0, Self::MAX)),
        }
    }

    /// A finite, non-negative scale.
    pub fn new(scale: f32) -> Result<Self, crate::error::EcsError> {
        if scale.is_finite() && scale >= 0.0 {
            Ok(Self(scale))
        } else {
            Err(crate::error::EcsError::InvalidValue {
                what: "time scale",
                expected: "finite and at least 0 (1 is normal speed, 0 freezes simulated time)",
                value: scale.to_string(),
            })
        }
    }

    /// The scale.
    pub fn get(self) -> f32 {
        self.0
    }
}

/// Simulation time, stored as a world resource (and hashed). Three clocks, as Unreal's world
/// keeps them (M21 21.33): [`time`](Self::time) is dilated and runs while paused
/// (`GetUnpausedTimeSeconds`), [`game_time`](Self::game_time) is dilated and stops while
/// [`GamePause`](crate::GamePause) is set (`GetTimeSeconds`), and
/// [`real_time`](Self::real_time) is neither (`GetRealTimeSeconds`). Real time sums unscaled
/// fixed steps, not the wall clock, so a replay reads the same values (ADR-0448).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SimClock {
    /// Ticks completed.
    pub tick: Tick,
    /// Fixed rate.
    pub rate: TickRate,
    /// Scale applied to each tick's simulated time.
    pub time_scale: TimeScale,
    /// Simulated seconds elapsed (the sum of scaled steps, paused ticks included).
    pub time: f64,
    /// Simulated seconds elapsed in unpaused ticks.
    pub game_time: f64,
    /// Unscaled seconds elapsed (the sum of fixed steps, paused ticks included).
    pub real_time: f64,
}

impl SimClock {
    /// A clock at tick 0 running at `rate`, normal speed.
    pub fn new(rate: TickRate) -> Self {
        Self {
            tick: Tick(0),
            rate,
            time_scale: TimeScale::ONE,
            time: 0.0,
            game_time: 0.0,
            real_time: 0.0,
        }
    }

    /// Unscaled seconds per tick.
    pub fn step_seconds(&self) -> f64 {
        1.0 / f64::from(self.rate.hz())
    }

    /// Ends a tick that simulated `dt` scaled seconds; a `paused` tick leaves game time alone.
    fn advance(&mut self, dt: f64, paused: bool) {
        self.real_time += self.step_seconds();
        self.tick = Tick(self.tick.0.saturating_add(1));
        self.time += dt;
        if !paused {
            self.game_time += dt;
        }
    }
}

/// Keeps the loop's `role` as a world resource, for what runs outside its schedule (scripts' end
/// of play). A world that never leaves standalone has none.
fn publish_role(world: &mut World, role: NetRunRole) {
    if role != NetRunRole::Standalone || world.resource::<NetRunRole>().is_some() {
        world.insert_resource(role);
    }
}

/// Runs a schedule at a fixed rate; time comes only from `step` counts or `advance` durations.
pub struct SimLoop {
    rate: TickRate,
    schedule: Schedule,
    acc: Accumulator,
}

impl SimLoop {
    /// A loop running `schedule` (plus Terra's built-in processors) at `rate` on `world`; an
    /// invalid schedule is an error.
    pub fn new(
        rate: TickRate,
        schedule: Schedule,
        world: &mut World,
    ) -> Result<Self, crate::error::ScheduleError> {
        let mut full = Schedule::new();
        full.add_processor(crate::timer::timers_processor());
        full.append(schedule);
        full.plan(world)?;
        publish_role(world, full.net_role());
        let sim = Self {
            rate,
            schedule: full,
            acc: Accumulator::new(rate),
        };
        sim.clock(world);
        if world.resource::<crate::TerraStats>().is_none() {
            world.insert_resource(crate::TerraStats::default());
        }
        Ok(sim)
    }

    /// The fixed rate.
    pub fn rate(&self) -> TickRate {
        self.rate
    }

    /// Changes the fixed rate, keeping the schedule and the tick count; the world's clock follows.
    pub fn set_rate(&mut self, world: &mut World, rate: TickRate) {
        self.rate = rate;
        self.acc = Accumulator::new(rate);
        self.clock(world).rate = rate;
    }

    /// The schedule.
    pub fn schedule(&self) -> &Schedule {
        &self.schedule
    }

    /// The schedule, for adding systems.
    pub fn schedule_mut(&mut self) -> &mut Schedule {
        &mut self.schedule
    }

    /// Runs the schedule as `role` from the next tick on (a network session started or stopped);
    /// a role it can't be planned for is an error and changes nothing.
    pub fn set_net_role(
        &mut self,
        world: &mut World,
        role: NetRunRole,
    ) -> Result<(), crate::error::ScheduleError> {
        let before = self.schedule.net_role();
        if role == before {
            return Ok(());
        }
        if let Err(e) = self.schedule.set_net_role(role).plan(world) {
            self.schedule.set_net_role(before).plan(world)?;
            return Err(e);
        }
        publish_role(world, role);
        Ok(())
    }

    /// Runs exactly `ticks` fixed steps; each first delivers the signals raised before it, then
    /// advances simulated time by the step times the clock's time scale, then runs the
    /// schedule's tick-end systems and end-of-tick hooks.
    pub fn step(&mut self, world: &mut World, jobs: &JobSystem, ticks: u32) {
        for _ in 0..ticks {
            self.tick(world, jobs, None);
        }
    }

    /// One fixed step, observed after each wave and phase flush when `observe` is given.
    fn tick(
        &mut self,
        world: &mut World,
        jobs: &JobSystem,
        observe: Option<crate::schedule::Observer<'_>>,
    ) {
        let base = 1.0 / f64::from(self.rate.hz());
        world.signals.deliver(&world.entities);
        let paused = crate::pause::is_paused(world);
        let clock = *self.clock(world);
        let dt_exact = base * f64::from(clock.time_scale.get());
        let ctx = SystemCtx {
            jobs,
            tick: clock.tick,
            dt: dt_exact as f32,
            dt_exact,
            role: self.schedule.net_role(),
            predicted: PredictedRun::No,
        };
        match observe {
            Some(observe) => self.schedule.run_observed(world, &ctx, observe),
            None => self.schedule.run(world, &ctx),
        }
        self.clock(world).advance(dt_exact, paused);
        self.schedule.run_tick_end_systems(world, &ctx);
        self.schedule.run_tick_end(world);
    }

    /// Runs one fixed step like [`SimLoop::step`], calling `observe` with a label and the world
    /// after each wave of systems and each phase's command flush (diagnostics: naming the
    /// system where two runs diverge).
    pub fn step_observed(
        &mut self,
        world: &mut World,
        jobs: &JobSystem,
        observe: &mut dyn FnMut(&str, &World),
    ) {
        self.tick(world, jobs, Some(observe));
    }

    /// Real time until the next tick is due.
    pub fn until_next_step(&self) -> Duration {
        self.acc.until_next_step()
    }

    /// How far toward the next tick the simulation is, in [0, 1) (for interpolated drawing).
    pub fn fraction(&self) -> f32 {
        self.acc.fraction()
    }

    /// Adds real elapsed time and runs the steps now due.
    pub fn advance(&mut self, world: &mut World, jobs: &JobSystem, real: Duration) -> Steps {
        let steps = self.take_due(real);
        self.step(world, jobs, steps.steps);
        steps
    }

    /// Adds real elapsed time and returns the steps now due without running them (the caller
    /// steps them one at a time, e.g. to change levels between ticks; M21 21.35).
    pub fn take_due(&mut self, real: Duration) -> Steps {
        self.acc.push(real)
    }

    fn clock<'w>(&self, world: &'w mut World) -> &'w mut SimClock {
        if world.resource::<SimClock>().is_none() {
            world.insert_resource(SimClock::new(self.rate));
        }
        world.resource_mut::<SimClock>().expect("inserted above")
    }
}
