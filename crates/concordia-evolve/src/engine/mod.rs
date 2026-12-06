//! Plugins in the engine (M6 6.5b, ADR-0143): [`PluginsModule`] loads the enabled `[plugins]`
//! through a [`PluginHost`] per module kind, serves `plugin.*`, and follows `concordia.toml` edits
//! (enable, disable, undo, redo) live.

mod check;
mod extend;
mod host;
mod methods;
mod state;

use std::path::Path;
use std::sync::{Arc, Mutex};

use concordia_api::{EngineModule, MethodInfo};
use concordia_command::DocumentChange;

pub use check::{TOOL_TOKEN_BUDGET, tool_tokens};
pub use host::{LoadedPlugin, PluginCalls, PluginHost, PluginSpec, ReloadCtx};
pub use methods::{
    MissingPlugin, PluginCheckMethod, PluginCheckParams, PluginCheckResult, PluginDisable,
    PluginEnable, PluginList, PluginListParams, PluginListResult, PluginProblem, PluginReload,
    PluginReloadParams, PluginReloadResult, PluginStatus, PluginToggleParams, PluginToggleResult,
};

use state::{PROJECT_FILE, Plugins, PluginsHandle};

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
            }))),
        }
    }

    /// Adds the host for its module kind (a later host for the same kind is not consulted).
    #[must_use]
    pub fn with_host(self, host: Arc<dyn PluginHost>) -> Self {
        self.handle.lock().hosts.push(host);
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

    /// An edit, undo or redo of `concordia.toml` loads or unloads plugins to match it.
    fn documents_changed(&self, engine: &mut concordia_api::Engine, changes: &[DocumentChange]) {
        if changes.iter().any(|c| c.path == PROJECT_FILE) {
            reconcile(&self.handle, engine);
        }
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
