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
/// `Rate`: `floor(rate * t)` particles by emitter time `t` (capped at the emitter's `duration`),
/// so a step spawns the difference between its end and start. `Burst { at, count }`: `count` on
/// the step whose window holds `at` (`start <= at < end`), if `at` is inside the duration.
/// `PerDistance`: as `Rate`, over metres travelled. Sums saturate at `u32::MAX`.
pub fn spawn_count(emitter: &Emitter, inputs: &SpawnInputs) -> Result<u32, SimError> {
    let window = emitter.duration.map(f64::from);
    let cap = |t: f64| window.map_or(t, |w| t.min(w));
    let mut total = 0u32;
    for (rule, spawn) in emitter.spawn.iter().enumerate() {
        let count = match spawn {
            SpawnRule::Rate { per_second } => {
                let rate = rate(per_second, rule, inputs)?;
                between(rate, cap(inputs.window.start), cap(inputs.window.end))
            }
            SpawnRule::PerDistance { per_metre } => {
                let open = window.is_none_or(|w| inputs.window.start < w);
                let rate = rate(per_metre, rule, inputs)?;
                match open {
                    true => between(rate, inputs.travelled.start, inputs.travelled.end),
                    false => 0,
                }
            }
            SpawnRule::Burst { at, count } => {
                let at = f64::from(*at);
                let fires = inputs.window.start <= at && at < inputs.window.end;
                match fires && window.is_none_or(|w| at <= w) {
                    true => *count,
                    false => 0,
                }
            }
        };
        total = total.saturating_add(count);
    }
    Ok(total)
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
