//! The `scripts` engine module.

use std::any::Any;

use concordia_api::{
    ApiError, ApiErrorKind, Engine, EngineModule, Fingerprint, LevelChange, MethodInfo, PlaySetup,
};
use concordia_command::DocumentChange;
use concordia_reflect::{RegistryError, TypeRegistry};
use concordia_script::{
    HostConfig, ScriptHost, TestBackend, carry_subsystems, run_end_play, schedule_hosts,
    spawn_subsystems,
};
use concordia_script_guest::Module;
use concordia_terra::World;

use crate::config::ScriptsConfig;
use crate::packaged::PackagedScripts;
use crate::state::{Handle, Loaded, ScriptsState};

/// The system that logs what scripts reported during a tick. It is exclusive, so it runs on the
/// engine thread after every script processor, and emits in a fixed order.
const EMIT_LOGS: &str = "scripts.emit_logs";

/// Loads a project's gameplay modules, runs their processors in play and serves
/// `script.reload`.
pub struct ScriptsModule {
    handle: Handle,
}

impl std::fmt::Debug for ScriptsModule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ScriptsModule")
            .field("modules", &self.handle.lock().sources())
            .finish()
    }
}

impl ScriptsModule {
    /// A module loading `config`'s files.
    pub fn new(config: ScriptsConfig) -> Self {
        Self {
            handle: Handle::new(config, TestBackend::new()),
        }
    }

    /// Also runs module `M`, linked into the engine (the static path).
    #[must_use]
    pub fn link<M: Module>(self) -> Self {
        {
            let mut scripts = self.handle.lock();
            scripts.linked = std::mem::take(&mut scripts.linked).link::<M>();
            scripts.linked_names.push(M::describe().name);
        }
        self
    }
}

impl ScriptsModule {
    /// Runs the package's code for the configured WASM and native modules, in their configured
    /// order: no module file is read, compiled or loaded as a library (M19 19.5).
    #[must_use]
    pub fn with_packaged(self, packaged: PackagedScripts) -> Self {
        self.handle.lock().packaged = Some(packaged);
        self
    }
}

