//! The native plugin host (M6 6.3): an orchestration over `concordia-script-native`'s
//! `NativeBackend` and `concordia-script`'s `ScriptHost`, with the approval gate (D3), the V2
//! method calls bridged into the engine's dynamic method tier, hot reload and the static link.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use concordia_api::{ApiError, MethodRegistry};
use concordia_evolve_api::{HostApi, Plugin, PluginDesc, PluginError};
use concordia_reflect::TypeRegistry;
use concordia_script::{HostConfig, ReloadReport, ScriptHost};
use concordia_terra::World;

use crate::{Lockfile, PluginId, PluginManifest};

/// A plugin's directory and its parsed `evolve.toml`.
#[derive(Debug, Clone)]
pub struct PluginDir {
    /// The directory.
    pub dir: PathBuf,
    /// Its manifest.
    pub manifest: PluginManifest,
}

impl PluginDir {
    /// Reads `dir/evolve.toml`.
    pub fn open(dir: &Path) -> Result<Self, HostError> {
        let _ = dir;
        todo!("6.3")
    }
}

/// Why a native plugin was not loaded or reloaded.
#[derive(Debug, thiserror::Error)]
pub enum HostError {
    /// The plugin's current content is not approved (D3).
    #[error("plugin {id} is not approved")]
    NotApproved {
        /// The plugin.
        id: PluginId,
    },
}

impl HostError {
    /// The error as the Engine API reports it.
    pub fn to_api_error(&self) -> ApiError {
        todo!("6.3")
    }
}

/// Loads native plugins: dylibs (approved by hash) and plugins linked into the binary.
pub struct NativeHost {
    _private: (),
}

impl NativeHost {
    /// A host that copies libraries into `copy_dir` before loading them.
    pub fn new(copy_dir: impl Into<PathBuf>) -> Self {
        let _ = copy_dir.into();
        Self { _private: () }
    }

    /// Links `plugin` into the binary under `id` (the shipping build's static path).
    #[must_use]
    pub fn link(self, id: PluginId, plugin: Box<dyn Plugin>) -> Self {
        let _ = (id, plugin);
        self
    }

    /// Loads `plugin`'s native module if `lock` approves its current content hash.
    pub fn load(
        &self,
        plugin: &PluginDir,
        lock: &Lockfile,
        registry: &mut TypeRegistry,
        config: HostConfig,
    ) -> Result<NativePlugin, HostError> {
        let _ = (plugin, lock, registry, config);
        todo!("6.3")
    }

    /// Loads the plugin linked under `id`.
    pub fn load_linked(
        &self,
        id: &PluginId,
        registry: &mut TypeRegistry,
        config: HostConfig,
    ) -> Result<NativePlugin, HostError> {
        let _ = (id, registry, config);
        todo!("6.3")
    }

    /// Swaps in `plugin`'s current build between ticks.
    pub fn reload(
        &self,
        loaded: &mut NativePlugin,
        plugin: &PluginDir,
        lock: &Lockfile,
        registry: &mut TypeRegistry,
        world: &mut World,
        methods: &MethodRegistry,
    ) -> Result<ReloadReport, HostError> {
        let _ = (loaded, plugin, lock, registry, world, methods);
        todo!("6.3")
    }

    /// Libraries loaded so far.
    pub fn loaded_libraries(&self) -> usize {
        todo!("6.3")
    }
}

/// One loaded native plugin.
pub struct NativePlugin {
    _host: Arc<ScriptHost>,
}

impl NativePlugin {
    /// Its id.
    pub fn id(&self) -> &PluginId {
        todo!("6.3")
    }

    /// What it registered.
    pub fn desc(&self) -> &PluginDesc {
        todo!("6.3")
    }

    /// Its script host (types, processors, faults, logs).
    pub fn host(&self) -> &ScriptHost {
        todo!("6.3")
    }

    /// Calls one of its methods directly.
    pub fn call(
        &self,
        method: &str,
        params: &serde_json::Value,
        host: &mut dyn HostApi,
    ) -> Result<serde_json::Value, PluginError> {
        let _ = (method, params, host);
        todo!("6.3")
    }

    /// Registers its methods in the dynamic tier, owned by its id.
    pub fn register_methods(&self, methods: &MethodRegistry) -> Result<Vec<String>, ApiError> {
        let _ = methods;
        todo!("6.3")
    }

    /// Removes its methods from the dynamic tier.
    pub fn unload(self, methods: &MethodRegistry) -> Vec<String> {
        let _ = methods;
        todo!("6.3")
    }
}

/// A native module's library file: `path` under `dir`, with the platform's library extension
/// when it names none (as `[[scripts.module]]` does).
pub(crate) fn library_path(dir: &Path, path: &str) -> PathBuf {
    let _ = (dir, path);
    PathBuf::new()
}
