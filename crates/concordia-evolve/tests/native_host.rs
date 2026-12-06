//! The native plugin host (M6 6.3): the approval gate, loading over the script hosts, the
//! dynamic method tier, hot reload, panic containment and the static link. The libraries are
//! `just native-fixtures`' `hello_native`, `hello_native_v2`, `fault_plugin` and
//! `fault_plugin_describe_panic`.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::time::Duration;

use concordia_api::{ApiErrorKind, Engine, EngineConfig};
use concordia_core::id::SessionId;
use concordia_evolve::{
    HostError, LockEntry, Lockfile, NativeHost, NativePlugin, PluginDir, PluginId, PluginSource,
    approve, content_hash,
};
use concordia_evolve_api::{HostApi, PluginError};
use concordia_reflect::TypeRegistry;
use concordia_script::conformance::{Rig, SESSION_SEED};
use concordia_script::{HostConfig, ScriptFault};
use concordia_terra::WorldHash;
use serde_json::{Value, json};
use tempfile::TempDir;

const HELLO: &str = "concordia.hello-native";
const GREETER: &str = "concordia.hello-native.Greeter";

fn repo() -> PathBuf {
    concordia_tests::repo_root()
}

fn fixture(name: &str) -> PathBuf {
    concordia_tests::native_fixture_path(name).unwrap_or_else(|e| panic!("{e}"))
}

/// Copies `source`'s manifest and `src/` into a fresh plugin directory, with `library` built
/// into `build/<module>`.
fn plugin_dir(source: &str, library: &str, module: &str) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let from = repo().join(source);
    std::fs::copy(from.join("evolve.toml"), dir.path().join("evolve.toml")).unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::copy(from.join("src/lib.rs"), dir.path().join("src/lib.rs")).unwrap();
    install(dir.path(), library, module);
    dir
}

/// Puts fixture `library` where the manifest's module path says.
fn install(dir: &Path, library: &str, module: &str) {
    let to = dir
        .join("build")
        .join(module)
        .with_extension(std::env::consts::DLL_EXTENSION);
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::copy(fixture(library), to).unwrap();
}

fn hello_dir(library: &str) -> TempDir {
    plugin_dir("examples/plugins/hello-native", library, "hello_native")
}

fn faults_dir(library: &str) -> TempDir {
    plugin_dir(
        "tests/fixtures/script/fault-plugin",
        library,
        "fault_plugin",
    )
}

/// Locks `dir` at its current hash (keeping any earlier approval, as re-locking does).
fn relock(lock: &mut Lockfile, dir: &Path) {
    let plugin = PluginDir::open(dir).unwrap();
    let hash = content_hash(dir).unwrap();
    let source = PluginSource::Path("plugins/under-test".into());
    lock.upsert(LockEntry::new(
        &plugin.manifest,
        source,
        hash,
        BTreeMap::new(),
    ));
}

/// Locks and approves `dir` as `human:ada`.
fn approve_dir(lock: &mut Lockfile, dir: &Path) {
    relock(lock, dir);
    let id = PluginDir::open(dir).unwrap().manifest.plugin.id;
    approve(lock, &id, "human:ada", "2026-12-06T00:00:00Z").unwrap();
}

fn approved(dir: &Path) -> Lockfile {
    let mut lock = Lockfile::default();
    approve_dir(&mut lock, dir);
    lock
}

fn registry() -> TypeRegistry {
    let mut registry = TypeRegistry::default();
    concordia_terra_sim::register(&mut registry).unwrap();
    registry
}

fn config() -> HostConfig {
    HostConfig {
        session_seed: SESSION_SEED,
    }
}

fn load(
    host: &NativeHost,
    dir: &Path,
    lock: &Lockfile,
    registry: &mut TypeRegistry,
) -> NativePlugin {
    host.load(&PluginDir::open(dir).unwrap(), lock, registry, config())
        .unwrap_or_else(|e| panic!("{e}"))
}

/// An engine on a fresh project, its session opened as `agent:test` with a scene open.
fn engine() -> (Engine, SessionId, TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let mut cfg = EngineConfig::new(dir.path());
    cfg.deterministic_ids = Some(7);
    cfg.threads = NonZeroUsize::new(1).unwrap();
    cfg.journal.sync = false;
    cfg.txn_timeout = Duration::from_secs(120);
    let mut engine = Engine::new(cfg).unwrap();
    let session = engine.open_session();
    for (method, params) in [
        (
            "session.open",
            json!({"client": "test", "actor": "agent:test"}),
        ),
        (
            "scene.new",
            json!({"path": "scenes/test.scene.ron", "name": "Test"}),
        ),
    ] {
        engine.call(session, method, params).unwrap();
    }
    (engine, session, dir)
}

