//! Simulation rules shared by the GPU runtime (`concordia-render::sparx`) and the CPU reference:
//! an instance's parameter values and how many particles a step asks to spawn (ADR-0241 item 2).
//!
//! Both sides call these functions with the same inputs, so spawn counts never differ between
//! them. Requests are clamped to free slots on the GPU (the excess is counted as `dropped`); here
//! they are only computed.

use std::collections::BTreeMap;

use crate::format::{Effect, Emitter, ParamValue, SpawnRule, Value};
use crate::reference::random::{RandomKey, sparx_argument_random};

/// A problem with an instance's inputs.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SimError {
    /// An override names no effect parameter.
    #[error("the effect has no parameter `{name}`")]
    UnknownParam {
        /// The override's name.
        name: String,
    },
    /// An override isn't a literal of the parameter's type.
    #[error("parameter `{name}` must be overridden by a literal of its type: {reason}")]
    Override {
        /// The parameter.
        name: String,
        /// What is wrong.
        reason: String,
    },
    /// A spawn rate the runtime can't evaluate.
    #[error("spawn rule {rule}: {reason}")]
    Rate {
        /// The rule's index in `Emitter::spawn`.
        rule: usize,
        /// What is wrong.
        reason: String,
    },
}

/// The effect's parameter values for one instance: the effect's defaults with the `VfxEffect`
/// component's literal `overrides` applied (type-checked).
pub fn instance_params(
    effect: &Effect,
    overrides: &BTreeMap<String, ParamValue>,
) -> Result<BTreeMap<String, Value>, SimError> {
    let mut params = effect.params.clone();
    for (name, value) in overrides {
        let slot = params
            .get_mut(name)
            .ok_or_else(|| SimError::UnknownParam { name: name.clone() })?;
        let fail = |reason: String| SimError::Override {
            name: name.clone(),
            reason,
        };
        match value {
            ParamValue::Lit(v) if v.ty() == slot.ty() => *slot = *v,
            ParamValue::Lit(v) => {
                return Err(fail(format!("{:?}, not {:?}", v.ty(), slot.ty())));
            }
            other => return Err(fail(format!("{other:?} is not a literal"))),
        }
    }
    Ok(params)
}

/// The emitter-time interval one particle step covers, in seconds since the instance started.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StepWindow {
    /// The instance's simulated time when the step starts.
    pub start: f64,
    /// Its time when the step ends (`start` plus the step's `dt`).
    pub end: f64,
}

/// What a step's spawn count depends on besides the emitter.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SpawnInputs<'a> {
    /// The instance's parameter values ([`instance_params`]).
    pub params: Option<&'a BTreeMap<String, Value>>,
    /// The emitter's instance seed (a `Random` rate is drawn once per instance from it).
    pub instance_seed: u64,
    /// The step's time interval.
    pub window: StepWindow,
    /// Metres the emitter had travelled at the window's start and end (`PerDistance`).
    pub travelled: StepWindow,
}

/// The particle id and module index a `Random` spawn rate draws with: no particle and no module
/// has them, so the draw is the instance's own.
pub const RATE_DRAW: u32 = u32::MAX;

/// Particles the emitter's rules ask to spawn during one step (before clamping to free slots).
///
/// `Rate`: `floor(rate * t)` particles by emitter time `t` (capped at the emitter's `duration`; with
/// `jitter`, each particle's time slipped within its slot),
/// so a step spawns the difference between its end and start. `Burst { at, count, every }`:
/// `count` on the step whose window holds `at` (`start <= at < end`), and again every `every`
/// seconds, while inside the duration.
/// `PerDistance`: as `Rate`, over metres travelled. Sums saturate at `u32::MAX`. Times count from
/// the emitter's `delay`; nothing spawns before it.
pub fn spawn_count(emitter: &Emitter, inputs: &SpawnInputs) -> Result<u32, SimError> {
    let window = emitter.duration.map(f64::from);
    let cap = |t: f64| window.map_or(t, |w| t.min(w));
    let inputs = &delayed(emitter, inputs);
    let mut total = 0u32;
    for (rule, spawn) in emitter.spawn.iter().enumerate() {
        let count = match spawn {
            SpawnRule::Rate { per_second, jitter } => {
                let rate = rate(per_second, rule, inputs)?;
                let (from, to) = (cap(inputs.window.start), cap(inputs.window.end));
                match *jitter > 0.0 {
                    true => {
                        let spawned = |t| jittered(rate, t, *jitter, rule, inputs.instance_seed);
                        spawned(to).saturating_sub(spawned(from))
                    }
                    false => between(rate, from, to),
                }
            }
            SpawnRule::PerDistance { per_metre } => {
                let open = is_open(window, inputs.window);
                let rate = rate(per_metre, rule, inputs)?;
                match open {
                    true => between(rate, inputs.travelled.start, inputs.travelled.end),
                    false => 0,
                }
            }
            SpawnRule::Burst {
                at,
                count,
                every,
                most,
            } => {
                let (first, times) =
                    bursts(f64::from(*at), every.map(f64::from), inputs.window, window);
                match most.filter(|m| m > count) {
                    Some(most) => burst_counts(*count, most, rule, first, times, inputs),
                    None => count.saturating_mul(times),
                }
            }
            // Counted on the GPU from the source's live particles (`per_source`).
            SpawnRule::FromParticles { .. } => 0,
        };
        total = total.saturating_add(count);
    }
    Ok(total)
}

