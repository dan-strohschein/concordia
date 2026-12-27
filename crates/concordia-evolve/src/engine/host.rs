//! The host seam (M6 6.5b): the engine loads plugins through a [`PluginHost`] per module kind
//! (native: 6.3, WASM: 6.4) and works with what it returns only through [`LoadedPlugin`].

use std::any::Any;
use std::path::Path;
use std::sync::Arc;

use concordia_api::{ApiError, MethodRegistry};
use concordia_assets::Importer;
use concordia_evolve_api::{GeneratedFile, ImportedAsset, PluginDesc, PluginError};
use concordia_gen_api::ContentProvider;
use concordia_reflect::TypeRegistry;
use concordia_script::ScriptHost;
use concordia_terra::World;
use serde_json::Value;

use crate::{Lockfile, ModuleKind, PluginId, PluginManifest};

/// One plugin as a host sees it before loading: its folder, manifest and the project's lock.
#[derive(Debug, Clone, Copy)]
pub struct PluginSpec<'a> {
    /// The plugin id (the `[plugins]` key; the lock's authority).
    pub id: &'a PluginId,
    /// The plugin folder.
    pub dir: &'a Path,
    /// Its parsed `evolve.toml`.
    pub manifest: &'a PluginManifest,
    /// The project's `evolve.lock` (approvals and grants).
    pub lock: &'a Lockfile,
    /// The project root.
    pub root: &'a Path,
}

/// What a reload may touch: the registries and the play world, whose values migrate.
#[derive(Debug)]
pub struct ReloadCtx<'a> {
    /// The engine's type registry.
    pub registry: &'a mut TypeRegistry,
    /// The play world, if one exists.
    pub play: Option<&'a mut World>,
    /// The engine's method registry (methods re-register when their declarations change).
    pub methods: &'a MethodRegistry,
}

/// Loads plugins whose modules are of one [`ModuleKind`].
pub trait PluginHost: Send + Sync + std::fmt::Debug {
    /// The module kind this host loads.
    fn kind(&self) -> ModuleKind;

    /// Loads `plugin` and registers its types in `registry`; nothing else is registered yet.
    fn load(
        &self,
        plugin: &PluginSpec<'_>,
        registry: &mut TypeRegistry,
    ) -> Result<Box<dyn LoadedPlugin>, ApiError>;

    /// Swaps in `plugin`'s current build (hot reload); on an error the old build keeps running.
    fn reload(
        &self,
        loaded: &mut dyn LoadedPlugin,
        plugin: &PluginSpec<'_>,
        ctx: ReloadCtx<'_>,
    ) -> Result<(), ApiError>;
}

/// A plugin a host loaded.
pub trait LoadedPlugin: Send + Sync {
    /// Everything it registered.
    fn desc(&self) -> &PluginDesc;

    /// Registers its methods in the dynamic tier, owned by its id; on a refusal none stay.
    fn register_methods(&self, methods: &MethodRegistry) -> Result<Vec<String>, ApiError>;

    /// The plugin as `Any`, so its host can reach its own type on reload.
    fn as_any_mut(&mut self) -> &mut dyn Any;

    /// Its script host, whose processors run in play; `None` when it has no systems.
    fn script_host(&self) -> Option<&ScriptHost> {
        None
    }

    /// Its importer and gen provider bodies, which the asset database and `gen` call; `None`
    /// when it has neither.
    fn extensions(&self) -> Option<Arc<dyn PluginCalls>> {
        None
    }

    /// Its in-process importers (a linked plugin's), registered as they are, ahead of the
    /// built-in ones (6.7a).
    fn importers(&self) -> &[Arc<dyn Importer>] {
        &[]
    }

    /// Its in-process gen providers (a linked plugin's), registered as they are (6.7a).
    fn providers(&self) -> &[Arc<dyn ContentProvider>] {
        &[]
    }
}

/// A plugin's importer and gen provider bodies (what `Registrar::importer`/`gen_provider`
/// declared), callable from any thread.
pub trait PluginCalls: Send + Sync {
    /// Imports `bytes` (project-relative `path`) with its importer `importer`.
    fn import_asset(
        &self,
        importer: &str,
        path: &str,
        bytes: &[u8],
        settings: &Value,
    ) -> Result<ImportedAsset, PluginError>;

    /// Generates one file with its gen provider `provider`, with the provider's metadata.
    fn generate(
        &self,
        provider: &str,
        request: &Value,
        seed: u64,
    ) -> Result<GeneratedFile, PluginError>;
}
