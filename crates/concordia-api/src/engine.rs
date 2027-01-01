//! The engine: registry, open scene (edit world + command log), play world, sessions.

use std::any::Any;
use std::collections::{BTreeSet, HashMap};
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use concordia_command::{Actor, CommandLog, JournalConfig};
use concordia_core::id::{DeterministicIdGen, IdError, IdSource, SessionId, SystemIdGen, TxnId};
use concordia_core::jobs::JobSystem;
use concordia_core::log::{LogConfig, LogRing};
use concordia_core::time::TickRate;
use concordia_evolve_api::PluginId;
use concordia_reflect::TypeRegistry;
use concordia_scene::{ReadOptions, SceneMeta};
use concordia_terra::{SimLoop, World};
use serde_json::Value;

use crate::error::{ApiError, ApiErrorKind};
use crate::method::{CallCtx, MethodRegistry};
use crate::methods::{WorldSel, world_of};
use crate::module::EngineModule;

/// Engine settings.
#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// Project root; scene paths are relative to it.
    pub project: PathBuf,
    /// The project's display name (`[project] name`); `project.info` falls back to the folder's.
    pub project_name: Option<String>,
    /// Job system threads.
    pub threads: NonZeroUsize,
    /// Seed for reproducible ids (tests and gates); `None` uses the clock.
    pub deterministic_ids: Option<u64>,
    /// Open transactions are aborted after this long.
    pub txn_timeout: Duration,
    /// Journal options.
    pub journal: JournalConfig,
    /// Where scene journals go (`None`: `<project>/.concordia/journal`); a player keeps them in
    /// its per-user folder, so its install folder stays read-only (M19 19.1b).
    pub journal_dir: Option<PathBuf>,
    /// Default simulation rate.
    pub sim_rate: TickRate,
    /// Seed for the play world's `SimRng`.
    pub sim_seed: u64,
    /// Log ring served by `log.tail` (a private ring if `None`).
    pub log_ring: Option<Arc<LogRing>>,
    /// Modules added after the core module, in order (ADR-0046).
    pub modules: Vec<Arc<dyn EngineModule>>,
    /// Plugin ids the project knows (`[plugins]` and `evolve.lock`): their unregistered
    /// components open as opaque (ADR-0142).
    pub known_plugins: BTreeSet<PluginId>,
}

impl EngineConfig {
    /// Defaults for a project at `project`.
    pub fn new(project: impl AsRef<Path>) -> Self {
        Self {
            project: project.as_ref().to_owned(),
            project_name: None,
            threads: std::thread::available_parallelism().unwrap_or(NonZeroUsize::MIN),
            deterministic_ids: None,
            txn_timeout: Duration::from_secs(120),
            journal: JournalConfig::default(),
            journal_dir: None,
            sim_rate: TickRate::HZ_60,
            sim_seed: 0,
            log_ring: None,
            modules: Vec::new(),
            known_plugins: BTreeSet::new(),
        }
    }
}

/// Id source chosen by configuration.
pub(crate) enum Ids {
    System(SystemIdGen),
    Deterministic(DeterministicIdGen),
}

impl IdSource for Ids {
    fn next_uuid(&mut self) -> Result<concordia_core::id::Uuid, IdError> {
        match self {
            Self::System(ids) => ids.next_uuid(),
            Self::Deterministic(ids) => ids.next_uuid(),
        }
    }
}

/// Per-session state.
#[derive(Debug, Clone, Default)]
pub(crate) struct Session {
    pub(crate) client: Option<String>,
    pub(crate) actor: Option<Actor>,
}

/// Which session holds the open transaction, and since when.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TxnHold {
    pub(crate) session: SessionId,
    pub(crate) txn: TxnId,
    pub(crate) since: Instant,
}

/// The open scene: its edit world and history.
/// One committed edit of a document: who, and the texts before and after (`None`: absent).
#[derive(Debug, Clone, PartialEq)]
pub struct DocumentEdit {
    /// Who made it.
    pub actor: concordia_command::Actor,
    /// The text before.
    pub before: Option<String>,
    /// The text after.
    pub after: Option<String>,
}

