//! The `concordia.sfx` plugin (M6 6.7b): linked into the engine, it registers `concordia-gen`'s
//! Sfx provider unchanged.

use concordia_evolve::{ModuleKind, PluginId, PluginManifest};
use concordia_evolve_api::{GenDesc, Registrar};
use concordia_gen::ContentProvider;
use concordia_gen::sfx::SfxProvider;
use concordia_plugin_sfx::{MANIFEST, PLUGIN_ID, plugin};

/// The descriptor is read from `SfxProvider` itself, so `gen.list` shows the same provider.
#[test]
fn sfx_plugin_registers_the_sfx_provider_as_it_is() {
    let id = PluginId::new(PLUGIN_ID).unwrap();
    let registrar = Registrar::load(id, plugin().as_ref()).unwrap();
    let desc = registrar.desc();
    let [provider] = desc.gen_providers.as_slice() else {
        panic!("one gen provider: {:?}", desc.gen_providers)
    };
    let expected = GenDesc {
        id: SfxProvider.id().to_owned(),
        kind: "sfx".into(),
        extensions: vec!["wav".into()],
        request_schema: SfxProvider.request_schema(),
        procedural: SfxProvider.procedural(),
        version: Some(SfxProvider.version()),
    };
    assert_eq!(provider, &expected);
    assert!(provider.procedural, "the Sfx provider is procedural");
    assert!(
        desc.module.components.is_empty() && desc.methods.is_empty(),
        "no components or tools: enabling it changes no tools/list"
    );
}

/// `MANIFEST` is this crate's `evolve.toml`: id `concordia.sfx`, one linked native module, and
/// the `sfx` provider in `[provides]`.
#[test]
fn sfx_manifest_is_the_crates_evolve_toml() {
    let on_disk =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/evolve.toml")).unwrap();
    assert_eq!(MANIFEST, on_disk);
    let manifest = PluginManifest::parse(MANIFEST).unwrap();
    assert_eq!(manifest.plugin.id.as_str(), PLUGIN_ID);
    assert_eq!(PLUGIN_ID, "concordia.sfx");
    let kinds: Vec<ModuleKind> = manifest.modules.iter().map(|m| m.kind).collect();
    assert_eq!(kinds, [ModuleKind::Native]);
    assert_eq!(manifest.provides.gen_providers, [SfxProvider.id()]);
    let registrar = Registrar::load(manifest.plugin.id.clone(), plugin().as_ref()).unwrap();
    let ids: Vec<&str> = registrar
        .desc()
        .gen_providers
        .iter()
        .map(|g| g.id.as_str())
        .collect();
    assert_eq!(
        manifest.provides.gen_providers, ids,
        "[provides] names what it registers"
    );
    assert_eq!(manifest.plugin.license.to_string(), "MIT OR Apache-2.0");
}
