//! The first-party `concordia.obj` plugin (M6 6.7a): `concordia-import-obj`'s OBJ importer,
//! linked into the engine and registered through Evolve, unchanged.

#![deny(unsafe_code)]

use std::sync::Arc;

use concordia_assets::Importer;
use concordia_evolve::LinkedPlugin;
use concordia_evolve_api::{ImporterDesc, Plugin, RegisterError, Registrar};
use concordia_import_obj::ObjImporter;

/// The plugin's `evolve.toml`, as `concordia new` writes it into a project.
pub const MANIFEST: &str = include_str!("../evolve.toml");

/// The OBJ plugin: declares [`ObjImporter`] under its own name, version and extensions.
#[derive(Debug, Default)]
pub struct ObjPlugin;

impl Plugin for ObjPlugin {
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError> {
        r.importer(describe(&ObjImporter))
    }
}

concordia_evolve_api::export_plugin!(ObjPlugin, "concordia.obj");

/// The plugin as the engine links it: a fresh [`ObjImporter`] instance as its importer body.
pub fn linked() -> LinkedPlugin {
    LinkedPlugin {
        importers: vec![Arc::new(ObjImporter)],
        ..LinkedPlugin::new(plugin())
    }
}

/// `importer`'s descriptor: its own name, version and extensions.
fn describe(importer: &dyn Importer) -> ImporterDesc {
    ImporterDesc {
        name: importer.name().to_owned(),
        version: importer.version(),
        extensions: importer
            .extensions()
            .iter()
            .map(|e| (*e).to_owned())
            .collect(),
    }
}
