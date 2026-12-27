//! Saves in the play world (M21 21.26, ADR-0445). The world's [`PlaySaveCache`] holds every save
//! and the settings; a processor that declares `SaveCache` gets it as a one-row column, so reads
//! are synchronous. Save commands change the cache (at once for a processor that declared it as
//! a write, else at the end of the phase in plan order) and then go to the world's
//! [`SaveService`], which the saves module provides to write the files. Without one (no
//! `[saves]`) the cache still changes and a warning says nothing is written.

use std::sync::Arc;

use concordia_reflect::Reflect;
use concordia_reflect::wire::ColumnWriter;
use concordia_script_protocol::{AppliedSettings, QueuedSave, SaveCache, SaveOp, UserSettings};
use concordia_terra::World;

/// What writes script save commands out (the saves module implements it).
pub trait SaveHandler: Send + Sync + std::fmt::Debug {
    /// Persists `save` (already applied to the world's [`PlaySaveCache`]).
    fn apply(&self, world: &mut World, save: QueuedSave);
}

/// The play world's save handler (a world resource).
#[derive(Debug, Clone)]
pub struct SaveService(pub Arc<dyn SaveHandler>);

/// The play world's saves and settings (a world resource), with their wire encoding.
#[derive(Debug, Clone, Default)]
pub struct PlaySaveCache {
    cache: SaveCache,
    wire: Vec<u8>,
    seeded: bool,
}

impl PlaySaveCache {
    /// A cache not loaded yet (the saves module seeds it on the first tick).
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether [`Self::seed`] ran.
    pub fn is_seeded(&self) -> bool {
        self.seeded
    }

    /// Loads `cache` (from the files, or from a replay's recording).
    pub fn seed(&mut self, cache: SaveCache) -> Result<(), String> {
        self.wire = encode(&cache)?;
        self.cache = cache;
        self.seeded = true;
        Ok(())
    }

    /// The saves.
    pub fn cache(&self) -> &SaveCache {
        &self.cache
    }

    /// Applies a write, a delete or a settings write.
    pub fn apply(&mut self, op: &SaveOp) -> Result<(), String> {
        let mut next = self.cache.clone();
        next.apply(op)?;
        self.wire = encode(&next)?;
        self.cache = next;
        Ok(())
    }

    /// The one-row `SaveCache` column a declaring processor gets.
    pub(crate) fn wire(&self) -> Result<Vec<u8>, String> {
        match self.wire.is_empty() {
            true => encode(&self.cache),
            false => Ok(self.wire.clone()),
        }
    }
}

/// `cache` as a one-row wire column.
pub(crate) fn encode(cache: &SaveCache) -> Result<Vec<u8>, String> {
    let info = SaveCache::type_info();
    let fail = |e: concordia_reflect::wire::WireError| format!("{}: {e}", info.name);
    let mut writer = ColumnWriter::new(info, 1).map_err(fail)?;
    writer.write(0, cache).map_err(fail)?;
    Ok(writer.finish().map_err(fail)?.into_bytes())
}

/// Applies `save` at the end of its phase: to the cache unless the run already did (`cached`),
/// then through `world`'s [`SaveService`].
pub(crate) fn apply(world: &mut World, save: QueuedSave, cached: bool) {
    if !cached
        && let Some(cache) = world.resource_mut::<PlaySaveCache>()
        && let Err(error) = cache.apply(&save.op)
    {
        tracing::warn!(target: "concordia::saves", actor = %save.actor, tick = save.tick, op = save.op.name(), error, "save command refused");
        return;
    }
    match world.resource::<SaveService>().map(|s| Arc::clone(&s.0)) {
        Some(handler) => handler.apply(world, save),
        None => {
            tracing::warn!(target: "concordia::saves", actor = %save.actor, tick = save.tick, "save not written: this project has no [saves] section");
        }
    }
}

/// Puts `settings` into effect in `world`'s [`AppliedSettings`] (inserted when missing), the one
/// path scripts, loaded saves and the Engine API share (M21 21.33); refused settings change
/// nothing.
pub fn apply_settings(world: &mut World, settings: UserSettings) -> Result<(), String> {
    if world.resource::<AppliedSettings>().is_none() {
        world.insert_resource(AppliedSettings::default());
    }
    match world.resource_mut::<AppliedSettings>() {
        Some(applied) => applied.apply(settings),
        None => Err("the world keeps no applied settings".into()),
    }
}