pub(crate) struct OpenScene {
    pub(crate) meta: SceneMeta,
    pub(crate) path: String,
    pub(crate) world: World,
    pub(crate) log: CommandLog,
    pub(crate) dirty: bool,
    pub(crate) hold: Option<TxnHold>,
}

/// The play world (a clone of the edit world; simulation never touches the edit world).
pub(crate) struct Play {
    pub(crate) world: World,
    pub(crate) sim: SimLoop,
    pub(crate) playing: bool,
    pub(crate) last: Instant,
    /// Module runtime state for this play session, dropped with it.
    pub(crate) states: Vec<Box<dyn Any + Send>>,
}

/// A project file's new text ([`Engine::write_texts`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextFile {
    /// Its project path.
    pub path: String,
    /// What the path ends in.
    pub extension: String,
    /// The whole text.
    pub text: String,
}

/// Owns all engine state; every call runs on one thread, so mutations are serialized.
pub struct Engine {
    pub(crate) config: EngineConfig,
    pub(crate) registry: TypeRegistry,
    pub(crate) modules: Vec<Arc<dyn EngineModule>>,
    pub(crate) methods: Arc<MethodRegistry>,
    pub(crate) states: Vec<Box<dyn Any + Send>>,
    pub(crate) ids: Ids,
    pub(crate) jobs: JobSystem,
    pub(crate) sessions: HashMap<SessionId, Session>,
    pub(crate) scene: Option<OpenScene>,
    pub(crate) play: Option<Play>,
    pub(crate) ring: Arc<LogRing>,
    pub(crate) events: crate::events::EventHub,
    /// Known plugins that are not loaded: their components read as opaque even when a type of
    /// that name is registered (types cannot be unregistered, ADR-0142).
    pub(crate) inactive_plugins: BTreeSet<PluginId>,
    /// The method-registry generation last seen on the `methods` topic (announced if wanted).
    pub(crate) methods_published: u64,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine")
            .field("project", &self.config.project)
            .field("sessions", &self.sessions.len())
            .field("scene", &self.scene.as_ref().map(|s| &s.path))
            .finish_non_exhaustive()
    }
}

impl Engine {
    /// Creates an engine with the core module followed by `config.modules`.
    pub fn new(config: EngineConfig) -> Result<Self, ApiError> {
        let modules = crate::module::with_core(&config.modules);
        require_unique_names(&modules)?;
        require_unique_layers(&modules)?;
        crate::resource::require_valid_resources(&modules)?;
        let registry = register_types(&modules)?;
        let methods = Arc::new(MethodRegistry::build(&modules)?);
        let states = modules.iter().filter_map(|m| m.engine_state()).collect();
        let jobs = JobSystem::new(config.threads).map_err(internal)?;
        let ids = match config.deterministic_ids {
            Some(seed) => Ids::Deterministic(DeterministicIdGen::new(seed)),
            None => Ids::System(SystemIdGen),
        };
        let ring = config
            .log_ring
            .clone()
            .unwrap_or_else(|| Arc::new(LogRing::new(LogConfig::DEFAULT_RING_CAPACITY)));
        let mut engine = Self {
            config,
            registry,
            modules,
            methods,
            states,
            ids,
            jobs,
            sessions: HashMap::new(),
            scene: None,
            play: None,
            ring,
            events: crate::events::EventHub::default(),
            inactive_plugins: BTreeSet::new(),
            methods_published: 0,
        };
        for module in engine.modules.clone() {
            module.started(&mut engine);
        }
        // `methods_published` catches up at the first poll, before any session can subscribe.
        Ok(engine)
    }

    /// Every module's load failures, in module order (e.g. a script module that didn't load).
    pub fn load_errors(&self) -> Vec<String> {
        self.modules.iter().flat_map(|m| m.load_errors()).collect()
    }

