//! The input engine module: samples input every tick, mirrors watched actions into `InputActions`
//! and serves `input.inject` (ADR-0046).

use concordia_api::{
    ApiError, ApiErrorKind, CallCtx, Engine, EngineModule, Fingerprint, LevelChange, Method,
    MethodInfo, PlaySetup, WorldSel,
};
use concordia_command::Actor;
use concordia_reflect::{Reflect, RegistryError, TypeRegistry};
use concordia_terra::{Phase, Schedule, SystemCtx, World, register_component, system};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::actions::{InputActions, InputButton, actions_system};
use crate::consumed::ConsumedActions;
use crate::device::CursorMode;
use crate::devices::InputDevices;
use crate::edits::{InputMapLayers, MAP_EDITS_SYSTEM, apply_map_edits};
use crate::error::InputError;
use crate::event::{DeviceEvents, InputEvent};
use crate::listener::InputListener;
use crate::map::InputMap;
use crate::sampler::InputSampler;
use crate::screen::{ScreenView, ViewLens};
use crate::text::TypedText;
use crate::trigger::ActionTriggers;

/// Adds input sampling to every play world and the `input.inject` method.
#[derive(Clone, Default)]
pub struct InputModule {
    map: InputMap,
    lens: Option<ViewLens>,
}

impl std::fmt::Debug for InputModule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("InputModule")
            .field("map", &self.map)
            .field("lens", &self.lens.is_some())
            .finish()
    }
}

impl InputModule {
    /// A module for a validated input map.
    pub fn new(map: InputMap) -> Self {
        Self { map, lens: None }
    }

    /// Projects `ScreenView`s through `lens` (the active camera); without one they have no matrix.
    pub fn with_lens(mut self, lens: ViewLens) -> Self {
        self.lens = Some(lens);
        self
    }
}

impl EngineModule for InputModule {
    fn name(&self) -> &'static str {
        "input"
    }

    fn register_types(&self, registry: &mut TypeRegistry) -> Result<(), RegistryError> {
        register_component::<InputActions>(registry)?;
        register_component::<InputButton>(registry)?;
        register_component::<InputListener>(registry)?;
        register_component::<InputDevices>(registry)?;
        register_component::<ScreenView>(registry)?;
        register_component::<concordia_script_protocol::InputMapEdit>(registry)
    }

    fn methods(&self) -> Vec<MethodInfo> {
        vec![
            MethodInfo::of::<InputInject>(),
            MethodInfo::of::<InputCursorMode>(),
        ]
    }

    /// The input map, by the BLAKE3 of its canonical text: a replay recorded with other
    /// bindings or actions is a different session (M3 3.1a).
    fn fingerprints(&self) -> Vec<Fingerprint> {
        let text = self.map.to_ron().unwrap_or_default();
        vec![Fingerprint {
            module: "input".into(),
            name: "map".into(),
            kind: "input_map".into(),
            hash: blake3::hash(text.as_bytes()).to_hex().to_string(),
        }]
    }

    /// The player's input outlives a level (M21 21.35; Unreal's local player and its Enhanced
    /// Input subsystem): queued and replayed input, action states, triggers and map edits.
    fn carry_level(&self, _: &mut Engine, change: &mut LevelChange<'_>) -> Result<(), ApiError> {
        change.carry::<InputSampler>();
        change.carry::<crate::ActionStates>();
        change.carry::<ConsumedActions>();
        change.carry::<TypedText>();
        change.carry::<DeviceEvents>();
        change.carry::<ActionTriggers>();
        change.carry::<InputMapLayers>();
        change.carry::<CursorMode>();
        Ok(())
    }

    fn start_play(&self, world: &mut World) -> Result<PlaySetup, ApiError> {
        let sampler = InputSampler::new(self.map.clone());
        world.insert_resource(sampler.states().clone());
        world.insert_resource(ConsumedActions::new(&self.map));
        world.insert_resource(TypedText::default());
        world.insert_resource(DeviceEvents::default());
        world.insert_resource(ActionTriggers::new(&self.map));
        world.insert_resource(InputMapLayers::new(self.map.clone()));
        world.insert_resource(sampler);
        let mut schedule = Schedule::new();
        let edits = system(MAP_EDITS_SYSTEM, apply_map_edits)
            .after_if_present("saves.seed")
            .before_if_present("input.sample");
        schedule.add_in(Phase::PrePhysics, edits);
        schedule.add_in(Phase::PrePhysics, system("input.sample", sample_input));
        schedule.add_in(Phase::PrePhysics, actions_system(self.lens.clone()));
        Ok(PlaySetup {
            schedule,
            state: None,
        })
    }
}

