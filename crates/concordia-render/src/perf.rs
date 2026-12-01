//! Per-pass GPU timing (M4 phase 4.1a): `PassTimer` wraps render-graph passes in RHI timer scopes,
//! and the frame's scopes become named pass times in `render.stats`.

use concordia_reflect::Reflect;
use concordia_rhi::{Command, CommandList, GpuTiming, TimerScope};
use serde::{Deserialize, Serialize};

/// Whether a frame's passes were timed.
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum PassTiming {
    /// Perf mode is off (normal frames are not split per pass).
    #[default]
    off,
    /// Perf mode is on but the device cannot time passes (or they are masked).
    unsupported,
    /// Each pass was timed.
    measured,
}

/// One pass's GPU time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PassTime {
    /// The render-graph pass (or `lights.cluster`).
    pub name: String,
    /// When it started, in ms from the frame's first timed pass.
    pub start_ms: f64,
    /// Its GPU time (ms).
    pub gpu_ms: f64,
}

/// Wraps passes in timer scopes (and, where the device times draws, spans of draws inside a pass
/// in draw-timer scopes) and remembers their names.
#[derive(Debug, Default)]
pub struct PassTimer {
    names: Vec<String>,
    draws: bool,
}

impl PassTimer {
    /// A timer with no passes yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Also times spans of draws inside passes ([`PassTimer::begin_draws`]); only for devices
    /// whose granularity `times_draws`.
    pub fn timing_draws(mut self, on: bool) -> Self {
        self.draws = on;
        self
    }

    /// True if [`PassTimer::begin_draws`] records anything.
    pub fn times_draws(&self) -> bool {
        self.draws
    }

    /// Opens a draw-timer scope named `name` inside a render pass in `commands` (nothing unless
    /// the timer times draws).
    pub fn begin_draws(&mut self, commands: &mut Vec<Command>, name: &str) {
        if self.draws {
            commands.push(Command::BeginDrawTimer(TimerScope(self.names.len() as u32)));
            self.names.push(name.to_owned());
        }
    }

    /// Closes the open draw-timer scope (nothing unless the timer times draws).
    pub fn end_draws(&self, commands: &mut Vec<Command>) {
        if self.draws {
            commands.push(Command::EndDrawTimer);
        }
    }

    /// Opens a scope for pass `name` in `commands`.
    pub fn begin(&mut self, commands: &mut CommandList, name: &str) {
        let scope = TimerScope(self.names.len() as u32);
        commands.push(Command::BeginTimer(scope));
        self.names.push(name.to_owned());
    }

    /// Closes the open scope.
    pub fn end(&self, commands: &mut CommandList) {
        commands.push(Command::EndTimer);
    }

    /// The timed passes' names, in scope order.
    pub fn names(&self) -> &[String] {
        &self.names
    }
}

/// Names `timing`'s scopes with `names` (scope `i` is pass `names[i]`). Scopes sharing a name
/// (the draw spans of `sparx.draw`, inside `forward`) are one entry: their times summed, starting
/// at the first.
pub fn pass_times(names: &[String], timing: &GpuTiming) -> Vec<PassTime> {
    let mut times: Vec<PassTime> = Vec::new();
    for s in &timing.scopes {
        let Some(name) = names.get(s.scope.0 as usize) else {
            continue;
        };
        match times.iter_mut().find(|t| &t.name == name) {
            Some(t) => t.gpu_ms += s.ms(),
            None => times.push(PassTime {
                name: name.clone(),
                start_ms: s.start_ms,
                gpu_ms: s.ms(),
            }),
        }
    }
    times
}