fn count(rig: &Rig, id: concordia_core::id::EntityId) -> u64 {
    rig.get(id, GREETER).unwrap()["count"].as_u64().unwrap()
}

fn greeter(rig: &mut Rig, n: u32) -> concordia_core::id::EntityId {
    rig.spawn(&[(GREETER, json!({"greeting": format!("hi {n}"), "count": n}))])
}

#[test]
fn native_plugin_loads_registers_and_unloads() {
    let dir = hello_dir("hello_native");
    let lock = approved(dir.path());
    let copies = tempfile::tempdir().unwrap();
    let host = NativeHost::new(copies.path());
    let mut registry = registry();
    let plugin = load(&host, dir.path(), &lock, &mut registry);
    assert_eq!(plugin.id().as_str(), HELLO);
    assert_eq!(host.loaded_libraries(), 1, "loaded from a copy");
    let reg = registry
        .get_by_name(GREETER)
        .expect("the component is registered");
    assert!(reg.is_dynamic(), "registered by name from the descriptor");
    let processors = plugin
        .host()
        .processors(&registry, &concordia_script::Templates::new())
        .unwrap();
    assert_eq!(processors.len(), 1);
    assert_eq!(plugin.host().desc().processors[0].name, hello_native::COUNT);
    let names: Vec<&str> = plugin
        .desc()
        .methods
        .iter()
        .map(|m| m.name.as_str())
        .collect();
    assert_eq!(names, ["hello-native.greet"]);

    let (engine, _session, _project) = engine();
    let before = engine.methods().generation();
    let registered = plugin.register_methods(engine.methods()).unwrap();
    assert_eq!(registered, ["hello-native.greet"]);
    let info = engine.methods().get_dyn("hello-native.greet").unwrap();
    assert_eq!(info.owner, HELLO);
    assert!(engine.methods().generation() > before);

    let removed = plugin.unload(engine.methods());
    assert_eq!(removed, ["hello-native.greet"]);
    assert!(engine.methods().get_dyn("hello-native.greet").is_none());
    assert!(
        registry.get_by_name(GREETER).is_some(),
        "types stay registered (reflection can't unregister, by design)"
    );
}

#[test]
fn unapproved_native_plugin_is_not_loaded() {
    let dir = hello_dir("hello_native");
    let copies = tempfile::tempdir().unwrap();
    let host = NativeHost::new(copies.path());
    let mut locked = Lockfile::default();
    relock(&mut locked, dir.path());
    for lock in [Lockfile::default(), locked] {
        let mut registry = registry();
        let plugin = PluginDir::open(dir.path()).unwrap();
        let err = host
            .load(&plugin, &lock, &mut registry, config())
            .err()
            .expect("refused");
        assert!(matches!(err, HostError::NotApproved { .. }), "{err}");
        let api = err.to_api_error();
        assert_eq!(api.kind, ApiErrorKind::NotPermitted);
        assert!(
            api.data
                .suggestions
                .iter()
                .any(|s| s == "concordia plugin approve concordia.hello-native"),
            "{:?}",
            api.data.suggestions
        );
        assert!(
            registry.get_by_name(GREETER).is_none(),
            "nothing registered"
        );
    }
    assert_eq!(host.loaded_libraries(), 0, "no library was opened");
}

#[test]
fn tampered_plugin_is_refused_until_reapproved() {
    let dir = hello_dir("hello_native");
    let mut lock = approved(dir.path());
    let lib = dir.path().join("src/lib.rs");
    let mut text = std::fs::read_to_string(&lib).unwrap();
    text.push_str("\n// tampered\n");
    std::fs::write(&lib, text).unwrap();

    let copies = tempfile::tempdir().unwrap();
    let host = NativeHost::new(copies.path());
    let plugin = PluginDir::open(dir.path()).unwrap();
    let refuse = |lock: &Lockfile| {
        let err = host
            .load(&plugin, lock, &mut registry(), config())
            .err()
            .expect("refused");
        assert!(matches!(err, HostError::NotApproved { .. }), "{err}");
        let message = err.to_string();
        assert!(message.contains("changed"), "{message}");
    };
    refuse(&lock);
    // Re-locking alone keeps the old approval, tied to the old hash.
    relock(&mut lock, dir.path());
    refuse(&lock);
    assert_eq!(host.loaded_libraries(), 0);

    approve_dir(&mut lock, dir.path());
    let loaded = load(&host, dir.path(), &lock, &mut registry());
    assert_eq!(loaded.id().as_str(), HELLO);
}

