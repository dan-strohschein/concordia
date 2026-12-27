//! The static path (shipping builds): a plugin object linked into the binary, run through the
//! script host's `ModuleSource::Linked` like any linked module.

use std::sync::Arc;

use concordia_assets::Importer;
use concordia_evolve_api::{Plugin, PluginId, Registrar, run_plugin};
use concordia_gen_api::ContentProvider;
use concordia_script::{Batch, LinkedModule, ModuleDesc, RunOutput, TickContext};

/// A plugin compiled into the binary, with the in-process bodies of the importers and gen
/// providers it declares (linked plugins only: dylib and WASM plugins forward through
/// `PluginCalls`, which passes bytes, not `ImportInput`).
pub struct LinkedPlugin {
    /// The plugin object (registration and systems).
    pub plugin: Box<dyn Plugin>,
    /// Its importers, registered in the asset database as they are (own name and version).
    pub importers: Vec<Arc<dyn Importer>>,
    /// Its gen providers, registered in `gen`'s registry as they are.
    pub providers: Vec<Arc<dyn ContentProvider>>,
}

impl LinkedPlugin {
    /// `plugin` with no in-process importers or providers.
    pub fn new(plugin: Box<dyn Plugin>) -> Self {
        Self {
            plugin,
            importers: Vec::new(),
            providers: Vec::new(),
        }
    }
}

impl std::fmt::Debug for LinkedPlugin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LinkedPlugin")
            .field(
                "importers",
                &self.importers.iter().map(|i| i.name()).collect::<Vec<_>>(),
            )
            .field(
                "providers",
                &self.providers.iter().map(|p| p.id()).collect::<Vec<_>>(),
            )
            .finish_non_exhaustive()
    }
}

impl From<Box<dyn Plugin>> for LinkedPlugin {
    fn from(plugin: Box<dyn Plugin>) -> Self {
        Self::new(plugin)
    }
}

impl<P: Plugin + 'static> From<Box<P>> for LinkedPlugin {
    fn from(plugin: Box<P>) -> Self {
        Self::new(plugin)
    }
}

/// A linked plugin under its id, as the script host's linked module.
pub(super) struct StaticModule {
    id: PluginId,
    linked: LinkedPlugin,
}

impl StaticModule {
    pub(super) fn new(id: PluginId, linked: LinkedPlugin) -> Self {
        Self { id, linked }
    }

    /// The plugin registered under its id.
    pub(super) fn registrar(&self) -> Result<Registrar, String> {
        Registrar::load(self.id.clone(), self.linked.plugin.as_ref()).map_err(|e| e.to_string())
    }

    /// Its in-process importers.
    pub(super) fn importers(&self) -> &[Arc<dyn Importer>] {
        &self.linked.importers
    }

    /// Its in-process gen providers.
    pub(super) fn providers(&self) -> &[Arc<dyn ContentProvider>] {
        &self.linked.providers
    }
}

impl LinkedModule for StaticModule {
    fn describe(&self) -> Result<ModuleDesc, String> {
        Ok(self.registrar()?.desc().module.clone())
    }

    fn run(
        &self,
        processor: &str,
        tick: TickContext,
        batch: &Batch,
        log: &mut dyn FnMut(&str),
    ) -> Result<RunOutput, String> {
        run_plugin(self.linked.plugin.as_ref(), processor, tick, batch, log)
    }
}
