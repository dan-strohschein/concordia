//! Plugins in the engine (M6 6.5b, ADR-0143): [`PluginsModule`] loads the enabled `[plugins]`
//! through a [`PluginHost`] per module kind, serves `plugin.*`, and follows `concordia.toml` edits
//! (enable, disable, undo, redo) live.

mod check;
mod extend;
mod host;
mod methods;
mod native;
mod process;
mod state;

use std::path::Path;
use std::sync::{Arc, Mutex};

use concordia_api::{ApiError, ApiErrorKind, EngineModule, MethodInfo, PlaySetup};
use concordia_command::DocumentChange;
use concordia_script::{ScriptHost, run_end_play, schedule_hosts};

use crate::FirstParty;

pub use check::{TOOL_TOKEN_BUDGET, tool_tokens};
pub use host::{LoadedPlugin, PluginCalls, PluginHost, PluginSpec, ReloadCtx};
pub use methods::{
    MissingPlugin, PluginCheckMethod, PluginCheckParams, PluginCheckResult, PluginDisable,
    PluginEnable, PluginList, PluginListParams, PluginListResult, PluginProblem, PluginReload,
    PluginReloadParams, PluginReloadResult, PluginStatus, PluginToggleParams, PluginToggleResult,
};
pub use process::ProcessHost;

use state::{PROJECT_FILE, Plugins, PluginsHandle};

/// The system that logs what plugin systems reported during a tick (exclusive, after them).
const EMIT_LOGS: &str = "plugins.emit_logs";

/// The `[plugins]` engine module: present only when `concordia.toml` has `[plugins]`.
pub struct PluginsModule {
    handle: PluginsHandle,
}

impl std::fmt::Debug for PluginsModule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let plugins = self.handle.lock();
        f.debug_struct("PluginsModule")
            .field("root", &plugins.root)
            .field("hosts", &plugins.hosts)
            .finish_non_exhaustive()
    }
}

impl PluginsModule {
    /// The module for the project at `root`, with no hosts yet.
    pub fn new(root: &Path) -> Self {
        Self {
            handle: PluginsHandle(Arc::new(Mutex::new(Plugins {
                root: root.to_owned(),
                hosts: Vec::new(),
                loaded: std::collections::BTreeMap::new(),
                failed: std::collections::BTreeMap::new(),
                deferred: false,
                first_party: FirstParty::default(),
            }))),
        }
    }

    /// Adds the host for its module kind (a later host for the same kind is not consulted).
    #[must_use]
    pub fn with_host(self, host: Arc<dyn PluginHost>) -> Self {
        self.handle.lock().hosts.push(host);
        self
    }

    /// Accepts engine approvals for `first_party`'s plugins at their pinned hashes (6.7a) in
    /// `plugin.list` and `plugin.check`.
    #[must_use]
    pub fn with_first_party(self, first_party: FirstParty) -> Self {
        self.handle.lock().first_party = first_party;
        self
    }
}

impl EngineModule for PluginsModule {
    fn name(&self) -> &'static str {
        "plugins"
    }

    fn methods(&self) -> Vec<MethodInfo> {
        methods::all()
    }

    fn engine_state(&self) -> Option<Box<dyn std::any::Any + Send>> {
        Some(Box::new(self.handle.clone()))
    }

    /// Loads every enabled plugin; one that fails is logged and listed, never fatal.
    fn started(&self, engine: &mut concordia_api::Engine) {
        reconcile(&self.handle, engine);
    }

    /// Unloads the plugins a reconcile kept during play, once the play world is gone.
    fn poll(&self, engine: &mut concordia_api::Engine) {
        let deferred = self.handle.lock().deferred;
        if deferred && engine.world(concordia_api::WorldSel::play).is_err() {
            reconcile(&self.handle, engine);
        }
    }

    /// Every loaded plugin's systems, in id order; faulted ones get a fresh start.
    fn start_play_in(
        &self,
        engine: &mut concordia_api::Engine,
        _world: &mut concordia_terra::World,
    ) -> Result<PlaySetup, ApiError> {
        let mut setup = PlaySetup::default();
        let hosts = self.script_hosts();
        if hosts.is_empty() {
            return Ok(setup);
        }
        let templates = engine.compiled_templates()?;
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

    /// Runs the plugins' `EndPlay` processors once as play ends (M21 21.111), as the scripts
    /// module does; a failure is logged.
    fn end_play(&self, engine: &mut concordia_api::Engine, world: &mut concordia_terra::World) {
        let hosts = self.script_hosts();
        if hosts.is_empty() {
            return;
        }
        let run = engine
            .compiled_templates()
            .map_err(|e| e.message)
            .and_then(|t| {
                run_end_play(&hosts, engine.registry(), &t, world, engine.jobs())
                    .map_err(|e| e.to_string())
            });
        if let Err(error) = run {
            tracing::error!(target: "concordia::plugin", error, "end-play processors not run");
        }
    }

    /// An edit, undo or redo of `concordia.toml` loads or unloads plugins to match it.
    fn documents_changed(&self, engine: &mut concordia_api::Engine, changes: &[DocumentChange]) {
        if changes.iter().any(|c| c.path == PROJECT_FILE) {
            reconcile(&self.handle, engine);
        }
    }
}

impl PluginsModule {
    /// The loaded plugins' script hosts, in id order.
    fn script_hosts(&self) -> Vec<ScriptHost> {
        let plugins = self.handle.lock();
        plugins
            .loaded
            .values()
            .filter_map(|l| l.plugin.script_host().cloned())
            .collect()
    }
}

fn reconcile(handle: &PluginsHandle, engine: &mut concordia_api::Engine) {
    let mut plugins = handle.lock();
    match plugins.project() {
        Ok(project) => plugins.reconcile(engine, &project),
        Err(e) => {
            tracing::error!(target: "concordia::plugin", error = %e.message, "plugins not loaded");
        }
    }
}