    /// Every module's debug layers, sorted.
    pub fn debug_layers(&self) -> Vec<&'static str> {
        let mut layers: Vec<&'static str> =
            self.modules.iter().flat_map(|m| m.debug_layers()).collect();
        layers.sort_unstable();
        layers
    }

    /// `layer`'s geometry in `world` from the module that draws it (`None`: unknown or empty).
    pub fn debug_geometry(&self, layer: &str, world: WorldSel) -> Option<crate::DebugGeometry> {
        let module = self
            .modules
            .iter()
            .find(|m| m.debug_layers().contains(&layer))?;
        module.debug_geometry(self, world, layer)
    }

    /// Every module's in-game UI for `world`, in module order (empty when none draws).
    pub fn ui_draw(&mut self, world: WorldSel, frame: &crate::UiFrame) -> crate::UiDrawList {
        let modules = self.modules.clone();
        let mut list = crate::UiDrawList::default();
        for module in modules {
            if let Some(part) = module.ui_draw(self, world, frame) {
                list.append(part);
            }
        }
        list
    }

    /// The type registry.
    pub fn registry(&self) -> &TypeRegistry {
        &self.registry
    }

    /// How this engine reads scenes and prefabs: with the project's known plugin ids.
    pub fn scene_read_options(&self) -> ReadOptions {
        ReadOptions::new(self.config.known_plugins.iter().cloned())
            .with_inactive(self.inactive_plugins.iter().cloned())
    }

    /// Marks the known plugins that are not loaded now: the next `scene.open` keeps their
    /// components opaque even if their types are still registered (a plugin disabled live).
    /// The open scene's opaque values of the other (loaded) plugins become typed at once.
    pub fn set_inactive_plugins(&mut self, plugins: impl IntoIterator<Item = PluginId>) {
        self.inactive_plugins = plugins.into_iter().collect();
        self.rehydrate_opaque();
    }

    /// Makes the edit world's opaque values of loaded plugins typed (ADR-0142); a value that
    /// doesn't fit its type stays opaque and read-only, and is logged.
    fn rehydrate_opaque(&mut self) {
        let options = self.scene_read_options();
        let Some(scene) = self.scene.as_mut() else {
            return;
        };
        for e in concordia_scene::rehydrate_opaque(&mut scene.world, &self.registry, &options) {
            tracing::warn!(target: "concordia::plugin", error = %e, "an opaque value stays opaque");
        }
    }

    /// The plugin ids the project knows (`[plugins]` and `evolve.lock`).
    pub fn known_plugins(&self) -> &BTreeSet<PluginId> {
        &self.config.known_plugins
    }

    /// Every method this engine serves (core and modules), sorted by name.
    pub fn methods(&self) -> &Arc<MethodRegistry> {
        &self.methods
    }

    /// The edit or play world (`NotPlaying` if there is no play world).
    pub fn world(&self, which: WorldSel) -> Result<&World, ApiError> {
        world_of(self, Some(which))
    }

    /// The play world for writing (e.g. injected input), created paused from the edit world if there is none.
    pub fn play_world_mut(&mut self) -> Result<&mut World, ApiError> {
        crate::methods::sim::ensure_play(self, None).map(|play| &mut play.world)
    }

    /// A module's engine-lifetime state of type `T`, if any.
    pub fn state<T: Any>(&self) -> Option<&T> {
        self.states.iter().find_map(|s| s.downcast_ref::<T>())
    }

    /// A module's engine-lifetime state of type `T`, mutable.
    pub fn state_mut<T: Any>(&mut self) -> Option<&mut T> {
        self.states.iter_mut().find_map(|s| s.downcast_mut::<T>())
    }

    /// Keeps `value` as engine-lifetime state, replacing any earlier state of its type.
    pub fn insert_state<T: Any + Send>(&mut self, value: T) {
        match self.state_mut::<T>() {
            Some(state) => *state = value,
            None => self.states.push(Box::new(value)),
        }
    }

    /// The type registry and a module's engine-lifetime state of type `T`, borrowed together.
    pub fn registry_and_state_mut<T: Any>(&mut self) -> (&TypeRegistry, Option<&mut T>) {
        let state = self.states.iter_mut().find_map(|s| s.downcast_mut::<T>());
        (&self.registry, state)
    }

    /// A module's engine-lifetime state of type `T` and the play world (if any), borrowed
    /// together (e.g. the asset database and the play world's transient assets).
    pub fn state_and_play_mut<T: Any>(&mut self) -> (Option<&mut T>, Option<&mut World>) {
        let state = self.states.iter_mut().find_map(|s| s.downcast_mut::<T>());
        (state, self.play.as_mut().map(|p| &mut p.world))
    }

    /// Runs the play schedule as `role` from its next tick (a network session started or
    /// stopped); nothing without a play world. A role it can't be planned for changes nothing.
    pub fn set_play_net_role(&mut self, role: concordia_terra::NetRunRole) -> Result<(), ApiError> {
        let Some(play) = self.play.as_mut() else {
            return Ok(());
        };
        play.sim
            .set_net_role(&mut play.world, role)
            .map_err(|e| ApiError::new(crate::ApiErrorKind::InvalidParams, e.to_string()))
    }

    /// The state of type `T` a module created for the current play session, if any.
    pub fn play_state<T: Any>(&self) -> Option<&T> {
        self.play
            .as_ref()?
            .states
            .iter()
            .find_map(|s| s.downcast_ref::<T>())
    }

    /// The engine's id source (deterministic when configured), for ids a module's edits introduce.
    pub fn ids_mut(&mut self) -> &mut impl IdSource {
        &mut self.ids
    }

    /// Applies `ops` for the caller as one undo step labelled `label`, or inside the caller's
    /// open transaction. On failure nothing is applied (and an open transaction is rolled back).
    pub fn apply_edits(
        &mut self,
        ctx: &CallCtx,
        label: &str,
        ops: Vec<concordia_command::EditOp>,
    ) -> Result<(), ApiError> {
        crate::methods::edit_all(self, ctx, label, ops, None)
    }

    /// Applies `ops` as one transaction attributed to `actor` (not a session), e.g. a script
    /// module's own migration. Refused while any transaction is held; `None` if `ops` is empty.
    pub fn commit_edits_as(
        &mut self,
        actor: concordia_command::Actor,
        label: &str,
        ops: Vec<concordia_command::EditOp>,
    ) -> Result<Option<concordia_core::id::TxnId>, ApiError> {
        crate::methods::commit_as(self, actor, label, ops)
    }

    /// Applies `ops` for a method call: inside the caller's open transaction, or as one new
    /// transaction by its actor and session (one undo step), as the built-in edits do.
    pub fn commit_edits(
        &mut self,
        ctx: &crate::CallCtx,
        label: &str,
        ops: Vec<concordia_command::EditOp>,
    ) -> Result<(), ApiError> {
        crate::methods::edit_all(self, ctx, label, ops, None)
    }

    /// The text of project file `path` (ending in `extension`), or `None` when it doesn't exist.
    pub fn read_text(&self, path: &str, extension: &str) -> Result<Option<String>, ApiError> {
        let file = self.project_file(path, extension)?;
        match std::fs::read_to_string(&file) {
            Ok(text) => Ok(Some(text)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(ApiError::new(
                crate::ApiErrorKind::SceneIo,
                format!("{path}: {e}"),
            )),
        }
    }

    /// Writes `text` to project file `path` (ending in `extension`) as one undoable edit by
    /// `ctx`'s actor, labelled `label`; `false` (no edit) when the file already holds it.
    pub fn write_text(
        &mut self,
        ctx: &crate::CallCtx,
        label: &str,
        path: &str,
        extension: &str,
        text: &str,
    ) -> Result<bool, ApiError> {
        let file = TextFile {
            path: path.to_owned(),
            extension: extension.to_owned(),
            text: text.to_owned(),
        };
        self.write_texts(ctx, label, &[file])
    }

    /// Writes several project files as one undoable edit, as [`Engine::write_text`] does one:
    /// all or none. `false` when they all hold their text already.
    pub fn write_texts(
        &mut self,
        ctx: &crate::CallCtx,
        label: &str,
        files: &[TextFile],
    ) -> Result<bool, ApiError> {
        let mut ops = Vec::new();
        for file in files {
            let before = self.read_text(&file.path, &file.extension)?;
            if before.as_deref() != Some(&file.text) {
                ops.push(concordia_command::EditOp::Document {
                    path: file.path.clone(),
                    before,
                    after: Some(file.text.clone()),
                });
            }
        }
        if ops.is_empty() {
            return Ok(false);
        }
        let committed = self.commit_edits(ctx, label, ops);
        self.notify_documents();
        committed.map(|()| true)
    }

    /// Tells every module which documents the command log changed since the last call (an
    /// edit, undo, redo or abort), so imports and reloads follow every change the same way.
    pub(crate) fn notify_documents(&mut self) {
        let Some(changes) = self
            .scene
            .as_mut()
            .map(|scene| scene.log.take_changed_documents())
            .filter(|changes| !changes.is_empty())
        else {
            return;
        };
        for module in self.modules.clone() {
            module.documents_changed(self, &changes);
        }
    }

    /// The open scene's committed (not undone) edits of document `path`, oldest first: who made
    /// each and the texts before and after (M4 4.11: attribution in the graph panel).
    pub fn document_history(&self, path: &str) -> Vec<DocumentEdit> {
        let Some(scene) = self.scene.as_ref() else {
            return Vec::new();
        };
        scene
            .log
            .done()
            .iter()
            .flat_map(|txn| {
                txn.ops.iter().filter_map(move |applied| match &applied.op {
                    concordia_command::EditOp::Document {
                        path: p,
                        before,
                        after,
                    } if p == path => Some(DocumentEdit {
                        actor: txn.actor_of(applied).clone(),
                        before: before.clone(),
                        after: after.clone(),
                    }),
                    _ => None,
                })
            })
            .collect()
    }

    /// Undoes `txn`, which must be the latest commit, attributed to `actor`.
    pub fn undo_as(
        &mut self,
        actor: concordia_command::Actor,
        txn: concordia_core::id::TxnId,
    ) -> Result<(), ApiError> {
        crate::methods::undo_as(self, actor, txn)
    }

    /// The type registry and the play world (if any), borrowed together.
    pub fn registry_and_play_mut(&mut self) -> (&mut TypeRegistry, Option<&mut World>) {
        (&mut self.registry, self.play.as_mut().map(|p| &mut p.world))
    }

    /// The project's template catalog: module built-ins plus `templates/**/*.template.ron`.
    pub fn template_catalog(&self) -> Result<concordia_terra_sim::TemplateCatalog, ApiError> {
        crate::templates::catalog(self)
    }

    /// [`Engine::compiled_templates`] as the resource play systems spawn from (empty, with a
    /// warning, when they can't be read).
    pub fn template_library(&self) -> concordia_terra_sim::TemplateLibrary {
        let templates = self.compiled_templates().unwrap_or_else(|e| {
            tracing::warn!(target: "concordia::api", error = %e.message, "the project's templates can't be read");
            std::collections::BTreeMap::new()
        });
        concordia_terra_sim::TemplateLibrary(Arc::new(templates))
    }

    /// The project's templates, compiled against the registry, by name; ones that don't compile
    /// are skipped (`entity.templates` reports their problems).
    pub fn compiled_templates(
        &self,
    ) -> Result<
        std::collections::BTreeMap<String, Arc<concordia_terra_sim::CompiledTemplate>>,
        ApiError,
    > {
        Ok(self
            .template_catalog()?
            .iter()
            .filter_map(|t| {
                let compiled = t.compile(self.registry()).ok()?;
                Some((t.name.clone(), Arc::new(compiled)))
            })
            .collect())
    }

    /// The play-world RNG seed (`[sim] seed`).
    pub fn sim_seed(&self) -> u64 {
        self.config.sim_seed
    }

    /// The file play is being recorded to, if it is (ADR-0304).
    pub fn recording(&self) -> Option<String> {
        self.modules.iter().find_map(|m| m.recording(self))
    }

    /// Saves the recording being made, starts play again from the scene and records that under a
    /// new name. Play that ran goes on running.
    pub fn record_again(&mut self, ctx: &CallCtx) -> Result<crate::RecordedAgain, ApiError> {
        let modules = self.modules.clone();
        let recorder = modules.iter().find(|m| m.recording(self).is_some());
        let recorder = recorder.ok_or_else(|| ApiError::from_kind(ApiErrorKind::NotPlaying))?;
        let playing = self.play.as_ref().is_some_and(|play| play.playing);
        let made = recorder.record_again(self, ctx)?;
        if let Some(play) = &mut self.play {
            play.playing = playing;
            play.last = ctx.now;
        }
        Ok(made)
    }

    /// Every module's [`Fingerprint`]s, in module order (2.8).
    pub fn fingerprints(&self) -> Vec<crate::Fingerprint> {
        self.modules.iter().flat_map(|m| m.fingerprints()).collect()
    }

    /// Discards any play world and starts a fresh, paused one from the edit world at tick 0
    /// (at `rate`, or the configured rate).
    pub fn restart_play(
        &mut self,
        rate: Option<concordia_core::time::TickRate>,
    ) -> Result<&mut World, ApiError> {
        self.end_play();
        crate::methods::sim::ensure_play(self, rate).map(|play| &mut play.world)
    }

    /// Discards the play world, if any, after every module's [`EngineModule::stop_play`].
    pub(crate) fn end_play(&mut self) {
        let Some(mut play) = self.play.take() else {
            return;
        };
        self.tear_down(&mut play.world);
    }

    /// Ends play in a discarded play world (M21 21.111, ADR-0546; Unreal's `AActor::EndPlay`
    /// then `UWorld::CleanupWorld`): every module's [`EngineModule::end_play`], then every
    /// module's [`EngineModule::stop_play`].
    pub(crate) fn tear_down(&mut self, world: &mut World) {
        for module in self.modules.clone() {
            module.end_play(self, world);
        }
        for module in self.modules.clone() {
            module.stop_play(self, world);
        }
    }

    /// Advances the play world (created paused if needed) by `ticks`, runs every module's
    /// [`EngineModule::after_sim`] hook, and returns the hash the ticks ended on.
    pub fn step_play(&mut self, ticks: u32) -> Result<concordia_terra::WorldHash, ApiError> {
        crate::methods::sim::ensure_play(self, None)?;
        for _ in 0..ticks {
            self.step_one(None)?;
        }
        self.finish_steps(ticks)
    }

    /// [`Engine::step_play`] without hashing the world, as a running game advances: for measuring.
    pub fn run_play(&mut self, ticks: u32) -> Result<(), ApiError> {
        crate::methods::sim::ensure_play(self, None)?;
        for _ in 0..ticks {
            self.step_one(None)?;
        }
        if ticks > 0 {
            self.after_sim();
        }
        Ok(())
    }

    /// One tick: the level changes due first (M21 21.35), then the schedule, observed when
    /// `observe` is given.
    fn step_one(&mut self, observe: Option<concordia_terra::Observer<'_>>) -> Result<(), ApiError> {
        self.apply_level_changes();
        let Engine { play, jobs, .. } = self;
        let play = play
            .as_mut()
            .ok_or_else(|| ApiError::from_kind(ApiErrorKind::NotPlaying))?;
        match observe {
            Some(observe) => play.sim.step_observed(&mut play.world, jobs, observe),
            None => play.sim.step(&mut play.world, jobs, 1),
        }
        Ok(())
    }

    /// The play world's hash after `ticks` stepped ticks, then the modules' `after_sim` hooks
    /// (so script asset commands apply on every stepping path, ADR-0440).
    fn finish_steps(&mut self, ticks: u32) -> Result<concordia_terra::WorldHash, ApiError> {
        let play = self
            .play
            .as_ref()
            .ok_or_else(|| ApiError::from_kind(ApiErrorKind::NotPlaying))?;
        let hash = play.world.state_hash().map_err(internal)?;
        if ticks > 0 {
            self.after_sim();
        }
        Ok(hash)
    }

    /// Advances the play world one tick, calling `observe` after each wave of systems and each
    /// phase's command flush (diagnostics), runs the `after_sim` hooks and returns its hash.
    pub fn step_play_observed(
        &mut self,
        observe: &mut dyn FnMut(&str, &World),
    ) -> Result<concordia_terra::WorldHash, ApiError> {
        crate::methods::sim::ensure_play(self, None)?;
        self.step_one(Some(observe))?;
        self.finish_steps(1)
    }

    /// The open scene's project-relative path.
    pub fn scene_path(&self) -> Option<&str> {
        self.scene.as_ref().map(|s| s.path.as_str())
    }

    /// Job system threads.
    pub fn threads(&self) -> std::num::NonZeroUsize {
        self.jobs.threads()
    }

    /// The job system (M21 21.111: for a module running processors outside a tick).
    pub fn jobs(&self) -> &JobSystem {
        &self.jobs
    }

    /// The configured tick rate (`[sim] rate_hz`).
    pub fn sim_rate(&self) -> concordia_core::time::TickRate {
        self.config.sim_rate
    }

    /// Resolves a project-relative path ending in `extension`, refusing anything that escapes
    /// the project (`InvalidParams` at `/path`).
    pub fn project_file(&self, path: &str, extension: &str) -> Result<PathBuf, ApiError> {
        let relative = Path::new(path);
        let inside = relative
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)));
        if !inside || !path.ends_with(extension) || path.len() == extension.len() {
            return Err(ApiError::new(
                ApiErrorKind::InvalidParams,
                format!("{path:?} must be a project-relative path ending in {extension}, without .. or a leading /"),
            )
            .at("/path"));
        }
        Ok(self.config.project.join(relative))
    }

    /// The project root.
    pub fn project(&self) -> &Path {
        &self.config.project
    }

    /// Starts a session (one per connection).
    pub fn open_session(&mut self) -> SessionId {
        let id = self
            .ids
            .next_id()
            .unwrap_or_else(|_| SystemIdGen.next_id().expect("system ids never fail"));
        self.sessions.insert(id, Session::default());
        id
    }

    /// Ends a session, aborting any transaction it holds.
    pub fn close_session(&mut self, session: SessionId) {
        self.sessions.remove(&session);
        self.events.remove(session);
        self.abort_held(
            |hold| hold.session == session,
            "session_closed",
            Instant::now(),
        );
        self.notify_documents();
    }

    /// Calls `method` for `session`.
    pub fn call(
        &mut self,
        session: SessionId,
        method: &str,
        params: Value,
    ) -> Result<Value, ApiError> {
        self.poll(Instant::now());
        let before = crate::events::Marker::of(self, method);
        let result = crate::method::dispatch(self, session, method, params)
            .map_err(|e| crate::load_errors::explain(self, e));
        self.notify_documents();
        if let Ok(value) = &result {
            crate::events::publish_after(self, method, &before, value);
        }
        crate::events::publish_methods(self);
        result
    }

    /// Sends an `events.event` on `topic` to subscribed sessions (module methods use it, e.g. Studio).
    pub fn publish_event(&mut self, topic: crate::events::Topic, params: serde_json::Value) {
        if self.events.wants(topic) {
            self.events.publish(topic, params);
        }
    }

    /// Lets `session` receive pushed events (transports that can push call this once per session).
    pub fn set_event_sink(&mut self, session: SessionId, sink: crate::events::EventSink) {
        self.events.set_sink(session, sink);
    }

    /// Housekeeping: expires transactions, advances a playing simulation, then polls modules.
    pub fn poll(&mut self, now: Instant) {
        let timeout = self.config.txn_timeout;
        self.abort_held(
            |hold| now.duration_since(hold.since) >= timeout,
            "timeout",
            now,
        );
        self.notify_documents();
        let mut advanced = false;
        if let Some(play) = self.play.as_mut().filter(|p| p.playing) {
            let real = now.saturating_duration_since(play.last);
            play.last = now;
            let due = play.sim.take_due(real).steps;
            for _ in 0..due {
                if let Err(e) = self.step_one(None) {
                    tracing::error!(error = %e.message, "the play world stopped mid-advance");
                    break;
                }
            }
            advanced = due > 0;
        }
        if advanced {
            self.after_sim();
        }
        for module in self.modules.clone() {
            module.poll(self);
        }
        crate::events::publish_methods(self);
    }

    /// Runs every module's [`EngineModule::after_sim`] hook (after a real-time advance or a
    /// `sim.step`).
    pub(crate) fn after_sim(&mut self) {
        for module in self.modules.clone() {
            module.after_sim(self);
        }
    }

    /// How long the engine thread may sleep before `poll` has work.
    pub(crate) fn idle_timeout(&self) -> Option<Duration> {
        let polls = self.modules.iter().filter_map(|m| m.poll_interval()).min();
        match (self.work_timeout(), polls) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// When the simulation or a held transaction next needs the engine thread.
    fn work_timeout(&self) -> Option<Duration> {
        if let Some(play) = self.play.as_ref().filter(|p| p.playing) {
            // Wake exactly when the next tick is due: one tick per wake, no judder.
            return Some(
                play.sim
                    .until_next_step()
                    .saturating_sub(play.last.elapsed()),
            );
        }
        let hold = self.scene.as_ref()?.hold?;
        Some(self.config.txn_timeout.saturating_sub(hold.since.elapsed()))
    }

    /// Aborts the held transaction `matches` selects; a refused abort is held again from `now`.
    fn abort_held(&mut self, matches: impl Fn(&TxnHold) -> bool, reason: &str, now: Instant) {
        let Some(scene) = self.scene.as_mut() else {
            return;
        };
        let Some(hold) = scene.hold.filter(&matches) else {
            return;
        };
        scene.hold = None;
        if let Err(e) = scene
            .log
            .abort(&mut scene.world, &mut self.registry, reason)
        {
            tracing::error!(error = %e, reason, "failed to abort transaction");
            if scene.log.open_txn().is_some() {
                // Refused whole (a file changed outside the engine): try again a timeout later.
                scene.hold = Some(TxnHold { since: now, ..hold });
            }
        }
    }

    pub(crate) fn scene(&self) -> Result<&OpenScene, ApiError> {
        self.scene
            .as_ref()
            .ok_or_else(|| ApiError::from_kind(ApiErrorKind::NoSceneOpen))
    }

    pub(crate) fn scene_mut(&mut self) -> Result<&mut OpenScene, ApiError> {
        self.scene
            .as_mut()
            .ok_or_else(|| ApiError::from_kind(ApiErrorKind::NoSceneOpen))
    }
}

