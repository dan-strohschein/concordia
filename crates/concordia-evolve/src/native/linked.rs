//! The static path (shipping builds): a plugin object linked into the binary, run through the
//! script host's `ModuleSource::Linked` like any linked module.

use concordia_evolve_api::{Plugin, PluginId, Registrar, run_plugin};
use concordia_script::{Batch, LinkedModule, ModuleDesc, RunOutput, TickContext};

/// A linked plugin under its id.
pub(super) struct LinkedPlugin {
    id: PluginId,
    plugin: Box<dyn Plugin>,
}

impl LinkedPlugin {
    pub(super) fn new(id: PluginId, plugin: Box<dyn Plugin>) -> Self {
        Self { id, plugin }
    }

    /// The plugin registered under its id.
    pub(super) fn registrar(&self) -> Result<Registrar, String> {
        Registrar::load(self.id.clone(), self.plugin.as_ref()).map_err(|e| e.to_string())
    }
}

impl LinkedModule for LinkedPlugin {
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
        run_plugin(self.plugin.as_ref(), processor, tick, batch, log)
    }
}
