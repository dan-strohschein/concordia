//! The `replay` engine module.

use std::any::Any;
use std::sync::{Arc, Mutex, PoisonError};

use concordia_api::{
    ApiError, CallCtx, Engine, EngineModule, LevelChange, MethodInfo, PlaySetup, RecordedAgain,
};
use concordia_terra::{Schedule, World, tick_end};

use crate::record::{Recording, RecordingHandle};

/// A recording waiting for its play world (set by `replay.record`, taken by `start_play_in`).
#[derive(Clone, Default)]
pub(crate) struct Pending(Arc<Mutex<Option<Recording>>>);

impl Pending {
    pub(crate) fn set(&self, recording: Recording) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(recording);
    }

    pub(crate) fn take(&self) -> Option<Recording> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// Builds an engine for another project directory with `threads` job threads (the app injects
/// one, so `ab` runs can replay on a second build; the replay crate can't build projects).
pub type EngineFactory =
    Arc<dyn Fn(&std::path::Path, std::num::NonZeroUsize) -> Result<Engine, ApiError> + Send + Sync>;

/// The module's engine-lifetime state.
#[derive(Clone, Default)]
pub(crate) struct ReplayState {
    pub(crate) pending: Pending,
    pub(crate) factory: Option<EngineFactory>,
}

/// Serves `replay.record` and `replay.run`; enabled by `[replay]` in `concordia.toml`.
#[derive(Default)]
pub struct ReplayModule {
    state: ReplayState,
}

impl std::fmt::Debug for ReplayModule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReplayModule").finish_non_exhaustive()
    }
}

impl ReplayModule {
    /// A replay module.
    pub fn new() -> Self {
        Self::default()
    }

    /// Lets `ab` runs build the other engine with `factory`.
    pub fn with_factory(mut self, factory: EngineFactory) -> Self {
        self.state.factory = Some(factory);
        self
    }
}

impl EngineModule for ReplayModule {
    fn name(&self) -> &'static str {
        "replay"
    }

    fn methods(&self) -> Vec<MethodInfo> {
        crate::methods::methods()
    }

    fn engine_state(&self) -> Option<Box<dyn Any + Send>> {
        Some(Box::new(self.state.clone()))
    }

    fn recording(&self, engine: &Engine) -> Option<String> {
        let handle = engine.play_state::<RecordingHandle>()?;
        handle
            .lock()
            .as_ref()
            .map(|recording| recording.rel.clone())
    }

    fn record_again(&self, engine: &mut Engine, ctx: &CallCtx) -> Result<RecordedAgain, ApiError> {
        crate::recorder::again(engine, ctx)
    }

    /// A pending recording joins the new play world: an end-of-tick hook fills it.
    fn start_play_in(&self, _: &mut Engine, _: &mut World) -> Result<PlaySetup, ApiError> {
        let Some(recording) = self.state.pending.take() else {
            return Ok(PlaySetup::default());
        };
        let handle = RecordingHandle::new(recording);
        Ok(PlaySetup {
            schedule: hooked(&handle),
            state: Some(Box::new(handle)),
        })
    }

    /// A recording goes on across a level change (M21 21.35): the new world gets its hook.
    fn carry_level(&self, _: &mut Engine, change: &mut LevelChange<'_>) -> Result<(), ApiError> {
        let Some(handle) = change.old_state::<RecordingHandle>().cloned() else {
            return Ok(());
        };
        change.schedule.append(hooked(&handle));
        change.keep_state(Box::new(handle));
        Ok(())
    }
}

/// A schedule holding only the end-of-tick hook that fills `handle`'s recording.
fn hooked(handle: &RecordingHandle) -> Schedule {
    let hook = handle.clone();
    let mut schedule = Schedule::new();
    schedule.add_tick_end(tick_end("replay.record", move |world: &World| {
        if let Some(recording) = hook.lock().as_mut() {
            recording.after_tick(world);
        }
    }));
    schedule
}
