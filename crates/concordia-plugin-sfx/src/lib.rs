//! The first-party `concordia.sfx` plugin (M6 6.7b): `concordia-gen`'s Sfx provider, linked
//! into the engine and registered through Evolve.

#![deny(unsafe_code)]

use concordia_evolve_api::{Plugin, RegisterError, Registrar};

/// The plugin's `evolve.toml`, as `concordia new` writes it into a project.
pub const MANIFEST: &str = "";

/// The Sfx plugin.
#[derive(Debug, Default)]
pub struct SfxPlugin;

impl Plugin for SfxPlugin {
    fn register(&self, _r: &mut Registrar) -> Result<(), RegisterError> {
        Ok(())
    }
}

concordia_evolve_api::export_plugin!(SfxPlugin, "concordia.sfx");
