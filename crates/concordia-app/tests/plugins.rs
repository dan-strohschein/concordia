//! `[plugins]` in a real project (M6 6.5b): `Project::plugins_module` gives the engine both hosts,
//! so an approved native library and a granted WASM component enable and run side by side. Needs
//! `just native-fixtures` and `just wasm`.

use std::collections::BTreeMap;
use std::path::Path;

use concordia_api::Engine;
use concordia_app::Project;
use concordia_evolve::{
    Capability, LockEntry, Lockfile, PluginDir, PluginSource, Scope, approve_with_library,
    content_hash, grant, library_hash,
};
use serde_json::json;

const NATIVE: &str = "concordia.hello-native";
const WASM: &str = "concordia.hello-wasm";

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::copy(from, to).unwrap();
}

/// Locks the plugin in `rel` (relative to `root`).
fn lock(lock: &mut Lockfile, root: &Path, rel: &str) -> PluginDir {
    let plugin = PluginDir::open(&root.join(rel)).unwrap();
    let hash = content_hash(&root.join(rel)).unwrap();
    let source = PluginSource::Path(rel.into());
    lock.insert(LockEntry::new(
        &plugin.manifest,
        source,
        hash,
        BTreeMap::new(),
    ));
    plugin
}

/// A project listing the example native plugin (built, approved) and `hello-wasm` (granted
/// `entity.*`), both disabled.
fn project() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let repo = concordia_tests::repo_root();
    let native = repo.join("examples/plugins/hello-native");
    copy(
        &native.join("evolve.toml"),
        &root.join("plugins/hello-native/evolve.toml"),
    );
    copy(
        &native.join("src/lib.rs"),
        &root.join("plugins/hello-native/src/lib.rs"),
    );
    let library =
        concordia_tests::native_fixture_path("hello_native").unwrap_or_else(|e| panic!("{e}"));
    let installed = root
        .join("plugins/hello-native/build/hello_native")
        .with_extension(std::env::consts::DLL_EXTENSION);
    copy(&library, &installed);
    let wasm = repo.join("examples/plugins/hello-wasm");
    copy(
        &wasm.join("evolve.toml"),
        &root.join("plugins/hello-wasm/evolve.toml"),
    );
    let component =
        concordia_tests::wasm_fixture_path("hello_wasm").unwrap_or_else(|e| panic!("{e}"));
    copy(
        &component,
        &root.join("plugins/hello-wasm/build/hello_wasm.wasm"),
    );

    let mut lockfile = Lockfile::default();
    let plugin = lock(&mut lockfile, root, "plugins/hello-native");
    let (by, at) = ("human:ada", "2026-12-06T00:00:00Z");
    approve_with_library(
        &mut lockfile,
        plugin.id(),
        by,
        at,
        library_hash(&installed).unwrap(),
    )
    .unwrap();
    let plugin = lock(&mut lockfile, root, "plugins/hello-wasm");
    let spawn = Scope::Only(vec!["entity.*".into()]);
    grant(
        &mut lockfile,
        &plugin.manifest,
        Capability::ApiMutate,
        spawn,
    )
    .unwrap();
    std::fs::write(root.join("evolve.lock"), lockfile.to_text()).unwrap();
    let toml = format!(
        "[plugins]\n\"{NATIVE}\" = {{ path = \"plugins/hello-native\", enabled = false }}\n\"{WASM}\" = {{ path = \"plugins/hello-wasm\", enabled = false }}\n"
    );
    std::fs::write(root.join("concordia.toml"), toml).unwrap();
    dir
}

/// Files under `dir`, recursively.
fn files(dir: &Path) -> usize {
    std::fs::read_dir(dir).map_or(0, |entries| {
        entries
            .flatten()
            .map(|e| match e.path().is_dir() {
                true => files(&e.path()),
                false => 1,
            })
            .sum()
    })
}

#[test]
fn plugins_module_wires_the_native_and_wasm_hosts() {
    let dir = project();
    let config = Project::load(dir.path()).unwrap().engine_config().unwrap();
    let mut engine = Engine::new(config).unwrap();
    let session = engine.open_session();
    let mut ok = |method: &str, params: serde_json::Value| {
        engine
            .call(session, method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    };
    ok(
        "session.open",
        json!({"client": "test", "actor": "agent:test"}),
    );
    ok(
        "scene.new",
        json!({"path": "scenes/a.scene.ron", "name": "A"}),
    );
    ok("plugin.enable", json!({"id": NATIVE}));
    let greeted = ok("hello-native.greet", json!({"name": "Ada"}));
    assert!(
        greeted["entity"].is_string(),
        "the approved library ran: {greeted}"
    );

    let ddc = dir.path().join(".concordia/ddc");
    let before = files(&ddc);
    ok("plugin.enable", json!({"id": WASM}));
    let spawned = ok("hello-wasm.spawn_counter", json!({"start": 0}));
    assert!(
        spawned["id"].is_string(),
        "the granted component ran: {spawned}"
    );
    assert!(
        files(&ddc) > before,
        "the component was precompiled into the project's DDC"
    );
}
