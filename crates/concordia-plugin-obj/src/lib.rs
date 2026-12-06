//! The first-party `concordia.obj` plugin (M6 6.7a): `concordia-import-obj`'s OBJ importer,
//! linked into the engine and registered through Evolve.

#![deny(unsafe_code)]

use concordia_evolve::LinkedPlugin;
use concordia_evolve_api::{Plugin, RegisterError, Registrar};

/// The plugin's `evolve.toml`, as `concordia new` writes it into a project.
pub const MANIFEST: &str = "";

/// The OBJ plugin.
#[derive(Debug, Default)]
pub struct ObjPlugin;

impl Plugin for ObjPlugin {
    fn register(&self, _r: &mut Registrar) -> Result<(), RegisterError> {
        Ok(())
    }
}

concordia_evolve_api::export_plugin!(ObjPlugin, "concordia.obj");

/// The plugin as the engine links it.
pub fn linked() -> LinkedPlugin {
    LinkedPlugin::new(plugin())
}
