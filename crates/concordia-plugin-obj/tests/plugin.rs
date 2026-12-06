//! The `concordia.obj` plugin (M6 6.7a): linked into the engine, it registers the OBJ importer
//! unchanged.

use std::path::Path;
use std::sync::Arc;

use concordia_assets::Importer;
use concordia_evolve::{NativeHost, PluginId, PluginManifest};
use concordia_evolve_api::{ImporterDesc, Registrar};
use concordia_import_obj::ObjImporter;
use concordia_plugin_obj::{MANIFEST, PLUGIN_ID, linked, plugin};
use concordia_reflect::TypeRegistry;
use concordia_script::HostConfig;

fn id() -> PluginId {
    PluginId::new(PLUGIN_ID).unwrap()
}

#[test]
fn obj_plugin_is_statically_linked_and_needs_no_dylib() {
    let copies = tempfile::tempdir().unwrap();
    let host = NativeHost::new(copies.path()).link(id(), linked());
    assert!(host.is_linked(&id()));
    let mut registry = TypeRegistry::new();
    let loaded = host
        .load_linked(&id(), &mut registry, HostConfig::default())
        .unwrap();
    assert_eq!(host.loaded_libraries(), 0, "no library: it is linked in");
    assert!(
        std::fs::read_dir(copies.path()).unwrap().next().is_none(),
        "nothing was copied to load it"
    );
    assert_eq!(
        loaded.desc().importers,
        vec![ImporterDesc {
            name: "obj".into(),
            version: ObjImporter.version(),
            extensions: vec!["obj".into()],
        }]
    );
    let [importer] = loaded.importers() else {
        panic!("one in-process importer: {:?}", loaded.importers().len());
    };
    assert_eq!(
        importer.name(),
        ObjImporter.name(),
        "the importer's own name"
    );
    assert_eq!(importer.version(), ObjImporter.version());
    assert_eq!(importer.extensions(), ObjImporter.extensions());
    assert_eq!(importer.default_settings(), ObjImporter.default_settings());
    assert!(loaded.providers().is_empty());
}

#[test]
fn each_link_is_its_own_importer_instance() {
    let [a] = &linked().importers[..] else {
        panic!()
    };
    let [b] = &linked().importers[..] else {
        panic!()
    };
    assert!(
        !Arc::ptr_eq(a, b),
        "one instance per link, removable by identity"
    );
}

#[test]
fn manifest_is_the_crates_evolve_toml_and_matches_registration() {
    let on_disk =
        std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("evolve.toml")).unwrap();
    assert_eq!(MANIFEST, on_disk);
    let manifest = PluginManifest::parse(MANIFEST).unwrap();
    assert_eq!(manifest.plugin.id, id());
    assert_eq!(manifest.provides.importers, vec!["obj".to_owned()]);
    let registrar = Registrar::load(id(), plugin().as_ref()).unwrap();
    let names: Vec<&str> = registrar
        .desc()
        .importers
        .iter()
        .map(|i| i.name.as_str())
        .collect();
    assert_eq!(names, ["obj"], "[provides] lists what it registers");
    assert!(registrar.desc().module.components.is_empty());
    assert!(registrar.desc().methods.is_empty(), "no tools added");
}
