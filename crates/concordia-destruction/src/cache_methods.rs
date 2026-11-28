//! `destruction.record` and `destruction.play` (M8 8.6, ADR-0181): record a breakable's collapse
//! into the DDC and name it in its recipe; play it back with no simulation.

use std::collections::BTreeSet;
use std::sync::Arc;

use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, Method, WorldSel};
use concordia_assets::PieceRenderer;
use concordia_command::Actor;
use concordia_core::ddc::{Ddc, DdcKey};
use concordia_core::id::EntityId;
use concordia_fracture::{CacheEntry, CacheReplay};
use concordia_physics::RigidBody;
use concordia_reflect::Reflect;
use concordia_terra::World;
use serde::{Deserialize, Serialize};

use crate::cache::{Cache, CacheSpec, Recorder};
use crate::caching::{PendingRebuild, Playback, Playbacks, Recording, Recordings, stop_simulating};
use crate::{Breakable, Fragment};

/// A `destruction.record` action.
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum CacheRecordAction {
    /// Start recording the breakable's parts each tick.
    #[default]
    start,
    /// Store the cache in the DDC and name it in the recipe.
    stop,
}

/// Record a breakable's collapse in play: start samples every part of it each tick; stop stores the cache in .concordia/ddc and names it in the .breakable.ron recipe (an undoable edit).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct DestructionRecord;

/// `destruction.record` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct CacheRecordParams {
    /// start (default) or stop.
    pub action: Option<CacheRecordAction>,
    /// The breakable in play (as authored; its parts are followed through every split).
    pub entity: EntityId,
    /// With start: the cache's name in the recipe, e.g. collapse.
    pub name: Option<String>,
    /// With start: ticks between keyframes, where play can switch to live simulation (default 60).
    #[reflect(range(min = 1.0, max = 100000.0))]
    pub checkpoint_every: Option<u32>,
    /// With start: the replay being recorded alongside (replay.record), so destruction.rebuild can rebuild the cache from it.
    pub replay: Option<String>,
    /// Who records (the recipe edit's actor).
    pub actor: Option<Actor>,
}

/// `destruction.record` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct CacheRecordResult {
    /// recording or stopped.
    pub state: String,
    /// Ticks recorded so far.
    pub ticks: u32,
    /// With stop: the cache's DDC key.
    pub key: Option<String>,
    /// With stop: the recipe that names it.
    pub recipe: Option<String>,
}

/// Play a recorded collapse on a breakable in play: its parts follow the cache with no simulation, then switch to live simulation at live_at (a cache tick; a keyframe is exact).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct DestructionPlay;

/// `destruction.play` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct CachePlayParams {
    /// The breakable in play, not yet broken.
    pub entity: EntityId,
    /// The cache's name in its recipe.
    pub name: String,
    /// The cache tick at which its parts become simulated again (none: hold the last pose).
    pub live_at: Option<u32>,
}

/// `destruction.play` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct CachePlayResult {
    /// Ticks in the cache.
    pub ticks: u32,
    /// Parts it holds over its whole length.
    pub parts: u32,
}

impl Method for DestructionRecord {
    const NAME: &'static str = "destruction.record";
    const MUTATES: bool = true;
    type Params = CacheRecordParams;
    type Result = CacheRecordResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: CacheRecordParams,
    ) -> Result<CacheRecordResult, ApiError> {
        match p.action.unwrap_or_default() {
            CacheRecordAction::start => start(engine, p),
            CacheRecordAction::stop => stop(engine, ctx, p.entity),
        }
    }
}

impl Method for DestructionPlay {
    const NAME: &'static str = "destruction.play";
    const MUTATES: bool = false;
    type Params = CachePlayParams;
    type Result = CachePlayResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: CachePlayParams,
    ) -> Result<CachePlayResult, ApiError> {
        let world = play_world(engine)?;
        let (Some(fragment), Some(breakable)) = (
            world.get::<Fragment>(p.entity).cloned(),
            world.get::<Breakable>(p.entity).cloned(),
        ) else {
            return Err(
                invalid(format!("{} is not an unbroken breakable in play", p.entity)).at("/entity"),
            );
        };
        if playbacks(world).0.contains_key(&p.entity) {
            return Err(invalid(format!("{} is already playing a cache", p.entity)).at("/entity"));
        }
        let cache = Arc::new(load_cache(engine, &fragment.recipe, &p.name)?);
        if p.live_at.is_some_and(|at| at > cache.ticks) {
            let message = format!("`live_at` is past the cache's {} ticks", cache.ticks);
            return Err(invalid(message).at("/live_at"));
        }
        let world = engine.play_world_mut()?;
        let playback = Playback {
            name: p.name,
            cache: cache.clone(),
            tick: 0,
            live_at: p.live_at,
            breakable,
            body: world
                .get::<RigidBody>(p.entity)
                .cloned()
                .unwrap_or_else(RigidBody::dynamic),
            drawn: world.get::<PieceRenderer>(p.entity).cloned(),
            shown: BTreeSet::from([p.entity]),
        };
        stop_simulating(world, p.entity).map_err(internal)?;
        let mut all = playbacks(world);
        all.0.insert(p.entity, playback);
        world.insert_resource(all);
        Ok(CachePlayResult {
            ticks: cache.ticks,
            parts: cache.parts(),
        })
    }
}

