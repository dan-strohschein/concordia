//! How long an effect lasts, computed from its emitters (ADR-0242 item 5), never read back
//! from the GPU, so gameplay can despawn a one-shot with a `Timer`.
//!
//! The rule, per emitter: its last spawn (the `duration` for `Rate`/`PerDistance`, else the
//! latest `Burst` that fires within `duration`) plus its longest particle lifetime. A particle
//! dies of age only through `kill_by_age`; its lifetime is written by the last spawn-stack
//! module that writes `lifetime`, which must be `init_lifetime` (the upper end of its
//! `shortest`/`longest` arguments). The effect lasts as long as its longest emitter.

use std::collections::BTreeMap;

use crate::format::{Effect, Emitter, ParamValue, SpawnRule, Value};
use crate::module::{BUILTIN_PREFIX, ModuleDescriptor, builtin_module, read_module};

/// The module that bounds lifetimes.
const INIT_LIFETIME: &str = "init_lifetime";
/// The module that kills particles of age.
const KILL_BY_AGE: &str = "kill_by_age";

/// How long an effect lasts once started.
#[derive(Debug, Clone, PartialEq)]
pub enum EffectDuration {
    /// Every particle is dead after this many particle seconds.
    Finite(f64),
    /// It never ends on its own (stop it with `playing: false`).
    Endless {
        /// The first emitter (by name) that never ends.
        emitter: String,
        /// Why.
        reason: String,
    },
}

/// Why a duration can't be computed.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("emitter `{emitter}`: {message}")]
pub struct DurationError {
    /// The emitter.
    pub emitter: String,
    /// What is unknown.
    pub message: String,
}

/// `effect`'s duration with the `VfxEffect` component's parameter `overrides` applied.
pub fn effect_duration(
    effect: &Effect,
    overrides: &BTreeMap<String, ParamValue>,
) -> Result<EffectDuration, DurationError> {
    let mut ends = BTreeMap::new();
    // Sources first: an emitter spawning from another's particles ends after its source.
    let mut order: Vec<_> = effect.emitters.iter().collect();
    order.sort_by_key(|(_, e)| e.source().is_some());
    for (name, emitter) in order {
        let source_end = emitter.source().and_then(|s| ends.get(s).copied());
        match emitter_end(effect, name, emitter, source_end, overrides)? {
            Ok(end) => {
                ends.insert(name.as_str(), end);
            }
            Err(endless) => return Ok(endless),
        }
    }
    Ok(EffectDuration::Finite(
        ends.values().copied().fold(0.0, f64::max),
    ))
}

/// When the emitter's last particle dies, in instance seconds (0 when it never spawns), or why
/// it never ends; `source_end` is its source emitter's (`SpawnRule::FromParticles`). Its times
/// are its own, run `time_scale` times as fast.
fn emitter_end(
    effect: &Effect,
    name: &str,
    emitter: &Emitter,
    source_end: Option<f64>,
    overrides: &BTreeMap<String, ParamValue>,
) -> Result<Result<f64, EffectDuration>, DurationError> {
    let fail = |message: String| DurationError {
        emitter: name.to_owned(),
        message,
    };
    let endless = |reason: &str| {
        Ok(Err(EffectDuration::Endless {
            emitter: name.to_owned(),
            reason: reason.to_owned(),
        }))
    };
    let scale = f64::from(emitter.time_scale());
    let spawn_end = match (emitter.source(), source_end) {
        (Some(_), Some(end)) => Some(end * scale),
        (Some(_), None) => return endless("it spawns from an emitter that never ends"),
        (None, _) => match last_spawn(emitter) {
            Some(end) => end.map(|e| e + emitter.delay.map_or(0.0, f64::from)),
            None => {
                return endless("it spawns at a rate or repeats a burst with no duration");
            }
        },
    };
    let Some(spawn_end) = spawn_end else {
        return Ok(Ok(0.0));
    };
    if !emitter
        .update_stack
        .iter()
        .any(|m| is_builtin(&m.module, KILL_BY_AGE))
    {
        return endless("no kill_by_age in its update stack, so particles never die of age");
    }
    let life = max_lifetime(effect, emitter, overrides).map_err(fail)?;
    Ok(Ok((spawn_end + life) / scale))
}

