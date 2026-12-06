//! A project's plugin ids reach the scene reader, so a missing plugin's components open as
//! opaque and save byte for byte (M6 6.5a, ADR-0142).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use concordia_api::Engine;
use concordia_app::Project;
use concordia_evolve::{LockEntry, Lockfile, PluginId, PluginManifest, PluginSource, content_hash};
use serde_json::json;

const SCENE: &str = r#"// Concordia scene, format 1. Canonical form: `concordia fmt` rewrites this file.
Scene(
    format: 1,
    id: "0193a1c2-7e40-7000-8000-0000000000c0",
    name: "Plugins",
    entities: [
        Entity(
            id: "0193a1c2-7e40-7000-8000-0000000000c1",
            components: {
                "Name": "Turret",
                "acme.hello.Spinner": (
                    rate: 1.0e-7,
                    target: None,
                ),
                "acme.locked.Mark": Gold,
            },
        ),
    ],
)
"#;

const PLUGIN: &str = r#"
[plugin]
id = "acme.locked"
version = "1.0.0"
concordia = "*"
evolve_api = "^0.1"
license = "MIT"
description = "Only in the lock."
"#;

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A project enabling `acme.hello`, whose `evolve.lock` also lists `acme.locked`.
fn plugin_project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    write(
        root,
        "concordia.toml",
        "[project]\nname = \"p\"\n\n[plugins]\n\"acme.hello\" = { path = \"plugins/hello\", enabled = false }\n",
    );
    write(root, "plugins/locked/evolve.toml", PLUGIN);
    let manifest = PluginManifest::parse(PLUGIN).unwrap();
    let hash = content_hash(&root.join("plugins/locked")).unwrap();
    let mut lock = Lockfile::default();
    lock.insert(LockEntry::new(
        &manifest,
        PluginSource::Path("plugins/locked".into()),
        hash,
        BTreeMap::new(),
    ));
    write(root, "evolve.lock", &lock.to_text());
    write(root, "scenes/p.scene.ron", SCENE);
    dir
}

fn ids(names: &[&str]) -> BTreeSet<PluginId> {
    names.iter().map(|n| PluginId::new(n).unwrap()).collect()
}

#[test]
fn plugins_section_and_lock_ids_are_known_to_the_scene_reader() {
    let dir = plugin_project();
    let project = Project::load(dir.path()).unwrap();
    assert_eq!(
        project.known_plugins().unwrap(),
        ids(&["acme.hello", "acme.locked"])
    );
    let config = project.engine_config().unwrap();
    assert_eq!(config.known_plugins, ids(&["acme.hello", "acme.locked"]));

    let mut engine = Engine::new(config).unwrap();
    let session = engine.open_session();
    engine
        .call(session, "scene.open", json!({"path": "scenes/p.scene.ron"}))
        .unwrap();
    let text = engine.call(session, "scene.text", json!({})).unwrap()["text"].clone();
    assert_eq!(text, json!(SCENE));
}

#[test]
fn project_without_plugins_knows_no_plugin_ids() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "concordia.toml", "[project]\nname = \"p\"\n");
    let project = Project::load(dir.path()).unwrap();
    assert!(project.known_plugins().unwrap().is_empty());
    assert!(project.engine_config().unwrap().known_plugins.is_empty());
}

#[test]
fn a_broken_lock_is_a_project_error() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "concordia.toml", "[project]\nname = \"p\"\n");
    write(dir.path(), "evolve.lock", "not a lock");
    let project = Project::load(dir.path()).unwrap();
    let err = project.known_plugins().unwrap_err().to_string();
    assert!(err.contains("evolve.lock"), "{err}");
}