/// Starts recording `p.entity`, a breakable set up in play.
fn start(engine: &mut Engine, p: CacheRecordParams) -> Result<CacheRecordResult, ApiError> {
    let name = p
        .name
        .ok_or_else(|| invalid("start needs a `name` for the cache").at("/name"))?;
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(invalid("a cache's name is letters, digits, `_` and `-`").at("/name"));
    }
    let spec = CacheSpec {
        checkpoint_every: p
            .checkpoint_every
            .unwrap_or(CacheSpec::default().checkpoint_every),
        ..CacheSpec::default()
    };
    let recorder = Recorder::new(spec, engine.sim_rate().hz())
        .map_err(|e| invalid(e.to_string()).at("/checkpoint_every"))?;
    let world = play_world(engine)?;
    let Some(fragment) = world.get::<Fragment>(p.entity).cloned() else {
        return Err(invalid(format!(
            "{} is not a breakable set up in play (step once after sim.play)",
            p.entity
        ))
        .at("/entity"));
    };
    let mut all = recordings(world);
    if all.0.contains_key(&p.entity) {
        return Err(invalid(format!("{} is already being recorded", p.entity)).at("/entity"));
    }
    let recording = Recording {
        name,
        recipe: fragment.recipe,
        recorder,
        alive: BTreeSet::from([p.entity]),
        replay: p.replay,
        first: None,
        armed: None,
    };
    all.0.insert(p.entity, recording);
    engine.play_world_mut()?.insert_resource(all);
    Ok(CacheRecordResult {
        state: "recording".into(),
        ticks: 0,
        key: None,
        recipe: None,
    })
}

/// Stops recording `entity`: stores the cache and names it in the recipe.
fn stop(
    engine: &mut Engine,
    ctx: &CallCtx,
    entity: EntityId,
) -> Result<CacheRecordResult, ApiError> {
    let world = engine.play_world_mut()?;
    let mut all = recordings(world);
    let recording = all
        .0
        .remove(&entity)
        .ok_or_else(|| invalid(format!("{entity} is not being recorded")).at("/entity"))?;
    world.insert_resource(all);
    let replay = match (recording.replay.clone(), recording.first) {
        (Some(path), Some(tick)) => Some(CacheReplay { path, entity, tick }),
        _ => None,
    };
    let cache = recording.recorder.finish();
    if cache.ticks == 0 {
        return Err(invalid(
            "nothing was recorded: step at least one tick before stop",
        ));
    }
    let key = store(engine, &cache)?;
    let mut recipe = concordia_fracture::read_recipe(engine, &recording.recipe)?;
    let entry = CacheEntry {
        key: key.to_string(),
        recipe: concordia_fracture::recipe_hash(&recipe).map_err(internal)?,
        ticks: cache.ticks,
        rate_hz: cache.rate_hz,
        checkpoint_every: cache.checkpoint_every,
        replay,
        file: None,
    };
    recipe.caches.insert(recording.name, entry);
    concordia_fracture::write_recipe(
        engine,
        ctx,
        "destruction.record",
        &recording.recipe,
        &recipe,
    )?;
    Ok(CacheRecordResult {
        state: "stopped".into(),
        ticks: cache.ticks,
        key: Some(key.to_string()),
        recipe: Some(recording.recipe),
    })
}

