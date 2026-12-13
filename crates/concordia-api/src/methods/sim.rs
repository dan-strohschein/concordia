//! `sim.play`, `sim.pause`, `sim.stop`, `sim.step` (play world only; ADR-0032).

use concordia_command::Actor;
use concordia_core::rng::SimRng;
use concordia_core::time::TickRate;
use concordia_reflect::Reflect;
use concordia_terra::{Level, Schedule, SimClock, SimLoop, World};
use serde::{Deserialize, Serialize};

use crate::engine::{Engine, Play, internal};
use crate::error::{ApiError, ApiErrorKind};
use crate::method::{CallCtx, Method, MethodInfo};
use crate::module::LevelChange;

/// Run the simulation in real time on a play world cloned from the edit world (the scene is never changed).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SimPlay;

/// `sim.play` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct SimPlayParams {
    /// Fixed tick rate (default 60).
    #[reflect(range(min = 1.0, max = 1000.0))]
    pub rate_hz: Option<u32>,
    /// Who is asking (attribution in the log only; the scene is never changed).
    pub actor: Option<Actor>,
}

/// `sim.pause` / `sim.stop` params.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct SimControlParams {
    /// Who is asking (attribution in the log only).
    pub actor: Option<Actor>,
}

/// Pause the play world (keeps it for reads and sim.step).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SimPause;

/// Discard the play world.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SimStop;

/// `sim.play` / `sim.pause` / `sim.stop` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SimState {
    /// "playing", "paused" or "stopped".
    pub state: String,
    /// Ticks simulated in the play world.
    pub tick: u64,
}

/// Advance the play world by exactly N fixed ticks (creating it, paused, if needed) and return its state hash.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SimStep;

/// `sim.step` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct SimStepParams {
    /// Ticks to simulate.
    #[reflect(range(min = 1.0, max = 1000000.0))]
    pub ticks: u32,
    /// Who is asking (attribution in the log only; the scene is never changed).
    pub actor: Option<Actor>,
}

/// `sim.step` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SimStepResult {
    /// Ticks simulated so far.
    pub tick: u64,
    /// Play world state hash (identical across thread counts).
    pub world_hash: String,
}

impl Method for SimPlay {
    const NAME: &'static str = "sim.play";
    const MUTATES: bool = false;
    type Params = SimPlayParams;
    type Result = SimState;

    fn call(engine: &mut Engine, ctx: &CallCtx, p: SimPlayParams) -> Result<SimState, ApiError> {
        let rate = p
            .rate_hz
            .map(TickRate::from_hz)
            .transpose()
            .map_err(internal)?;
        let play = ensure_play(engine, rate)?;
        play.playing = true;
        play.last = ctx.now;
        Ok(state(engine))
    }
}

impl Method for SimPause {
    const NAME: &'static str = "sim.pause";
    const MUTATES: bool = false;
    type Params = SimControlParams;
    type Result = SimState;

    fn call(engine: &mut Engine, _: &CallCtx, _: SimControlParams) -> Result<SimState, ApiError> {
        let play = engine
            .play
            .as_mut()
            .ok_or_else(|| ApiError::from_kind(ApiErrorKind::NotPlaying))?;
        play.playing = false;
        Ok(state(engine))
    }
}

impl Method for SimStop {
    const NAME: &'static str = "sim.stop";
    const MUTATES: bool = false;
    type Params = SimControlParams;
    type Result = SimState;

    fn call(engine: &mut Engine, _: &CallCtx, _: SimControlParams) -> Result<SimState, ApiError> {
        let tick = tick_of(engine);
        engine.end_play();
        Ok(SimState {
            state: "stopped".into(),
            tick,
        })
    }
}