/// When the emitter last spawns: `None` if never ending, `Some(None)` if it never spawns.
fn last_spawn(emitter: &Emitter) -> Option<Option<f64>> {
    let window = emitter.duration.map(f64::from);
    let mut last: Option<f64> = None;
    for rule in &emitter.spawn {
        let at = match rule {
            SpawnRule::Rate { .. } | SpawnRule::PerDistance { .. } => Some(window?),
            SpawnRule::FromParticles { .. } => None,
            SpawnRule::Burst { at, every, .. } => {
                let at = f64::from(*at);
                match every.map(f64::from) {
                    Some(every) => {
                        let w = window?;
                        (at <= w).then(|| at + ((w - at) / every).floor() * every)
                    }
                    None => window.is_none_or(|w| at <= w).then_some(at),
                }
            }
        };
        last = match (last, at) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
    }
    Some(last)
}

fn is_builtin(reference: &str, name: &str) -> bool {
    reference.strip_prefix(BUILTIN_PREFIX) == Some(name)
}

/// The longest lifetime the emitter's spawn stack can give a particle.
fn max_lifetime(
    effect: &Effect,
    emitter: &Emitter,
    overrides: &BTreeMap<String, ParamValue>,
) -> Result<f64, String> {
    for used in emitter.spawn_stack.iter().rev() {
        let Some(builtin) = builtin_module(&used.module) else {
            return Err(format!(
                "`{}` may write `lifetime`, so its longest lifetime is unknown; put init_lifetime after it",
                used.module
            ));
        };
        let descriptor = read_module(builtin.descriptor)
            .map_err(|_| format!("built-in `{}` doesn't read", builtin.name))?;
        if !descriptor.writes.contains_key("lifetime") {
            continue;
        }
        if builtin.name != INIT_LIFETIME {
            return Err(format!(
                "`{}` writes `lifetime`; only init_lifetime's is bounded",
                used.module
            ));
        }
        let upper = |arg: &str| upper_bound(effect, &descriptor, &used.args, arg, overrides);
        return Ok(upper("shortest")?.max(upper("longest")?));
    }
    Err("no spawn module writes `lifetime`; add init_lifetime".to_owned())
}

/// The largest value argument `arg` can take: its literal, the top of its range, or the
/// parameter it names (overridden or the effect's) times the scale.
fn upper_bound(
    effect: &Effect,
    descriptor: &ModuleDescriptor,
    args: &BTreeMap<String, ParamValue>,
    arg: &str,
    overrides: &BTreeMap<String, ParamValue>,
) -> Result<f64, String> {
    let default = descriptor
        .params
        .get(arg)
        .map(|p| ParamValue::Lit(p.default))
        .ok_or_else(|| format!("init_lifetime has no `{arg}`"))?;
    let value = args.get(arg).unwrap_or(&default);
    let f = |v: &Value| match v {
        Value::F32(x) => Ok(f64::from(*x)),
        other => Err(format!("`{arg}` is {:?}, not F32", other.ty())),
    };
    match value {
        ParamValue::Lit(v) => f(v),
        ParamValue::Random { min, max } => Ok(f(min)?.max(f(max)?)),
        ParamValue::Param { name, scale } => {
            let base = match overrides.get(name) {
                Some(ParamValue::Lit(v)) => f(v)?,
                Some(ParamValue::Random { min, max }) => f(min)?.max(f(max)?),
                Some(_) => {
                    return Err(format!("parameter `{name}` is overridden by a non-literal"));
                }
                None => f(effect
                    .params
                    .get(name)
                    .ok_or_else(|| format!("unknown parameter `{name}`"))?)?,
            };
            Ok((base * f64::from(*scale)).max(0.0))
        }
        ParamValue::Curve(_) | ParamValue::Texture(_) => Err(format!(
            "`{arg}` is a curve or texture, so its largest value is unknown"
        )),
        ParamValue::Bind(_) | ParamValue::Entity(_) => Err(format!(
            "`{arg}` is a binding, which only `VfxEffect.params` may hold"
        )),
    }
}