/// The cache `name` of the recipe at `path`, refusing a stale or missing one.
fn load_cache(engine: &Engine, path: &str, name: &str) -> Result<Cache, ApiError> {
    let recipe = concordia_fracture::read_recipe(engine, path)?;
    let record_again = || format!("record it again with destruction.record (name: {name})");
    let Some(entry) = recipe.caches.get(name) else {
        let known: Vec<&str> = recipe.caches.keys().map(String::as_str).collect();
        let message = format!("{path} has no cache {name:?}; it has: {}", known.join(", "));
        return Err(invalid(message).at("/name"));
    };
    if concordia_fracture::recipe_hash(&recipe).map_err(internal)? != entry.recipe {
        let message = format!("cache {name:?} is stale: {path} changed since it was recorded");
        return Err(invalid(message).at("/name").suggest([record_again()]));
    }
    let bytes = cache_bytes(engine, entry).ok_or_else(|| {
        let fix = match entry.replay {
            Some(_) => {
                format!("rebuild it from its replay with destruction.rebuild (name: {name})")
            }
            None => record_again(),
        };
        let message = format!("cache {name:?} is missing from .concordia/ddc");
        invalid(message).at("/name").suggest([fix])
    })?;
    Cache::decode(&bytes).map_err(|e| invalid(e.to_string()).at("/name").suggest([record_again()]))
}

/// A cache's bytes: from the DDC, else from its exported file when that holds the same key.
fn cache_bytes(engine: &Engine, entry: &CacheEntry) -> Option<Vec<u8>> {
    let key: DdcKey = entry.key.parse().ok()?;
    if let Ok(Some(bytes)) = ddc(engine).get(&key) {
        return Some(bytes);
    }
    let file = engine
        .project_file(entry.file.as_deref()?, EXPORT_EXTENSION)
        .ok()?;
    let bytes = std::fs::read(file).ok()?;
    (cache_key(&bytes) == key).then_some(bytes)
}

/// A cache file's extension (`destruction.export`).
const EXPORT_EXTENSION: &str = ".dcache";

/// The DDC key of a cache's bytes.
fn cache_key(bytes: &[u8]) -> DdcKey {
    DdcKey::of(&[b"concordia-destruction-cache", bytes])
}

/// Stores `cache` in the DDC; returns its key.
fn store(engine: &Engine, cache: &Cache) -> Result<DdcKey, ApiError> {
    let bytes = cache.encode().map_err(internal)?;
    let key = cache_key(&bytes);
    ddc(engine).put(&key, &bytes).map_err(internal)?;
    Ok(key)
}

/// The recipe at `path` and its cache entry `name`.
fn entry(
    engine: &Engine,
    path: &str,
    name: &str,
) -> Result<(concordia_fracture::Breakable, CacheEntry), ApiError> {
    let recipe = concordia_fracture::read_recipe(engine, path)?;
    let entry = recipe.caches.get(name).cloned().ok_or_else(|| {
        let known: Vec<&str> = recipe.caches.keys().map(String::as_str).collect();
        invalid(format!(
            "{path} has no cache {name:?}; it has: {}",
            known.join(", ")
        ))
        .at("/name")
    })?;
    Ok((recipe, entry))
}

fn ddc(engine: &Engine) -> Ddc {
    Ddc::new(engine.project().join(".concordia/ddc"))
}

/// The play world (an error when nothing is playing).
fn play_world(engine: &Engine) -> Result<&World, ApiError> {
    engine
        .world(WorldSel::play)
        .map_err(|_| invalid("nothing is playing: call sim.play or sim.step first"))
}

fn recordings(world: &World) -> Recordings {
    world.resource::<Recordings>().cloned().unwrap_or_default()
}

fn playbacks(world: &World) -> Playbacks {
    world.resource::<Playbacks>().cloned().unwrap_or_default()
}

fn invalid(message: impl Into<String>) -> ApiError {
    ApiError::new(ApiErrorKind::InvalidParams, message)
}

fn internal(e: impl std::fmt::Display) -> ApiError {
    ApiError::new(ApiErrorKind::Internal, e.to_string())
}

/// Rebuild a recipe's cache by running the replay it was recorded with (when .concordia/ddc lacks it); the rebuilt cache must match the recorded one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct DestructionRebuild;

/// Write a recipe's cache to a project file (.dcache) to commit, read when .concordia/ddc lacks it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct DestructionExport;

/// `destruction.rebuild` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct CacheRebuildParams {
    /// The .breakable.ron recipe.
    pub recipe: String,
    /// The cache's name in it.
    pub name: String,
    /// Who asks.
    pub actor: Option<Actor>,
}

/// `destruction.export` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct CacheExportParams {
    /// The .breakable.ron recipe.
    pub recipe: String,
    /// The cache's name in it.
    pub name: String,
    /// The project file to write, ending in .dcache.
    pub path: String,
    /// Who exports (the recipe edit's actor).
    pub actor: Option<Actor>,
}