/// The most firings of one step whose counts are drawn; any beyond take the range's middle.
const MOST_DRAWN_FIRINGS: u32 = 1024;

/// The particles of `times` firings of a random-count burst from firing `first` on: each draws
/// `least..=most` from the instance seed, the rule and the firing's index, so every run and the
/// GPU and the reference agree.
fn burst_counts(
    least: u32,
    most: u32,
    rule: usize,
    first: u32,
    times: u32,
    inputs: &SpawnInputs,
) -> u32 {
    let span = f64::from(most - least) + 1.0;
    let drawn = times.min(MOST_DRAWN_FIRINGS);
    let mut total = (times - drawn).saturating_mul(least + (most - least) / 2);
    for k in 0..drawn {
        // The firing's index stands in the particle id (argument draws leave the tick out).
        let key = RandomKey {
            instance_seed: inputs.instance_seed,
            id: first.wrapping_add(k),
            module: RATE_DRAW - 1,
            tick: 0,
        };
        let t = f64::from(sparx_argument_random(&key, rule as u32));
        let extra = ((t * span).floor() as u32).min(most - least);
        total = total.saturating_add(least + extra);
    }
    total
}

/// The firings of a burst at `at`, repeating every `every` seconds, in `step`: the index of the
/// first and how many, at each `at + k * every` (k ≥ 0) with `start <= t < end`, if `t` is
/// inside the `duration`.
fn bursts(at: f64, every: Option<f64>, step: StepWindow, duration: Option<f64>) -> (u32, u32) {
    let Some(every) = every.filter(|e| e.is_finite() && *e > 0.0) else {
        let fires = step.start <= at && at < step.end;
        return (0, u32::from(fires && duration.is_none_or(|w| at <= w)));
    };
    let first = ((step.start - at) / every).ceil().max(0.0);
    let mut past = ((step.end - at) / every).ceil().max(0.0);
    if let Some(w) = duration {
        past = past.min(((w - at) / every).floor() + 1.0);
    }
    let limit = f64::from(u32::MAX);
    (
        first.min(limit) as u32,
        (past - first).clamp(0.0, limit) as u32,
    )
}

/// `inputs` with its time window counted from the emitter's `delay`.
fn delayed<'a>(emitter: &Emitter, inputs: &SpawnInputs<'a>) -> SpawnInputs<'a> {
    let delay = emitter.delay.map_or(0.0, f64::from);
    SpawnInputs {
        window: StepWindow {
            start: inputs.window.start - delay,
            end: inputs.window.end - delay,
        },
        ..*inputs
    }
}

/// Whether a distance rule spawns in `step` (emitter time): started, and before `duration` ends.
fn is_open(duration: Option<f64>, step: StepWindow) -> bool {
    step.end > 0.0 && duration.is_none_or(|w| step.start < w)
}

/// Particles spawned by emitter time `t` when particle n (from 1) spawns at
/// `(n + jitter * u_n) / rate`, `u_n` a uniform draw from the instance seed, the rule and n
/// (jitter 0 is `floor(rate * t)`): every particle before `floor(rate * t)` has spawned, and that
/// one once its slipped time has passed. Each slips less than one interval, so the times never
/// go backwards and counts only grow.
fn jittered(rate: f64, t: f64, jitter: f32, rule: usize, instance_seed: u64) -> u32 {
    let x = rate * t.max(0.0);
    if !x.is_finite() || x < 1.0 {
        return 0;
    }
    let last = x.floor();
    if last >= f64::from(u32::MAX) {
        return u32::MAX;
    }
    let key = RandomKey {
        instance_seed,
        id: last as u32,
        module: RATE_DRAW - 2,
        tick: 0,
    };
    let draw = f64::from(sparx_argument_random(&key, rule as u32));
    let slip = f64::from(jitter.clamp(0.0, 1.0)) * draw;
    last as u32 - 1 + u32::from(x - last >= slip)
}