#[test]
fn native_hot_reload_swaps_systems_at_a_tick_boundary() {
    let dir = hello_dir("hello_native");
    let mut lock = approved(dir.path());
    let copies = tempfile::tempdir().unwrap();
    let host = NativeHost::new(copies.path());
    let mut registry = registry();
    let mut plugin = load(&host, dir.path(), &lock, &mut registry);
    let (engine, _session, _project) = engine();
    plugin.register_methods(engine.methods()).unwrap();

    let mut rig = Rig::with_loaded(plugin.host().clone(), registry, 1, &[], |_| {});
    let id = greeter(&mut rig, 0);
    rig.step(2);
    assert_eq!(count(&rig, id), 2, "v1 counts by one");

    // A rebuild changes the content hash: it is refused until re-approved.
    install(dir.path(), "hello_native_v2", "hello_native");
    let source = PluginDir::open(dir.path()).unwrap();
    let methods = engine.methods();
    let err = host
        .reload(
            &mut plugin,
            &source,
            &lock,
            &mut rig.registry,
            &mut rig.world,
            methods,
        )
        .err()
        .expect("an unapproved build is refused");
    assert!(matches!(err, HostError::NotApproved { .. }), "{err}");
    rig.step(1);
    assert_eq!(count(&rig, id), 3, "the old build keeps running");

    approve_dir(&mut lock, dir.path());
    let generation = methods.generation();
    let hash = rig.hash();
    host.reload(
        &mut plugin,
        &source,
        &lock,
        &mut rig.registry,
        &mut rig.world,
        methods,
    )
    .unwrap();
    assert_eq!(rig.hash(), hash, "the world is untouched by the swap");
    assert_eq!(host.loaded_libraries(), 2, "the old library stays loaded");
    rig.step(1);
    assert_eq!(count(&rig, id), 5, "v2 counts by two from the next tick");

    assert!(
        methods.get_dyn("hello-native.wave").is_some(),
        "v2's new method joined the dynamic tier"
    );
    assert!(
        methods.generation() > generation,
        "tools/list_changed fires"
    );
    let names: Vec<&str> = plugin
        .desc()
        .methods
        .iter()
        .map(|m| m.name.as_str())
        .collect();
    assert_eq!(names, ["hello-native.greet", "hello-native.wave"]);
}

/// The world hash after ticks 1, 10 and 30 of 40 greeters, on `threads` threads, with the plugin
/// `load` gives in a fresh registry.
fn scenario(load: &dyn Fn(&mut TypeRegistry) -> NativePlugin, threads: usize) -> Vec<WorldHash> {
    let mut registry = registry();
    let plugin = load(&mut registry);
    let mut rig = Rig::with_loaded(plugin.host().clone(), registry, threads, &[], |_| {});
    for n in 0..40 {
        greeter(&mut rig, n);
    }
    [1, 9, 20]
        .into_iter()
        .map(|ticks| {
            rig.step(ticks);
            rig.hash()
        })
        .collect()
}

fn hello_id() -> PluginId {
    PluginId::new(hello_native::PLUGIN_ID).unwrap()
}

#[test]
fn shipping_build_links_enabled_plugins_statically() {
    let copies = tempfile::tempdir().unwrap();
    let host = NativeHost::new(copies.path()).link(hello_id(), hello_native::plugin());
    let linked =
        |registry: &mut TypeRegistry| host.load_linked(&hello_id(), registry, config()).unwrap();
    let static_desc = linked(&mut registry()).desc().clone();
    assert_eq!(host.loaded_libraries(), 0, "no library: it is linked in");
    assert!(
        host.load_linked(
            &PluginId::new("acme.missing").unwrap(),
            &mut registry(),
            config()
        )
        .is_err()
    );

    let dir = hello_dir("hello_native");
    let lock = approved(dir.path());
    let dylib = |registry: &mut TypeRegistry| load(&host, dir.path(), &lock, registry);
    assert_eq!(
        &static_desc,
        dylib(&mut registry()).desc(),
        "one descriptor, either way"
    );

    let statically = scenario(&linked, 1);
    assert_eq!(statically, scenario(&dylib, 1));
    assert_eq!(statically, scenario(&dylib, 8));
    assert_eq!(statically, scenario(&linked, 8));
}