impl Method for SimStep {
    const NAME: &'static str = "sim.step";
    const MUTATES: bool = false;
    type Params = SimStepParams;
    type Result = SimStepResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: SimStepParams,
    ) -> Result<SimStepResult, ApiError> {
        let world_hash = engine.step_play(p.ticks)?.to_string();
        let actor = ctx
            .actor
            .as_ref()
            .map_or_else(|| "none".into(), Actor::to_string);
        tracing::info!(target: "concordia::sim", actor, ticks = p.ticks, world_hash, "sim stepped");
        Ok(SimStepResult {
            tick: tick_of(engine),
            world_hash,
        })
    }
}

/// The play world, cloned from the edit world on first use; `rate` changes the tick rate in place.
pub(crate) fn ensure_play(
    engine: &mut Engine,
    rate: Option<TickRate>,
) -> Result<&mut Play, ApiError> {
    if engine.play.is_none() {
        let scene = engine.scene()?;
        let (world, level) = (scene.world.clone(), Level::new(scene.path.clone()));
        let rate = rate.unwrap_or(engine.config.sim_rate);
        let play = start_play_world(engine, world, rate, level, None)?;
        engine.play = Some(play);
    }
    let play = engine
        .play
        .as_mut()
        .ok_or_else(|| ApiError::from_kind(ApiErrorKind::NotPlaying))?;
    if let Some(rate) = rate.filter(|r| *r != play.sim.rate()) {
        play.sim.set_rate(&mut play.world, rate);
    }
    Ok(play)
}

/// A paused play session on `world` (a clone of the edit world, or a level travelled to) at
/// `rate`, in `level`. During a level change `old` is the stopped session: every module's
/// [`EngineModule::carry_level`](crate::EngineModule::carry_level) moves what outlives a level.
pub(crate) fn start_play_world(
    engine: &mut Engine,
    mut world: World,
    rate: TickRate,
    level: Level,
    old: Option<&mut Play>,
) -> Result<Play, ApiError> {
    world.insert_resource(SimRng::new(engine.config.sim_seed));
    world.insert_resource(level);
    let (mut schedule, mut states) = start_modules(engine, &mut world)?;
    if let Some(old) = old {
        let mut change = LevelChange {
            from: &mut old.world,
            to: &mut world,
            schedule: &mut schedule,
            from_states: &old.states,
            to_states: &mut states,
        };
        for module in engine.modules.clone() {
            module.carry_level(engine, &mut change)?;
        }
    }
    crate::templates::expand_play_spawners(engine, &mut world, &schedule)?;
    let sim = SimLoop::new(rate, schedule, &mut world)
        .map_err(|e| ApiError::new(ApiErrorKind::Internal, e.to_string()))?;
    Ok(Play {
        world,
        sim,
        playing: false,
        last: std::time::Instant::now(),
        states,
    })
}

/// Every module's systems (in module order) and play-time state for a new play world.
fn start_modules(
    engine: &mut Engine,
    world: &mut World,
) -> Result<(Schedule, Vec<PlayState>), ApiError> {
    let mut schedule = Schedule::new();
    let mut states = Vec::new();
    let modules = engine.modules.clone();
    for module in &modules {
        let setup = module.start_play_in(engine, world)?;
        schedule.append(setup.schedule);
        states.extend(setup.state);
    }
    Ok((schedule, states))
}

type PlayState = Box<dyn std::any::Any + Send>;

fn tick_of(engine: &Engine) -> u64 {
    engine
        .play
        .as_ref()
        .and_then(|p| p.world.resource::<SimClock>())
        .map_or(0, |c| c.tick.0)
}

fn state(engine: &Engine) -> SimState {
    let state = match engine.play.as_ref() {
        Some(p) if p.playing => "playing",
        Some(_) => "paused",
        None => "stopped",
    };
    SimState {
        state: state.into(),
        tick: tick_of(engine),
    }
}

pub(crate) fn methods() -> Vec<MethodInfo> {
    vec![
        MethodInfo::of::<SimPlay>(),
        MethodInfo::of::<SimPause>(),
        MethodInfo::of::<SimStop>(),
        MethodInfo::of::<SimStep>(),
    ]
}