fn require_unique_names(modules: &[Arc<dyn EngineModule>]) -> Result<(), ApiError> {
    let mut seen = BTreeSet::new();
    match modules.iter().find(|m| !seen.insert(m.name())) {
        Some(m) => Err(internal(format!("module {} is added twice", m.name()))),
        None => Ok(()),
    }
}

fn require_unique_layers(modules: &[Arc<dyn EngineModule>]) -> Result<(), ApiError> {
    let mut seen = BTreeSet::new();
    for module in modules {
        if let Some(layer) = module.debug_layers().into_iter().find(|l| !seen.insert(*l)) {
            return Err(internal(format!(
                "debug layer {layer} is drawn by two modules (the second is {})",
                module.name()
            )));
        }
    }
    Ok(())
}

fn register_types(modules: &[Arc<dyn EngineModule>]) -> Result<TypeRegistry, ApiError> {
    let mut registry = TypeRegistry::new();
    for module in modules {
        module
            .register_types(&mut registry)
            .map_err(|e| internal(format!("module {}: {e}", module.name())))?;
    }
    Ok(registry)
}

/// Wraps an unexpected failure.
pub(crate) fn internal(e: impl std::fmt::Display) -> ApiError {
    ApiError::new(ApiErrorKind::Internal, e.to_string())
}