/// Samples queued input for the tick, publishes [`ActionStates`], typed text and device events,
/// steps the triggers and clears [`ConsumedActions`].
fn sample_input(world: &mut World, ctx: &SystemCtx<'_>) {
    if let Some(consumed) = world.resource_mut::<ConsumedActions>() {
        consumed.clear();
    }
    let Some(sampler) = world.resource_mut::<InputSampler>() else {
        return;
    };
    let states = sampler.sample(ctx.tick.0).clone();
    let typed = TypedText(sampler.typed().to_vec());
    let events = DeviceEvents(sampler.events().to_vec());
    if let Some(triggers) = world.resource_mut::<ActionTriggers>() {
        triggers.step(&states);
    }
    world.insert_resource(states);
    world.insert_resource(typed);
    world.insert_resource(events);
}

/// Queue input for the play world (keys, mouse, pointer, scroll, gamepad buttons and axes, or action values) at a tick; creates a paused play world if none exists. Never changes the scene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct InputInject;

/// One event and the tick it applies at.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct InjectedEvent {
    /// Tick to apply at (default: the next tick to simulate).
    pub tick: Option<u64>,
    /// The event.
    pub event: InputEvent,
}

/// `input.inject` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct InputInjectParams {
    /// Events, applied in order within a tick.
    pub events: Vec<InjectedEvent>,
    /// Who is pressing (attribution in the log only).
    pub actor: Option<Actor>,
}

/// `input.inject` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct InputInjectResult {
    /// Events queued.
    pub accepted: u32,
    /// The next tick to simulate.
    pub next_tick: u64,
}

impl Method for InputInject {
    const NAME: &'static str = "input.inject";
    const MUTATES: bool = false;
    type Params = InputInjectParams;
    type Result = InputInjectResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: InputInjectParams,
    ) -> Result<InputInjectResult, ApiError> {
        let sampler = engine
            .play_world_mut()?
            .resource_mut::<InputSampler>()
            .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "input module not started"))?;
        let next = sampler.next_tick();
        let timed: Vec<(u64, InputEvent)> = p
            .events
            .into_iter()
            .map(|e| (e.tick.unwrap_or(next), e.event))
            .collect();
        for (i, (tick, event)) in timed.iter().enumerate() {
            sampler.check(*tick, event).map_err(|e| invalid(e, i))?;
        }
        let accepted = timed.len();
        for (tick, event) in timed {
            sampler.push(tick, event).map_err(|e| invalid(e, 0))?;
        }
        let actor = ctx
            .actor
            .as_ref()
            .map_or_else(|| "none".into(), Actor::to_string);
        tracing::info!(target: "concordia::input", actor, events = accepted, next_tick = next, "input injected");
        Ok(InputInjectResult {
            accepted: u32::try_from(accepted).unwrap_or(u32::MAX),
            next_tick: next,
        })
    }
}

/// The cursor mode gameplay asked for (M21 21.109; Godot's `Input.mouse_mode`, Unreal's
/// `bShowMouseCursor` and mouse lock): `Visible` without a play world or a request. The windowed
/// player reads it and applies it to the OS cursor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct InputCursorMode;

/// `input.cursor_mode` params (none).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct InputCursorModeParams {}

/// `input.cursor_mode` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct InputCursorModeResult {
    /// The mode.
    pub mode: CursorMode,
}

impl Method for InputCursorMode {
    const NAME: &'static str = "input.cursor_mode";
    const MUTATES: bool = false;
    type Params = InputCursorModeParams;
    type Result = InputCursorModeResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        _: InputCursorModeParams,
    ) -> Result<InputCursorModeResult, ApiError> {
        let mode = engine
            .world(WorldSel::play)
            .ok()
            .and_then(|w| w.resource::<CursorMode>().copied())
            .unwrap_or_default();
        Ok(InputCursorModeResult { mode })
    }
}

/// An input error as `InvalidParams` pointing at the event.
fn invalid(error: InputError, index: usize) -> ApiError {
    let mut api = ApiError::new(ApiErrorKind::InvalidParams, error.to_string())
        .at(format!("/events/{index}"));
    if let InputError::UnknownAction { known, .. } = &error {
        api = api.with("known_actions", json!(known)).suggest(
            known
                .iter()
                .map(|k| format!("use one of the map's actions, e.g. {k:?}"))
                .take(3),
        );
    }
    if let InputError::TickInPast { next, .. } = error {
        api = api.suggest([format!("use tick >= {next}, or omit tick for the next one")]);
    }
    api
}
