//! Saves in a play world (ADR-0445). On its first tick the world's [`PlaySaveCache`] is seeded
//! with every save and the settings, read once from the folder and logged as one external input
//! (`save:snapshot`); a replay seeds it from that record and never reads the folder. Script reads
//! answer from the cache; writes and deletes change it (in `concordia-script`) and then reach the
//! folder here, except in a replay, which writes nothing. The loaded settings are put into effect
//! ([`AppliedSettings`], M21 21.33).

use concordia_core::external::ExternalInputs;
use concordia_script::{PlaySaveCache, SaveHandler};
use concordia_script_protocol::QueuedSave;
use concordia_script_protocol::report::ReportOp;
use concordia_script_protocol::save::{AppliedSettings, SaveCache, SaveOp, UserSettings};
use concordia_terra::World;

use crate::{SaveError, SaveStore};

/// The external input a play world's first save snapshot is logged as.
pub const SNAPSHOT_SOURCE: &str = "save:snapshot";

/// Writes script save commands to a [`SaveStore`] and seeds the play world's cache from it.
#[derive(Debug, Clone)]
pub struct PlaySaves {
    store: SaveStore,
}

impl PlaySaves {
    /// Saves into `store`.
    pub fn new(store: SaveStore) -> Self {
        Self { store }
    }

    /// The store.
    pub fn store(&self) -> &SaveStore {
        &self.store
    }

    /// Seeds `world`'s cache on `tick` unless it is already seeded: from the recording in a
    /// replay, otherwise from the folder, logged.
    pub fn seed(&self, world: &mut World, tick: u64) {
        if world
            .resource::<PlaySaveCache>()
            .is_some_and(PlaySaveCache::is_seeded)
        {
            return;
        }
        if world.resource::<ExternalInputs>().is_none() {
            world.insert_resource(ExternalInputs::default());
        }
        let cache = match world.resource_mut::<ExternalInputs>() {
            Some(log) if log.is_playback() => recorded(log, tick),
            Some(log) => self.load(log, tick),
            None => SaveCache::default(),
        };
        if world.resource::<PlaySaveCache>().is_none() {
            world.insert_resource(PlaySaveCache::new());
        }
        let settings = cache.settings.clone();
        if let Some(play) = world.resource_mut::<PlaySaveCache>()
            && let Err(error) = play.seed(cache)
        {
            tracing::warn!(target: "concordia::saves", error, "saves not loaded");
            let _ = play.seed(SaveCache::default());
        }
        apply_loaded(world, settings);
    }

    /// Reads the folder and logs what it read.
    fn load(&self, log: &mut ExternalInputs, tick: u64) -> SaveCache {
        let (cache, problems) = self.store.snapshot();
        for problem in problems {
            tracing::warn!(target: "concordia::saves", error = %problem, "save left out");
        }
        match serde_json::to_string(&cache) {
            Ok(payload) => log.apply(tick, SNAPSHOT_SOURCE, &payload),
            Err(e) => {
                tracing::warn!(target: "concordia::saves", error = %e, "save snapshot not logged");
            }
        }
        cache
    }

    fn write(&self, op: &SaveOp) -> Result<(), SaveError> {
        match op {
            SaveOp::Write { slot, user, data } => self.store.write(*user, slot, data),
            SaveOp::Delete { slot, user } => self.store.delete(*user, slot).map(drop),
            SaveOp::WriteSettings(settings) => self.store.write_settings(settings),
            SaveOp::Report(report) => self.store.apply_report(report),
        }
    }
}

/// Puts the loaded settings into effect, as Unreal applies `UGameUserSettings` at start (M21
/// 21.33); unreadable ones leave the defaults in effect.
fn apply_loaded(world: &mut World, settings: UserSettings) {
    let mut applied = world
        .resource::<AppliedSettings>()
        .cloned()
        .unwrap_or_default();
    if let Err(error) = applied.apply(settings) {
        tracing::warn!(target: "concordia::saves", error, "saved settings not applied");
        return;
    }
    world.insert_resource(applied);
}

/// The recorded snapshot (an empty cache, with a warning, when the recording has none).
fn recorded(log: &ExternalInputs, tick: u64) -> SaveCache {
    let Some(payload) = log.recorded(tick, SNAPSHOT_SOURCE) else {
        tracing::warn!(target: "concordia::saves", tick, "the recording has no save snapshot; replaying with none");
        return SaveCache::default();
    };
    serde_json::from_str(payload).unwrap_or_else(|e| {
        tracing::warn!(target: "concordia::saves", error = %e, "the recorded save snapshot doesn't read");
        SaveCache::default()
    })
}

impl SaveHandler for PlaySaves {
    fn apply(&self, world: &mut World, save: QueuedSave) {
        let playback = world
            .resource::<ExternalInputs>()
            .is_some_and(ExternalInputs::is_playback);
        if playback {
            return;
        }
        let QueuedSave { actor, tick, op } = save;
        if let SaveOp::Report(ReportOp::Capture { path }) = &op {
            crate::reports::request_capture(world, path.clone());
        }
        match self.write(&op) {
            Ok(()) => {
                tracing::info!(target: "concordia::saves", actor, tick, op = op.name(), "save written");
            }
            Err(error) => {
                tracing::warn!(target: "concordia::saves", actor, tick, op = op.name(), %error, "save not written");
            }
        }
    }
}
