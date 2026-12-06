//! The first-party `concordia.sfx` plugin (M6 6.7b): `concordia-gen`'s Sfx provider, linked
//! into the engine and registered through Evolve.

#![deny(unsafe_code)]

use std::sync::Arc;

use concordia_evolve::LinkedPlugin;
use concordia_evolve_api::{GenDesc, Plugin, RegisterError, Registrar};
use concordia_gen::ContentProvider;
use concordia_gen::sfx::SfxProvider;

/// The plugin's `evolve.toml`, as `concordia new` writes it into a project.
pub const MANIFEST: &str = include_str!("../evolve.toml");

/// The Sfx plugin.
#[derive(Debug, Default)]
pub struct SfxPlugin;

impl Plugin for SfxPlugin {
    fn register(&self, r: &mut Registrar) -> Result<(), RegisterError> {
        r.gen_provider(desc(&SfxProvider))
    }
}

concordia_evolve_api::export_plugin!(SfxPlugin, "concordia.sfx");

/// The plugin as the engine links it: a fresh [`SfxProvider`] as its gen provider body.
pub fn linked() -> LinkedPlugin {
    LinkedPlugin {
        providers: vec![Arc::new(SfxProvider)],
        ..LinkedPlugin::new(plugin())
    }
}

/// `provider` as the registrar's descriptor, read from the provider itself.
fn desc(provider: &dyn ContentProvider) -> GenDesc {
    GenDesc {
        id: provider.id().to_owned(),
        kind: kind_name(provider),
        extensions: provider
            .extensions()
            .into_iter()
            .map(str::to_owned)
            .collect(),
        request_schema: provider.request_schema(),
        procedural: provider.procedural(),
        version: Some(provider.version()),
    }
}

/// The provider's `GenKind` as its serialized name (e.g. `sfx`).
fn kind_name(provider: &dyn ContentProvider) -> String {
    match serde_json::to_value(provider.kind()) {
        Ok(serde_json::Value::String(name)) => name,
        other => {
            debug_assert!(false, "GenKind serializes as a name: {other:?}");
            String::new()
        }
    }
}