/// `floor(rate * to) - floor(rate * from)`, at least 0, saturating.
fn between(rate: f64, from: f64, to: f64) -> u32 {
    let n = |t: f64| (rate * t.max(0.0)).floor();
    let count = n(to) - n(from);
    match count.is_finite() && count > 0.0 {
        true => count.min(f64::from(u32::MAX)) as u32,
        false => 0,
    }
}

/// A rate argument's value: a literal, a parameter times its scale, or a per-instance draw.
fn rate(value: &ParamValue, rule: usize, inputs: &SpawnInputs) -> Result<f64, SimError> {
    let fail = |reason: String| SimError::Rate { rule, reason };
    let f = |v: &Value| match v {
        Value::F32(x) => Ok(f64::from(*x)),
        other => Err(fail(format!("{:?}, not F32", other.ty()))),
    };
    let rate = match value {
        ParamValue::Lit(v) => f(v)?,
        ParamValue::Param { name, scale } => {
            let v = inputs
                .params
                .and_then(|p| p.get(name))
                .ok_or_else(|| fail(format!("no value for parameter `{name}`")))?;
            f(v)? * f64::from(*scale)
        }
        ParamValue::Random { min, max } => {
            let key = RandomKey {
                instance_seed: inputs.instance_seed,
                id: RATE_DRAW,
                module: RATE_DRAW,
                tick: 0,
            };
            let t = f64::from(sparx_argument_random(&key, rule as u32));
            let (lo, hi) = (f(min)?, f(max)?);
            lo + (hi - lo) * t
        }
        ParamValue::Curve(_)
        | ParamValue::Texture(_)
        | ParamValue::Bind(_)
        | ParamValue::Entity(_) => {
            return Err(fail(
                "a rate must be a literal, a parameter or Random".to_owned(),
            ));
        }
    };
    Ok(match rate.is_finite() {
        true => rate.max(0.0),
        false => 0.0,
    })
}

/// Where a `World` emitter's spawns of one step are placed along its instance's movement, as
/// fractions of the way from last tick's transform to this tick's: the first `trail` spawns are
/// the first `PerDistance` rule's, the `i`th at `first + i * spacing` (each at its own metre
/// mark, so a trail's points are evenly spaced however the steps fall); the rest at `rest`, the
/// step's end. Without movement every spawn is at 1 (this tick's transform).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SpawnPlacement {
    /// The fraction of the first trail spawn.
    pub first: f32,
    /// Between consecutive trail spawns.
    pub spacing: f32,
    /// How many of the step's spawns are the trail's.
    pub trail: u32,
    /// The fraction of every other spawn.
    pub rest: f32,
}

impl SpawnPlacement {
    /// The fraction of the step's `j`th spawn.
    pub fn fraction(&self, j: u32) -> f32 {
        match j < self.trail {
            true => self.first + j as f32 * self.spacing,
            false => self.rest,
        }
    }
}

/// The placement of one step's spawns ([`SpawnPlacement`]): `inputs.travelled` is the step's
/// odometer window and `moved` the one the transforms span (last tick's at its start, this tick's
/// at its end; the runtime and the reference pass the step's own).
pub fn spawn_placement(
    emitter: &Emitter,
    inputs: &SpawnInputs,
    moved: StepWindow,
) -> Result<SpawnPlacement, SimError> {
    let length = moved.end - moved.start;
    if !(length.is_finite() && length > 0.0) {
        return Ok(SpawnPlacement {
            rest: 1.0,
            ..SpawnPlacement::default()
        });
    }
    let fraction = |metres: f64| ((metres - moved.start) / length) as f32;
    let mut out = SpawnPlacement {
        rest: fraction(inputs.travelled.end),
        ..SpawnPlacement::default()
    };
    let window = emitter.duration.map(f64::from);
    let trail = emitter
        .spawn
        .iter()
        .enumerate()
        .find_map(|(rule, s)| match s {
            SpawnRule::PerDistance { per_metre } => Some((rule, per_metre)),
            _ => None,
        });
    let open = is_open(window, delayed(emitter, inputs).window);
    if let (Some((rule, per_metre)), true) = (trail, open) {
        let rate = rate(per_metre, rule, inputs)?;
        let (a, b) = (inputs.travelled.start, inputs.travelled.end);
        out.trail = between(rate, a, b);
        if out.trail > 0 {
            let first = ((rate * a.max(0.0)).floor() + 1.0) / rate;
            out.first = fraction(first);
            out.spacing = (1.0 / rate / length) as f32;
        }
    }
    Ok(out)
}