#[test]
fn plugin_systems_hash_identically_at_1_and_8_threads() {
    let dir = hello_dir("hello_native");
    let copies = tempfile::tempdir().unwrap();
    let host = NativeHost::new(copies.path());
    let lock = approved(dir.path());
    let dylib = |registry: &mut TypeRegistry| load(&host, dir.path(), &lock, registry);
    let one = scenario(&dylib, 1);
    assert_eq!(one, scenario(&dylib, 8));
    assert_eq!(one, scenario(&dylib, 1), "and run to run");
}

/// A host that answers nothing (the fault plugin never calls it).
struct NoHost;

impl HostApi for NoHost {
    fn invoke(&mut self, method: &str, _: Value) -> Result<Value, PluginError> {
        Err(PluginError::Failed(format!("unexpected {method}")))
    }

    fn log(&mut self, _: &str) {}
}

#[test]
fn plugin_panic_is_contained_and_reported() {
    let copies = tempfile::tempdir().unwrap();
    let host = NativeHost::new(copies.path());

    // In describe: the load fails, naming the panic, and registers nothing.
    let dir = faults_dir("fault_plugin_describe_panic");
    let mut untouched = registry();
    let plugin = PluginDir::open(dir.path()).unwrap();
    let err = host
        .load(&plugin, &approved(dir.path()), &mut untouched, config())
        .err()
        .expect("a panicking describe is refused");
    assert!(
        err.to_string().contains("deliberate panic in register"),
        "{err}"
    );
    assert!(untouched.get_by_name("acme.faults.Marker").is_none());

    // In run: the system faults and is disabled; the simulation keeps running.
    let dir = faults_dir("fault_plugin");
    let mut registry = registry();
    let plugin = load(&host, dir.path(), &approved(dir.path()), &mut registry);
    let mut rig = Rig::with_loaded(plugin.host().clone(), registry, 1, &[], |_| {});
    rig.spawn(&[("acme.faults.Marker", json!({"n": 1}))]);
    rig.step(3);
    let faults = plugin.host().faults();
    assert_eq!(faults.len(), 1, "{faults:?}");
    assert!(
        matches!(&faults[0].fault, ScriptFault::Trap(m) if m.contains("deliberate panic in system")),
        "{faults:?}"
    );
    assert!(
        plugin
            .host()
            .logs()
            .iter()
            .any(|l| l.message == "about to panic")
    );

    // In call: a contained panic, reported to the caller.
    let err = plugin
        .call("faults.boom", &json!({}), &mut NoHost)
        .unwrap_err();
    assert!(
        matches!(&err, PluginError::Panicked { message } if message.contains("deliberate panic in a method")),
        "{err:?}"
    );
    let (mut engine, session, _project) = engine();
    plugin.register_methods(engine.methods()).unwrap();
    let err = engine.call(session, "faults.boom", json!({})).unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::ScriptFailed);
    assert!(
        err.message.contains("deliberate panic in a method"),
        "{}",
        err.message
    );
    assert!(
        engine.call(session, "scene.info", json!({})).is_ok(),
        "the engine still answers"
    );
}

#[test]
fn plugin_methods_register_in_the_dynamic_tier() {
    let dir = hello_dir("hello_native");
    let copies = tempfile::tempdir().unwrap();
    let host = NativeHost::new(copies.path());
    let (mut engine, session, _project) = engine();
    let (registry, _) = engine.registry_and_play_mut();
    let plugin = load(&host, dir.path(), &approved(dir.path()), registry);
    plugin.register_methods(engine.methods()).unwrap();

    let info = engine.methods().get_dyn("hello-native.greet").unwrap();
    assert!(info.mutates);
    assert_eq!(info.params_schema["properties"]["name"]["type"], "string");
    let schema = engine
        .call(session, "schema.get", json!({"name": "hello-native.greet"}))
        .unwrap();
    assert_eq!(schema["schema"]["owner"], HELLO);

    let greeted = engine
        .call(session, "hello-native.greet", json!({"name": "Ada"}))
        .unwrap();
    assert_eq!(greeted["greeting"], "hello, Ada");
    let entity = greeted["entity"].as_str().unwrap().to_owned();
    let got = engine
        .call(session, "entity.get", json!({"id": entity}))
        .unwrap();
    assert_eq!(
        got["components"][GREETER],
        json!({"greeting": "hello, Ada", "count": 0}),
        "{got}"
    );
    let history = engine.call(session, "txn.history", json!({})).unwrap();
    let text = history.to_string();
    assert!(
        text.contains("plugin:concordia.hello-native"),
        "the edit is attributed to the plugin: {text}"
    );

    let err = engine
        .call(session, "hello-native.greet", json!({"name": ""}))
        .unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::InvalidParams, "{err:?}");
}