/// `destruction.rebuild` and `destruction.export` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct CacheKeyResult {
    /// The cache's DDC key.
    pub key: String,
    /// Ticks it holds.
    pub ticks: u32,
}

impl Method for DestructionRebuild {
    const NAME: &'static str = "destruction.rebuild";
    const MUTATES: bool = false;
    type Params = CacheRebuildParams;
    type Result = CacheKeyResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: CacheRebuildParams,
    ) -> Result<CacheKeyResult, ApiError> {
        let (_, entry) = entry(engine, &p.recipe, &p.name)?;
        let Some(source) = entry.replay.clone() else {
            let message = format!(
                "cache {:?} was recorded without a replay, so it can't be rebuilt: record it again",
                p.name
            );
            return Err(invalid(message).at("/name"));
        };
        arm_rebuild(engine, &p, &entry, &source)?;
        let ran = engine.call(
            ctx.session,
            "replay.run",
            serde_json::json!({"path": source.path}),
        );
        if let Some(pending) = engine.state_mut::<PendingRebuild>() {
            pending.0 = None;
        }
        ran?;
        let cache = rebuilt(engine, &entry, &source)?;
        let bytes = cache.encode().map_err(internal)?;
        if cache_key(&bytes).to_string() != entry.key {
            let message = format!(
                "replaying {} no longer reproduces cache {:?} (the simulation changed)",
                source.path, p.name
            );
            let again = format!("record it again with destruction.record (name: {})", p.name);
            return Err(invalid(message).at("/name").suggest([again]));
        }
        store(engine, &cache)?;
        Ok(CacheKeyResult {
            key: entry.key,
            ticks: cache.ticks,
        })
    }
}

/// Leaves a recorder for the next play session, armed at the cache's first tick.
fn arm_rebuild(
    engine: &mut Engine,
    p: &CacheRebuildParams,
    entry: &CacheEntry,
    source: &CacheReplay,
) -> Result<(), ApiError> {
    let spec = CacheSpec {
        checkpoint_every: entry.checkpoint_every,
        ..CacheSpec::default()
    };
    let recording = Recording {
        name: p.name.clone(),
        recipe: p.recipe.clone(),
        recorder: Recorder::new(spec, entry.rate_hz).map_err(internal)?,
        alive: BTreeSet::from([source.entity]),
        replay: Some(source.path.clone()),
        first: None,
        armed: Some((source.tick, entry.ticks)),
    };
    let pending = engine
        .state_mut::<PendingRebuild>()
        .ok_or_else(|| internal("destruction.rebuild needs the [destruction] module"))?;
    pending.0 = Some((source.entity, recording));
    Ok(())
}

/// The cache the replay's play session recorded, when it holds every tick.
fn rebuilt(
    engine: &mut Engine,
    entry: &CacheEntry,
    source: &CacheReplay,
) -> Result<Cache, ApiError> {
    let world = engine.play_world_mut()?;
    let mut all = recordings(world);
    let cache = all.0.remove(&source.entity).map(|r| r.recorder.finish());
    world.insert_resource(all);
    cache.filter(|c| c.ticks == entry.ticks).ok_or_else(|| {
        invalid(format!(
            "replaying {} didn't reach the cache's {} ticks",
            source.path, entry.ticks
        ))
    })
}

impl Method for DestructionExport {
    const NAME: &'static str = "destruction.export";
    const MUTATES: bool = true;
    type Params = CacheExportParams;
    type Result = CacheKeyResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: CacheExportParams,
    ) -> Result<CacheKeyResult, ApiError> {
        let file = engine.project_file(&p.path, EXPORT_EXTENSION)?;
        let (mut recipe, entry) = entry(engine, &p.recipe, &p.name)?;
        let bytes = cache_bytes(engine, &entry).ok_or_else(|| {
            invalid(format!("cache {:?} is missing from .concordia/ddc", p.name)).at("/name")
        })?;
        let ticks = Cache::decode(&bytes).map_err(internal)?.ticks;
        let io =
            |e: std::io::Error| ApiError::new(ApiErrorKind::SceneIo, format!("{}: {e}", p.path));
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir).map_err(io)?;
        }
        std::fs::write(&file, &bytes).map_err(io)?;
        let key = entry.key.clone();
        let exported = CacheEntry {
            file: Some(p.path.clone()),
            ..entry
        };
        recipe.caches.insert(p.name, exported);
        concordia_fracture::write_recipe(engine, ctx, "destruction.export", &p.recipe, &recipe)?;
        Ok(CacheKeyResult { key, ticks })
    }
}
