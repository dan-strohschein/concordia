//! Engine modules: how crates add types, systems, methods and play-time state (ADR-0046).

use std::any::Any;
use std::fmt;
use std::sync::Arc;

use concordia_reflect::{Reflect, RegistryError, TypeRegistry};
use concordia_scene::builtin;
use concordia_terra::{Schedule, World};
use serde::{Deserialize, Serialize};

use crate::error::ApiError;
use crate::method::MethodInfo;

/// A unit of engine functionality (input, physics, render, ...); every hook has a no-op default.
pub trait EngineModule: Send + Sync + fmt::Debug {
    /// Unique module name, e.g. `"physics"`.
    fn name(&self) -> &'static str;

    /// Registers the module's reflected types and components.
    fn register_types(&self, _registry: &mut TypeRegistry) -> Result<(), RegistryError> {
        Ok(())
    }

    /// Engine API methods the module adds (names must be unique across modules).
    fn methods(&self) -> Vec<MethodInfo> {
        Vec::new()
    }

    /// Ready-made entities the module offers to `entity.templates` / `entity.create` (e.g. lights).
    fn templates(&self) -> Vec<crate::Template> {
        Vec::new()
    }

    /// State that lives as long as the engine (e.g. an asset database), reachable through `Engine::state`.
    fn engine_state(&self) -> Option<Box<dyn Any + Send>> {
        None
    }

    /// The code this module runs (e.g. loaded script builds), so a replay can tell whether it
    /// was recorded with the same code (ADR-0072).
    fn fingerprints(&self) -> Vec<Fingerprint> {
        Vec::new()
    }

    /// The recording of play this module is making now (its project-relative file), if any.
    fn recording(&self, _engine: &crate::Engine) -> Option<String> {
        None
    }

    /// Saves the recording it is making, starts play again from the open scene and records that
    /// under a new name. Nothing changes on an error.
    fn record_again(
        &self,
        _engine: &mut crate::Engine,
        _ctx: &crate::CallCtx,
    ) -> Result<RecordedAgain, ApiError> {
        Err(ApiError::from_kind(crate::ApiErrorKind::NotPlaying))
    }

    /// Read-only resources the module serves (`concordia://…`), which MCP lists after its own
    /// and reads through `resource.read`, e.g. the rig module's unit catalogue.
    fn resources(&self) -> Vec<crate::ModuleResource> {
        Vec::new()
    }

    /// Why parts of the module failed to load (e.g. a project's script module), each naming
    /// the file or module; requests whose errors these could explain (an unknown component or
    /// type) report them as the cause.
    fn load_errors(&self) -> Vec<String> {
        Vec::new()
    }

    /// Called once on the engine thread when the engine is built (every module's types, methods
    /// and state exist), e.g. to load plugins into the registries.
    fn started(&self, _engine: &mut crate::Engine) {}

    /// Called on the engine thread after the play simulation advanced at least one tick (in real
    /// time, or by `sim.step`).
    fn after_sim(&self, _engine: &mut crate::Engine) {}

    /// Called on the engine thread after project documents changed through the command log
    /// (an edit, undo, redo or abort), e.g. to re-import or reload them.
    fn documents_changed(
        &self,
        _engine: &mut crate::Engine,
        _changes: &[concordia_command::DocumentChange],
    ) {
    }

    /// Called on the engine thread at every housekeeping pass (before each request, and at
    /// least every [`EngineModule::poll_interval`] while idle), e.g. to drain a file watcher.
    fn poll(&self, _engine: &mut crate::Engine) {}

    /// How often an idle engine must still call [`EngineModule::poll`] (`None`: only when
    /// something else wakes it).
    fn poll_interval(&self) -> Option<std::time::Duration> {
        None
    }

    /// Called once per new play world (which it may prepare, e.g. insert resources): systems to run after earlier modules', and state kept until the play world is discarded.
    fn start_play(&self, _world: &mut World) -> Result<PlaySetup, ApiError> {
        Ok(PlaySetup::default())
    }

    /// Debug layers this module draws (names unique across modules), e.g. `"navmesh"`.
    fn debug_layers(&self) -> Vec<&'static str> {
        Vec::new()
    }

    /// `layer`'s geometry in `world`, or `None` when there is nothing to draw.
    fn debug_geometry(
        &self,
        _engine: &crate::Engine,
        _world: crate::WorldSel,
        _layer: &str,
    ) -> Option<crate::DebugGeometry> {
        None
    }

    /// The in-game UI `world` draws into `frame` (ADR-0060), or `None` when it draws none.
    fn ui_draw(
        &self,
        _engine: &mut crate::Engine,
        _world: crate::WorldSel,
        _frame: &crate::UiFrame,
    ) -> Option<crate::UiDrawList> {
        None
    }

    /// Called once as play ends in a play world about to be discarded (`sim.stop`, a restart, a
    /// level travel), before any module's [`stop_play`](Self::stop_play) (M21 21.111; Unreal's
    /// `AActor::EndPlay`): the world is whole, e.g. for scripts' end-play processors.
    fn end_play(&self, _engine: &mut crate::Engine, _world: &mut World) {}

    /// Called once as a play world is discarded (`sim.stop`, a restart, a scene change), before it
    /// is dropped, e.g. to report what the session leaked or free what it held elsewhere.
    fn stop_play(&self, _engine: &mut crate::Engine, _world: &mut World) {}

    /// Called during a level change (M21 21.35, ADR-0450) after every module started the new
    /// play world and before it is planned: moves what outlives a level (Unreal's game instance
    /// and local player) from the old world, already stopped, into the new one.
    fn carry_level(
        &self,
        _engine: &mut crate::Engine,
        _change: &mut LevelChange<'_>,
    ) -> Result<(), ApiError> {
        Ok(())
    }

    /// [`EngineModule::start_play`] with the engine in view (its registry, templates, seed and
    /// module states, e.g. to load assets); the engine calls this, and by default it calls `start_play`.
    fn start_play_in(
        &self,
        _engine: &mut crate::Engine,
        world: &mut World,
    ) -> Result<PlaySetup, ApiError> {
        self.start_play(world)
    }
}