impl EngineModule for ScriptsModule {
    fn name(&self) -> &'static str {
        "scripts"
    }

    /// Finishes a Build & Reload whose build is done (ADR-0384).
    fn poll(&self, engine: &mut Engine) {
        crate::build_api::finish_build(engine);
    }

    /// An idle engine checks a running build often, so its result arrives without other traffic.
    fn poll_interval(&self) -> Option<std::time::Duration> {
        self.handle
            .lock()
            .build
            .as_ref()
            .map(|_| std::time::Duration::from_millis(200))
    }

    /// A graph file changed by an edit, undo, redo or abort reloads its module.
    fn documents_changed(&self, engine: &mut Engine, changes: &[DocumentChange]) {
        for change in changes {
            crate::graph_api::graph_document_changed(engine, &change.path, &change.actor);
        }
    }

    /// Loads every module and registers its types; a module that fails is logged and skipped
    /// (`script.reload` reports it), so a broken script never stops the editor from opening.
    fn register_types(&self, registry: &mut TypeRegistry) -> Result<(), RegistryError> {
        let mut scripts = self.handle.lock();
        let config = HostConfig {
            session_seed: scripts.config.session_seed,
        };
        for source in scripts.sources() {
            let loaded = scripts.load(&source, registry).and_then(|build| {
                let host =
                    ScriptHost::load(build.module, registry, config).map_err(|e| e.to_string())?;
                Ok((host, build.hash, build.graph))
            });
            match loaded {
                Ok((host, hash, graph)) => {
                    scripts.adopt(host.desc().name, graph);
                    scripts.loaded.push(Loaded { source, host, hash });
                }
                Err(reason) => {
                    tracing::error!(target: "concordia::script", %reason, "script module failed to load");
                    scripts.failed.push((source, reason));
                }
            }
        }
        Ok(())
    }

    /// Each module that failed to load (or reload), with its file and why.
    fn load_errors(&self) -> Vec<String> {
        self.handle
            .lock()
            .failed
            .iter()
            .map(|(source, reason)| {
                format!("script module {} failed to load: {reason}", source.label())
            })
            .collect()
    }

    fn methods(&self) -> Vec<MethodInfo> {
        use crate::graph_api::{
            GraphApply, GraphCheck, GraphCompile, GraphListNodes, GraphRead, GraphTrace,
        };
        vec![
            MethodInfo::of::<crate::reload::ScriptReload>(),
            MethodInfo::of::<crate::signal_api::ScriptSignal>(),
            MethodInfo::of::<crate::level_api::LevelOpen>(),
            MethodInfo::of::<crate::build_api::ScriptBuild>(),
            MethodInfo::of::<crate::build_api::ScriptModules>(),
            MethodInfo::of::<GraphListNodes>(),
            MethodInfo::of::<GraphRead>(),
            MethodInfo::of::<GraphCheck>(),
            MethodInfo::of::<GraphCompile>(),
            MethodInfo::of::<GraphApply>(),
            MethodInfo::of::<GraphTrace>(),
        ]
    }

    /// Each loaded module's build, by content hash (ADR-0072).
    fn fingerprints(&self) -> Vec<Fingerprint> {
        self.handle
            .lock()
            .loaded
            .iter()
            .map(|loaded| Fingerprint {
                module: "scripts".into(),
                name: loaded.host.desc().name,
                kind: loaded.source.backend().into(),
                hash: loaded.hash.clone(),
            })
            .collect()
    }

    fn engine_state(&self) -> Option<Box<dyn Any + Send>> {
        Some(Box::new(ScriptsState(self.handle.clone())))
    }

    /// Game-instance subsystems, applied user settings and the wall-clock start (M21 21.37)
    /// outlive a level (M21 21.35): world
    /// subsystems keep the new level's value.
    fn carry_level(
        &self,
        engine: &mut Engine,
        change: &mut LevelChange<'_>,
    ) -> Result<(), ApiError> {
        change.carry::<concordia_script::protocol::AppliedSettings>();
        change.carry::<concordia_script::protocol::WallClock>();
        change.carry::<concordia_script::protocol::report::MachineFacts>();
        change.carry::<concordia_script::protocol::report::MachineGpu>();
        carry_subsystems(change.from, change.to, engine.registry())
            .map(|_| ())
            .map_err(|e| ApiError::new(ApiErrorKind::ScriptFailed, e.to_string()))
    }

    /// Runs the modules' `EndPlay` processors once (M21 21.111, ADR-0546; Unreal's
    /// `AActor::EndPlay`), so their releases apply before the assets module's leak report. A
    /// failure is logged; play ends regardless.
    fn end_play(&self, engine: &mut Engine, world: &mut World) {
        let hosts: Vec<ScriptHost> = {
            let scripts = self.handle.lock();
            scripts.loaded.iter().map(|l| l.host.clone()).collect()
        };
        if hosts.is_empty() {
            return;
        }
        let templates = match engine.compiled_templates() {
            Ok(t) => t,
            Err(e) => {
                tracing::error!(target: "concordia::script", error = %e.message, "end-play processors not run: templates");
                return;
            }
        };
        if let Err(e) = run_end_play(&hosts, engine.registry(), &templates, world, engine.jobs()) {
            tracing::error!(target: "concordia::script", error = %e, "end-play processors not run");
        }
    }

    /// Every subsystem's entity (M21 21.32), then every module's processors, in load order;
    /// faulted processors get a fresh start.
    fn start_play_in(&self, engine: &mut Engine, world: &mut World) -> Result<PlaySetup, ApiError> {
        spawn_subsystems(world, engine.registry())
            .map_err(|e| ApiError::new(ApiErrorKind::ScriptFailed, e.to_string()))?;
        let scripts = self.handle.lock();
        let mut setup = PlaySetup::default();
        if scripts.loaded.is_empty() {
            return Ok(setup);
        }
        let templates = engine.compiled_templates()?;
        crate::wall_clock::schedule(&mut setup.schedule);
        let hosts: Vec<ScriptHost> = scripts.loaded.iter().map(|l| l.host.clone()).collect();
        schedule_hosts(
            &hosts,
            engine.registry(),
            &templates,
            &mut setup.schedule,
            EMIT_LOGS,
        )
        .map_err(|e| ApiError::new(ApiErrorKind::ScriptFailed, e.to_string()))?;
        Ok(setup)
    }
}
