//! A recording in progress, filled after every tick by an end-of-tick hook.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use concordia_input::{ActionStates, DeviceEvents, TypedText};
use concordia_terra::{EcsError, SimClock, World};

use concordia_core::external::ExternalInputs;

use crate::format::{
    Checkpoint, ExternalOutput, FORMAT_VERSION, InputChange, Replay, ReplayHeader, TICK_HASH_HEX,
    TICKS_PER_LINE,
};

/// Input changes and checkpoints of one recording.
pub(crate) struct Recording {
    pub(crate) header: ReplayHeader,
    /// Project-relative path, as given.
    pub(crate) rel: String,
    /// Where the replay is written.
    pub(crate) file: PathBuf,
    last: Option<ActionStates>,
    inputs: Vec<InputChange>,
    /// External outputs applied (LLM answers), and how many of the world's log were taken.
    external: Vec<ExternalOutput>,
    external_seen: usize,
    checkpoints: Vec<Checkpoint>,
    /// Each tick's world hash prefix, ticks 1, 2, … in order.
    ticks: Vec<String>,
    /// Where checkpoint stills go (`.concordia/ddc`); none: recorded without stills.
    stills: Option<PathBuf>,
    error: Option<String>,
}

impl Recording {
    /// An empty recording; [`Recording::begin`] takes its baseline.
    pub(crate) fn new(
        header: ReplayHeader,
        rel: String,
        file: PathBuf,
        stills: Option<PathBuf>,
    ) -> Self {
        Self {
            header,
            rel,
            file,
            last: None,
            inputs: Vec::new(),
            external: Vec::new(),
            external_seen: 0,
            checkpoints: Vec::new(),
            ticks: Vec::new(),
            stills,
            error: None,
        }
    }

    /// Whether it keeps checkpoint stills.
    pub(crate) fn has_stills(&self) -> bool {
        self.stills.is_some()
    }

    /// Takes the action states before tick 0 and the tick-0 checkpoint.
    pub(crate) fn begin(&mut self, world: &World) {
        self.last = world.resource::<ActionStates>().cloned();
        self.external_seen = world
            .resource::<ExternalInputs>()
            .map_or(0, |l| l.applied.len());
        self.checkpoint(world);
    }

    /// Records the tick just simulated: its input changes, its hash, and a checkpoint when due.
    pub(crate) fn after_tick(&mut self, world: &World) {
        self.note_inputs(world);
        self.note_external(world);
        self.note_state(world);
    }

    /// The action changes, typed text and device events of the tick just simulated.
    fn note_inputs(&mut self, world: &World) {
        let tick = tick_of(world);
        if let (Some(last), Some(now)) = (&self.last, world.resource::<ActionStates>()) {
            let actions = now.changed_since(last);
            let text = world
                .resource::<TypedText>()
                .map(|t| t.0.clone())
                .unwrap_or_default();
            let events = world
                .resource::<DeviceEvents>()
                .map(|e| e.0.clone())
                .unwrap_or_default();
            if !actions.is_empty() || !text.is_empty() || !events.is_empty() {
                self.inputs.push(InputChange {
                    tick: tick.saturating_sub(1),
                    actions,
                    text,
                    events,
                });
            }
            self.last = Some(now.clone());
        }
    }

    /// External outputs applied since the last tick (the world logs them as they apply).
    fn note_external(&mut self, world: &World) {
        let Some(log) = world.resource::<ExternalInputs>() else {
            return;
        };
        for r in log.applied.iter().skip(self.external_seen) {
            self.external.push(ExternalOutput {
                tick: r.tick,
                source: r.source.clone(),
                payload: r.payload.clone(),
            });
        }
        self.external_seen = log.applied.len();
    }

    /// The hash of the tick just simulated, and a checkpoint when one is due.
    pub(crate) fn note_state(&mut self, world: &World) {
        let tick = tick_of(world);
        if tick.is_multiple_of(u64::from(self.header.checkpoint_every.max(1))) {
            self.checkpoint(world);
        }
        self.tick_hash(world, tick);
    }

    /// Notes `tick`'s world hash (reusing a checkpoint taken on it).
    fn tick_hash(&mut self, world: &World, tick: u64) {
        let hash = match self.checkpoints.last().filter(|c| c.tick == tick) {
            Some(c) => c.world.clone(),
            None => match world.state_hash() {
                Ok(h) => h.to_string(),
                Err(e) => {
                    self.error.get_or_insert_with(|| format!("tick hash: {e}"));
                    return;
                }
            },
        };
        self.ticks.push(hash[..TICK_HASH_HEX].to_owned());
    }

    /// Ticks with an input change, and checkpoints taken.
    pub(crate) fn counts(&self) -> (usize, usize) {
        (self.inputs.len(), self.checkpoints.len())
    }

    /// Takes the tick-0 checkpoint only (inputs come from elsewhere: re-blessing a replay).
    pub(crate) fn begin_state(&mut self, world: &World) {
        self.checkpoint(world);
    }

    /// The finished replay with `inputs` in place of recorded ones.
    pub(crate) fn finish_with(
        mut self,
        world: &World,
        inputs: Vec<InputChange>,
    ) -> Result<Replay, String> {
        self.inputs = inputs;
        self.finish(world)
    }

    /// The finished replay, with a last checkpoint at the current tick.
    pub(crate) fn finish(mut self, world: &World) -> Result<Replay, String> {
        let ticks = tick_of(world);
        if self.checkpoints.last().map(|c| c.tick) != Some(ticks) {
            self.checkpoint(world);
        }
        if let Some(error) = self.error {
            return Err(error);
        }
        Ok(Replay {
            version: FORMAT_VERSION,
            header: self.header,
            ticks,
            inputs: self.inputs,
            external: self.external,
            checkpoints: self.checkpoints,
            hashes: self
                .ticks
                .chunks(TICKS_PER_LINE)
                .map(|c| c.concat())
                .collect(),
        })
    }

    fn checkpoint(&mut self, world: &World) {
        let taken = checkpoint(world)
            .map_err(|e| e.to_string())
            .and_then(|mut c| {
                if let Some(root) = &self.stills {
                    c.still = Some(crate::still::store(root, &crate::still::take(world)?)?);
                }
                Ok(c)
            });
        match taken {
            Ok(c) => self.checkpoints.push(c),
            Err(e) => {
                self.error.get_or_insert_with(|| format!("checkpoint: {e}"));
            }
        }
    }
}

/// The world's hashes now.
pub(crate) fn checkpoint(world: &World) -> Result<Checkpoint, EcsError> {
    let digest = world.state_digest()?;
    Ok(Checkpoint {
        tick: tick_of(world),
        world: digest.world.to_string(),
        parts: digest
            .parts
            .into_iter()
            .map(|(name, hash)| (name, hash.to_string()))
            .collect(),
        still: None,
    })
}

/// Ticks completed (0 before the clock exists).
pub(crate) fn tick_of(world: &World) -> u64 {
    world.resource::<SimClock>().map_or(0, |c| c.tick.0)
}

/// The current play session's recording, shared with its end-of-tick hook; empty once stopped.
#[derive(Clone, Default)]
pub(crate) struct RecordingHandle(Arc<Mutex<Option<Recording>>>);

impl RecordingHandle {
    pub(crate) fn new(recording: Recording) -> Self {
        Self(Arc::new(Mutex::new(Some(recording))))
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Option<Recording>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