/// A level change in progress: the old play world (stopped, about to be dropped) and the new one
/// (started by every module, not yet planned), with the new session's schedule and states.
pub struct LevelChange<'a> {
    /// The old play world.
    pub from: &'a mut World,
    /// The new play world.
    pub to: &'a mut World,
    /// The new play world's schedule, for systems a carried state needs (e.g. a recording's hook).
    pub schedule: &'a mut Schedule,
    pub(crate) from_states: &'a [Box<dyn Any + Send>],
    pub(crate) to_states: &'a mut Vec<Box<dyn Any + Send>>,
}

impl LevelChange<'_> {
    /// Moves resource `R` from the old world into the new one, replacing the new one's; `false`
    /// when the old world had none.
    pub fn carry<R: concordia_terra::Resource + Clone>(&mut self) -> bool {
        match self.from.remove_resource::<R>() {
            Some(value) => {
                self.to.insert_resource(value);
                true
            }
            None => false,
        }
    }

    /// The old play session's module state of type `T`, if any.
    pub fn old_state<T: Any>(&self) -> Option<&T> {
        self.from_states.iter().find_map(|s| s.downcast_ref::<T>())
    }

    /// Keeps `state` as module state of the new play session.
    pub fn keep_state(&mut self, state: Box<dyn Any + Send>) {
        self.to_states.push(state);
    }
}

impl fmt::Debug for LevelChange<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LevelChange")
            .field("from", &self.from.len())
            .field("to", &self.to.len())
            .finish_non_exhaustive()
    }
}

/// A recording saved, and the one begun after it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordedAgain {
    /// The file the old recording was written to.
    pub saved: String,
    /// The file the new one will be written to.
    pub recording: String,
}

/// One piece of code a module runs, identified by a content hash.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct Fingerprint {
    /// The engine module, e.g. `"scripts"`.
    pub module: String,
    /// What it runs, e.g. a script module's name.
    pub name: String,
    /// How it runs, e.g. `"wasm"`, `"native"` or `"linked"`.
    pub kind: String,
    /// BLAKE3 of the code (or of its description), as hex.
    pub hash: String,
}

/// What a module contributes to one play session.
#[derive(Default)]
pub struct PlaySetup {
    /// Systems appended to the play schedule.
    pub schedule: Schedule,
    /// Runtime state (e.g. a physics system), reachable through [`crate::Engine::play_state`].
    pub state: Option<Box<dyn Any + Send>>,
}

impl fmt::Debug for PlaySetup {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PlaySetup")
            .field("systems", &self.schedule.names())
            .field("state", &self.state.is_some())
            .finish()
    }
}

/// The core module followed by `modules`: every engine's module list.
pub(crate) fn with_core(modules: &[Arc<dyn EngineModule>]) -> Vec<Arc<dyn EngineModule>> {
    let core: Arc<dyn EngineModule> = Arc::new(CoreModule);
    std::iter::once(core)
        .chain(modules.iter().cloned())
        .collect()
}

/// The M0 built-ins: `Name`, `Transform`, `Parent`, `Velocity`, `integrate_velocity` and the core methods.
#[derive(Debug)]
pub(crate) struct CoreModule;

impl EngineModule for CoreModule {
    fn name(&self) -> &'static str {
        "core"
    }

    fn register_types(&self, registry: &mut TypeRegistry) -> Result<(), RegistryError> {
        builtin::register(registry)?;
        concordia_terra_sim::register(registry)
    }

    fn methods(&self) -> Vec<MethodInfo> {
        crate::methods::all()
    }

    fn templates(&self) -> Vec<crate::Template> {
        vec![crate::Template::new(
            "Empty",
            "An entity with only a name and a transform: a group or pivot for other entities.",
            [
                ("Name", serde_json::json!("Empty")),
                (
                    "Transform",
                    serde_json::to_value(builtin::Transform::default()).unwrap_or_default(),
                ),
            ],
        )]
    }

    fn start_play(&self, _: &mut World) -> Result<PlaySetup, ApiError> {
        Ok(PlaySetup {
            schedule: builtin::headless_schedule(),
            state: None,
        })
    }

    /// The session's clock (its time dilation back to 1, as a new Unreal world's), RNG stream and
    /// external-input log carry over, so ticks and replays stay continuous.
    fn carry_level(
        &self,
        _: &mut crate::Engine,
        change: &mut LevelChange<'_>,
    ) -> Result<(), ApiError> {
        change.carry::<concordia_core::rng::SimRng>();
        change.carry::<concordia_core::external::ExternalInputs>();
        if change.carry::<concordia_terra::SimClock>()
            && let Some(clock) = change.to.resource_mut::<concordia_terra::SimClock>()
        {
            clock.time_scale = concordia_terra::TimeScale::ONE;
        }
        Ok(())
    }
}
