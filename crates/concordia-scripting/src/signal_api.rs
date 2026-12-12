//! `script.signal` (M21 21.32): raises a script signal into the play world, for verification
//! (Unreal's `CallFunctionByNameWithArguments` and console commands).

use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, EntityRef, Method};
use concordia_command::Actor;
use concordia_core::id::EntityId;
use concordia_reflect::{Reflect, TypeRegistry, is_signal};
use concordia_script::{subsystem_entity, subsystems};
use concordia_terra::{ReflectComponent, SimClock, World, component_from_json};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Raise a signal on an entity or a subsystem in the running play world, as a script would; it is
/// delivered to the processors that receive it on the next tick. Missing value fields take the
/// type's declared defaults.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ScriptSignal;

/// `script.signal` params.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ScriptSignalParams {
    /// The signal type (a registered signal, e.g. a script module's).
    pub signal: String,
    /// Its value as JSON (default `{}`: every field takes its declared default).
    pub value: Option<Value>,
    /// The entity to raise it on (give this or `subsystem`).
    pub target: Option<EntityRef>,
    /// The subsystem whose entity receives it (give this or `target`).
    pub subsystem: Option<String>,
    /// Who is asking.
    pub actor: Option<Actor>,
}

/// `script.signal` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ScriptSignalResult {
    /// The entity it was raised on.
    pub target: EntityId,
    /// The tick that delivers it.
    pub deliver_tick: u64,
}

impl Method for ScriptSignal {
    const NAME: &'static str = "script.signal";
    const MUTATES: bool = true;
    type Params = ScriptSignalParams;
    type Result = ScriptSignalResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: ScriptSignalParams,
    ) -> Result<ScriptSignalResult, ApiError> {
        let actor = ctx
            .actor
            .as_ref()
            .or(p.actor.as_ref())
            .map_or_else(|| "none".into(), Actor::to_string);
        let (registry, play) = engine.registry_and_play_mut();
        let registry: &TypeRegistry = registry;
        let world = play.ok_or_else(|| ApiError::from_kind(ApiErrorKind::NotPlaying))?;
        let ops = signal_ops(registry, &p.signal)?;
        let target = target_of(world, registry, &p)?;
        let value = p
            .value
            .clone()
            .unwrap_or_else(|| Value::Object(Default::default()));
        let built = component_from_json(registry, &p.signal, value).map_err(|e| {
            ApiError::new(ApiErrorKind::InvalidParams, format!("{}: {e}", p.signal))
                .at("/value")
                .suggest([format!(
                    "see concordia://schema/component/{} for its fields",
                    p.signal
                )])
        })?;
        ops.signal(world, target, built)
            .map_err(|e| ApiError::new(ApiErrorKind::InvalidParams, e.to_string()).at("/signal"))?;
        let deliver_tick = world.resource::<SimClock>().map_or(1, |c| c.tick.0 + 1);
        tracing::info!(target: "concordia::script", actor, signal = %p.signal, %target, deliver_tick, "signal raised");
        Ok(ScriptSignalResult {
            target,
            deliver_tick,
        })
    }
}

/// The component operations of signal type `name`, or why it isn't one.
fn signal_ops(registry: &TypeRegistry, name: &str) -> Result<ReflectComponent, ApiError> {
    let invalid =
        |message: String| ApiError::new(ApiErrorKind::InvalidParams, message).at("/signal");
    let registration = registry.get_by_name(name).ok_or_else(|| {
        let known: Vec<&str> = registry
            .names()
            .filter(|n| registry.get_by_name(n).is_some_and(is_signal))
            .collect();
        invalid(format!("{name:?} is not a registered type")).suggest(
            known
                .iter()
                .take(5)
                .map(|k| format!("did you mean the signal {k:?}?")),
        )
    })?;
    if !is_signal(registration) {
        return Err(invalid(format!("{name} is a component, not a signal")));
    }
    registration
        .data::<ReflectComponent>()
        .copied()
        .ok_or_else(|| invalid(format!("{name} can't be raised (no component operations)")))
}

/// The entity `p` names: exactly one of `target` and `subsystem`.
fn target_of(
    world: &World,
    registry: &TypeRegistry,
    p: &ScriptSignalParams,
) -> Result<EntityId, ApiError> {
    let invalid = |message: &str| ApiError::new(ApiErrorKind::InvalidParams, message);
    match (&p.target, &p.subsystem) {
        (Some(target), None) => target.resolve(world).map_err(|e| e.at("/target")),
        (None, Some(name)) => subsystem_target(world, registry, name),
        (Some(_), Some(_)) => Err(invalid("give target or subsystem, not both").at("/subsystem")),
        (None, None) => Err(
            invalid("give target (an entity id) or subsystem (its component)")
                .suggest(["add \"subsystem\": \"<component>\" to reach a subsystem".to_owned()]),
        ),
    }
}

fn subsystem_target(
    world: &World,
    registry: &TypeRegistry,
    name: &str,
) -> Result<EntityId, ApiError> {
    let invalid =
        |message: String| ApiError::new(ApiErrorKind::InvalidParams, message).at("/subsystem");
    let known = || -> Vec<String> {
        subsystems(registry)
            .into_iter()
            .map(|(n, _)| format!("use the subsystem {n:?}"))
            .take(5)
            .collect()
    };
    if concordia_script::subsystem_scope(registry, name).is_none() {
        return Err(invalid(format!("{name:?} is not a subsystem")).suggest(known()));
    }
    subsystem_entity(world, registry, name)
        .map_err(|e| invalid(e.to_string()))?
        .ok_or_else(|| invalid(format!("subsystem {name} has no entity in the play world")))
}
