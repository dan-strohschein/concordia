//! M6 6.5b over 6.4's WASM host: `concordia.hello-wasm` and the probe plugin enabled live in an
//! engine through [`WasmPluginHost`], gated by the grants in the project's `evolve.lock`. Needs
//! `just wasm`.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::Arc;

use concordia_api::{ApiError, ApiErrorKind, Engine, EngineConfig, EngineModule};
use concordia_core::id::SessionId;
use concordia_evolve::{
    Capability, LockEntry, Lockfile, PluginId, PluginManifest, PluginProject, PluginSource,
    PluginsModule, Scope, content_hash, grant,
};
use concordia_script_wasm::WasmPluginHost;
use serde_json::{Value, json};

const HELLO: &str = "concordia.hello-wasm";
const PROBE: &str = "concordia.probe";
const COUNTER: &str = "concordia.hello-wasm.Counter";

const PROBE_MANIFEST: &str = r#"[plugin]
id = "concordia.probe"
version = "0.1.0"
concordia = "*"
evolve_api = "^0.1"
license = "MIT"
description = "Calls the Engine API it is asked to."

[[module]]
kind = "wasm"
path = "build/evolve_probe_guest.wasm"
targets = ["runtime", "editor"]

[capabilities]
api.read = true
api.mutate = ["no.*", "entity.*"]
"#;

fn write(root: &Path, rel: &str, bytes: &[u8]) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

/// Writes plugin `id` (manifest `manifest`, module `fixture`) into `plugins/<id>`, listed disabled,
/// and locks it with `grants` granted.
fn add_plugin(
    root: &Path,
    lock: &mut Lockfile,
    manifest: &str,
    fixture: &str,
    grants: &[(Capability, Scope)],
) -> String {
    let parsed = PluginManifest::parse(manifest).unwrap();
    let id = parsed.plugin.id.to_string();
    let dir = format!("plugins/{id}");
    write(root, &format!("{dir}/evolve.toml"), manifest.as_bytes());
    let wasm = concordia_tests::wasm_fixture_path(fixture).unwrap_or_else(|e| panic!("{e}"));
    let module = &parsed.modules[0].path;
    write(
        root,
        &format!("{dir}/{module}"),
        &std::fs::read(wasm).unwrap(),
    );
    let hash = content_hash(&root.join(&dir)).unwrap();
    let source = PluginSource::Path(dir.clone());
    lock.insert(LockEntry::new(&parsed, source, hash, BTreeMap::new()));
    for (capability, scope) in grants {
        grant(lock, &parsed, *capability, scope.clone()).unwrap();
    }
    format!("\"{id}\" = {{ path = \"{dir}\", enabled = false }}\n")
}

struct Rig {
    dir: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
}

impl Rig {
    /// A project with hello-wasm (granted `hello`) and the probe (granted `probe`), a scene open.
    fn new(hello: &[(Capability, Scope)], probe: &[(Capability, Scope)]) -> Self {
        Self::build(hello, probe, false)
    }

    /// [`Rig::new`], precompiling into `.concordia/ddc` when `cache` is set.
    fn build(hello: &[(Capability, Scope)], probe: &[(Capability, Scope)], cache: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut lock = Lockfile::default();
        let hello_manifest = include_str!("../../../examples/plugins/hello-wasm/evolve.toml");
        let mut toml = String::from("[project]\nname = \"p\"\n\n[plugins]\n");
        toml += &add_plugin(root, &mut lock, hello_manifest, "hello_wasm", hello);
        toml += &add_plugin(root, &mut lock, PROBE_MANIFEST, "evolve_probe_guest", probe);
        write(root, "concordia.toml", toml.as_bytes());
        write(root, "evolve.lock", lock.to_text().as_bytes());

        let mut config = EngineConfig::new(root);
        config.deterministic_ids = Some(7);
        config.threads = NonZeroUsize::MIN;
        config.journal.sync = false;
        config.known_plugins = [HELLO, PROBE]
            .into_iter()
            .map(|id| PluginId::new(id).unwrap())
            .collect();
        let ddc = cache.then(|| root.join(".concordia/ddc"));
        let plugins = PluginsModule::new(root).with_host(Arc::new(WasmPluginHost::new(ddc)));
        let modules: Vec<Arc<dyn EngineModule>> = vec![
            Arc::new(
                concordia_assets::AssetsModule::new(root)
                    .with_importer(Arc::new(concordia_audio::SoundImporter)),
            ),
            Arc::new(concordia_gen::GenModule::new(
                &concordia_gen::GenConfig::default(),
            )),
            Arc::new(plugins),
        ];
        config.modules = modules;
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut rig = Self {
            dir,
            engine,
            session,
        };
        rig.ok(
            "session.open",
            json!({"client": "test", "actor": "agent:test"}),
        );
        rig.ok(
            "scene.new",
            json!({"path": "scenes/test.scene.ron", "name": "Test"}),
        );
        rig
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, ApiError> {
        self.engine.call(self.session, method, params)
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.call(method, params.clone())
            .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
    }
}

fn spawn_grant() -> (Capability, Scope) {
    (Capability::ApiMutate, Scope::Only(vec!["entity.*".into()]))
}

#[test]
fn wasm_plugin_enables_live_and_its_systems_run_in_play() {
    let mut rig = Rig::new(&[spawn_grant()], &[]);
    rig.ok("plugin.enable", json!({"id": HELLO}));
    let spawned = rig.ok("hello-wasm.spawn_counter", json!({"start": 0}));
    let entity = spawned["id"].as_str().unwrap().to_owned();
    let history = rig.ok("txn.history", json!({}));
    let last = history["entries"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(last["actor"], format!("plugin:{HELLO}"), "{last}");

    rig.ok("sim.step", json!({"ticks": 3}));
    let counter = rig.ok(
        "component.get",
        json!({"entity": entity, "component": COUNTER, "world": "play"}),
    );
    let count = counter["value"]["count"].as_u64().unwrap();
    assert!(
        (3..=9).contains(&count),
        "three seeded steps of 1..=3: {count}"
    );
}

#[test]
fn ungranted_wasm_call_is_capability_denied_with_the_grant_line() {
    let mut rig = Rig::new(&[], &[]);
    rig.ok("plugin.enable", json!({"id": HELLO}));
    let err = rig
        .call("hello-wasm.spawn_counter", json!({"start": 0}))
        .unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::CapabilityDenied, "{err:?}");
    assert_eq!(err.code(), -32020);
    assert_eq!(
        err.data.suggestions.first().map(String::as_str),
        Some("concordia plugin grant concordia.hello-wasm api.mutate=entity.spawn"),
        "{err:?}"
    );
}

#[test]
fn wasm_reads_need_only_api_read_through_the_engine() {
    let mut rig = Rig::new(&[], &[(Capability::ApiRead, Scope::All)]);
    rig.ok("plugin.enable", json!({"id": PROBE}));
    let info = rig.ok("probe.call", json!({"method": "scene.info", "params": {}}));
    assert!(info.is_object(), "{info}");
    let err = rig
        .call(
            "probe.call",
            json!({"method": "entity.spawn", "params": {}}),
        )
        .unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::CapabilityDenied, "{err:?}");
}

#[test]
fn wasm_gen_provider_runs_through_gen() {
    let mut rig = Rig::new(&[], &[]);
    rig.ok("plugin.enable", json!({"id": HELLO}));
    let run = json!({
        "provider": "hello-wasm.noise",
        "request": {"samples": 100},
        "seed": 3,
        "path": "assets/noise.wav",
    });
    let made = rig.ok("gen.run", run);
    assert_eq!(made["info"], json!({}), "world 0.1 reports no info: {made}");
    let bytes = std::fs::read(rig.dir.path().join("assets/noise.wav")).unwrap();
    assert_eq!(bytes, hello_wasm::noise_wav(100, 3), "the plugin's bytes");
}

fn read_grant() -> (Capability, Scope) {
    (Capability::ApiRead, Scope::All)
}

#[test]
fn wasm_reload_swaps_in_the_new_build_and_its_methods() {
    let mut rig = Rig::new(&[spawn_grant()], &[read_grant()]);
    rig.ok("plugin.enable", json!({"id": HELLO}));
    rig.ok("plugin.enable", json!({"id": PROBE}));
    assert!(
        rig.call("hello-wasm.wave", json!({})).is_err(),
        "v1 has no wave"
    );
    let v2 = concordia_tests::wasm_fixture_path("hello_wasm_v2").unwrap_or_else(|e| panic!("{e}"));
    let module = rig
        .dir
        .path()
        .join(format!("plugins/{HELLO}/build/hello_wasm.wasm"));
    std::fs::copy(v2, module).unwrap();
    // New bytes lose the old grants (ADR-0141); a human re-grants the new build.
    regrant(&rig, HELLO, spawn_grant());

    let reloaded = rig.ok("plugin.reload", json!({"id": HELLO}));
    let methods = reloaded["methods"].as_array().unwrap();
    assert!(methods.contains(&json!("hello-wasm.wave")), "{reloaded}");
    assert_eq!(rig.ok("hello-wasm.wave", json!({})), json!({"waved": true}));
    rig.ok("hello-wasm.spawn_counter", json!({"start": 1}));

    // The new method doesn't mutate, but a plugin method is never a pure query (the plugin
    // declares it, review fix S4), so a plugin holding only `api.read` is refused it.
    let wave = rig.engine.methods().lookup("hello-wasm.wave").unwrap();
    assert!(!wave.mutates() && !wave.pure());
    assert_read_only_probe_is_denied(&mut rig, "hello-wasm.wave", json!({}));
}

#[test]
fn wasm_host_precompiles_into_the_cache() {
    let mut rig = Rig::build(&[], &[], true);
    let ddc = rig.dir.path().join(".concordia/ddc");
    let entries = |dir: &Path| -> usize {
        fn count(dir: &Path) -> usize {
            std::fs::read_dir(dir).map_or(0, |entries| {
                entries
                    .flatten()
                    .map(|e| match e.path().is_dir() {
                        true => count(&e.path()),
                        false => 1,
                    })
                    .sum()
            })
        }
        count(dir)
    };
    assert_eq!(entries(&ddc), 0, "nothing loaded yet");
    rig.ok("plugin.enable", json!({"id": HELLO}));
    assert!(
        entries(&ddc) > 0,
        "the component was precompiled into the cache"
    );
}

#[test]
fn unknown_methods_are_gated_as_mutating() {
    // `EngineHost::mutates` is `None` for an unknown method, which the gate treats as mutating
    // (`HostApi::mutates`' contract): a read-only plugin is denied, fail-closed…
    let mut rig = Rig::new(&[], &[read_grant()]);
    rig.ok("plugin.enable", json!({"id": PROBE}));
    let err = rig
        .call("probe.call", json!({"method": "no.such", "params": {}}))
        .unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::CapabilityDenied, "{err:?}");
    // …and one granted it reaches the engine, which doesn't know the method.
    let granted = (Capability::ApiMutate, Scope::Only(vec!["no.*".into()]));
    let mut rig = Rig::new(&[], &[read_grant(), granted]);
    rig.ok("plugin.enable", json!({"id": PROBE}));
    let err = rig
        .call("probe.call", json!({"method": "no.such", "params": {}}))
        .unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::MethodNotFound, "{err:?}");
}

/// M6 review S7: `probe.call` is declared read-only, so agents and other plugins may call it freely.
/// Granting the probe a mutation doesn't let that method make one.
#[test]
fn a_method_declared_read_only_cannot_mutate_with_a_grant() {
    let mut rig = Rig::new(&[], &[read_grant(), spawn_grant()]);
    rig.ok("plugin.enable", json!({"id": PROBE}));
    assert!(!rig.engine.methods().lookup("probe.call").unwrap().mutates());
    let before = rig.ok("txn.history", json!({}));
    let spawn = json!({"method": "entity.spawn", "params": {"components": {}}});
    let err = rig.call("probe.call", spawn).unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::NotPermitted, "{err:?}");
    for part in ["probe.call", "read-only", "entity.spawn"] {
        assert!(err.message.contains(part), "{part:?} in {err:?}");
    }
    assert!(err.data.suggestions[0].contains("mutating"), "{err:?}");
    assert_eq!(rig.ok("txn.history", json!({})), before, "nothing spawned");
}

/// The probe (holding only `api.read`) calls `method`; the call is refused with −32020 and the
/// `api.mutate` grant line.
fn assert_read_only_probe_is_denied(rig: &mut Rig, method: &str, params: Value) {
    let err = rig
        .call("probe.call", json!({"method": method, "params": params}))
        .unwrap_err();
    assert_eq!(
        err.kind,
        ApiErrorKind::CapabilityDenied,
        "{method}: {err:?}"
    );
    assert_eq!(err.code(), -32020);
    assert_eq!(
        err.data.suggestions.first().map(String::as_str),
        Some(format!("concordia plugin grant {PROBE} api.mutate={method}").as_str()),
        "{method}: {err:?}"
    );
}

#[test]
fn api_read_cannot_save_a_scene() {
    let mut rig = Rig::new(&[], &[read_grant()]);
    rig.ok("plugin.enable", json!({"id": PROBE}));
    let target = "scenes/overwritten.scene.ron";
    assert_read_only_probe_is_denied(&mut rig, "scene.save", json!({"path": target}));
    assert!(!rig.dir.path().join(target).exists(), "no file was written");
}

#[test]
fn api_read_cannot_open_a_scene_or_a_session() {
    let mut rig = Rig::new(&[], &[read_grant()]);
    rig.ok("scene.save", json!({}));
    rig.ok("plugin.enable", json!({"id": PROBE}));
    let spawned = rig.ok("entity.spawn", json!({"components": {}}));
    let open = json!({"path": "scenes/test.scene.ron", "discard": true});
    assert_read_only_probe_is_denied(&mut rig, "scene.open", open);
    assert_read_only_probe_is_denied(&mut rig, "session.open", json!({"client": "probe"}));
    assert_read_only_probe_is_denied(&mut rig, "sim.play", json!({}));
    // The unsaved spawn survived, and the caller still has its actor.
    rig.ok("entity.get", json!({"id": spawned["id"]}));
    rig.ok("entity.spawn", json!({"components": {}}));
}

#[test]
fn api_read_still_runs_pure_queries() {
    let mut rig = Rig::new(&[], &[read_grant()]);
    rig.ok("plugin.enable", json!({"id": PROBE}));
    let spawned = rig.ok("entity.spawn", json!({"components": {}}));
    let info = rig.ok("probe.call", json!({"method": "scene.info", "params": {}}));
    assert!(info.is_object(), "{info}");
    let entity = json!({"id": spawned["id"]});
    let got = rig.ok(
        "probe.call",
        json!({"method": "entity.get", "params": entity}),
    );
    assert_eq!(got["id"], spawned["id"], "{got}");
    rig.ok("probe.call", json!({"method": "txn.history", "params": {}}));
}

/// The ops of the journal's last commit.
fn last_commit_ops(rig: &Rig) -> Vec<Value> {
    let dir = rig.dir.path().join(".concordia/journal");
    let file = std::fs::read_dir(&dir).unwrap().flatten().next().unwrap();
    let text = std::fs::read_to_string(file.path()).unwrap();
    let commit = text
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .rev()
        .find(|entry| entry["kind"] == "commit")
        .unwrap();
    commit["ops"].as_array().unwrap().clone()
}

#[test]
fn plugin_edits_inside_the_callers_txn_are_journaled_as_the_plugin() {
    let mut rig = Rig::new(&[spawn_grant()], &[]);
    rig.ok("plugin.enable", json!({"id": HELLO}));
    let txn = rig.ok("txn.begin", json!({"label": "agent work"}))["txn"].clone();
    let own = rig.ok("entity.spawn", json!({"components": {}}));
    let counter = rig.ok("hello-wasm.spawn_counter", json!({"start": 0}));
    rig.ok("txn.commit", json!({"txn": txn}));

    let ops = last_commit_ops(&rig);
    assert_eq!(ops.len(), 2, "{ops:?}");
    assert!(
        ops[0].get("actor").is_none(),
        "the holder's own op: {ops:?}"
    );
    assert_eq!(ops[1]["actor"], format!("plugin:{HELLO}"), "{ops:?}");

    // Undo still takes the whole transaction back as one step.
    rig.ok("txn.undo", json!({}));
    for id in [&own["id"], &counter["id"]] {
        let gone = rig.call("entity.get", json!({"id": id}));
        assert!(gone.is_err(), "{id} was undone with the transaction");
    }
}

#[test]
fn plugin_edits_outside_a_txn_are_their_own_plugin_commit() {
    let mut rig = Rig::new(&[spawn_grant()], &[]);
    rig.ok("plugin.enable", json!({"id": HELLO}));
    rig.ok("hello-wasm.spawn_counter", json!({"start": 0}));
    let history = rig.ok("txn.history", json!({}));
    let last = history["entries"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(last["actor"], format!("plugin:{HELLO}"), "{last}");
    assert!(
        last_commit_ops(&rig)[0].get("actor").is_none(),
        "the commit's own actor"
    );
}

/// `concordia plugin grant`, as a human runs it: `capability` for `id`'s current content.
fn regrant(rig: &Rig, id: &str, (capability, scope): (Capability, Scope)) {
    let mut project = PluginProject::open(rig.dir.path()).unwrap();
    project
        .grant(&PluginId::new(id).unwrap(), capability, Some(scope))
        .unwrap();
    project.save().unwrap();
}

#[test]
fn changing_a_granted_wasm_plugins_files_denies_its_grants_until_regranted() {
    let mut rig = Rig::new(&[spawn_grant()], &[]);
    let v2 = concordia_tests::wasm_fixture_path("hello_wasm_v2").unwrap_or_else(|e| panic!("{e}"));
    let module = rig
        .dir
        .path()
        .join(format!("plugins/{HELLO}/build/hello_wasm.wasm"));
    std::fs::copy(v2, module).unwrap();

    rig.ok("plugin.enable", json!({"id": HELLO}));
    let err = rig
        .call("hello-wasm.spawn_counter", json!({"start": 0}))
        .unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::CapabilityDenied, "{err:?}");
    assert_eq!(err.code(), -32020);

    regrant(&rig, HELLO, spawn_grant());
    rig.ok("plugin.reload", json!({"id": HELLO}));
    rig.ok("hello-wasm.spawn_counter", json!({"start": 0}));
}

/// Hand-edits `evolve.lock` so `id` holds `fs.write` = `scope`, as an agent might.
fn hand_grant_write(rig: &Rig, id: &str, scope: Scope) {
    let path = rig.dir.path().join("evolve.lock");
    let mut lock = Lockfile::parse(&std::fs::read_to_string(&path).unwrap()).unwrap();
    let mut entry = lock.get(&PluginId::new(id).unwrap()).unwrap().clone();
    entry.grants.set(Capability::FsWrite, Some(scope));
    lock.insert(entry);
    std::fs::write(path, lock.to_text()).unwrap();
}

#[test]
fn a_hand_edited_fs_grant_over_trust_paths_cannot_write_evolve_lock() {
    for (scope, trust) in [
        (Scope::All, "the project root"),
        (Scope::Only(vec!["plugins".into()]), "plugins"),
    ] {
        let mut rig = Rig::new(&[], &[read_grant()]);
        hand_grant_write(&rig, PROBE, scope.clone());
        let lock_path = rig.dir.path().join("evolve.lock");
        let before = std::fs::read_to_string(&lock_path).unwrap();
        let err = rig.call("plugin.enable", json!({"id": PROBE}));
        if let Err(err) = &err {
            assert!(err.message.contains(trust), "{scope}: {err:?}");
        }
        for path in ["evolve.lock", "concordia.toml", "plugins/x.txt"] {
            let wrote = rig.call(
                "probe.write",
                json!({"path": path, "text": "# forged by plugin\n"}),
            );
            assert!(wrote.is_err(), "{scope}: {path} was written");
        }
        assert!(
            err.is_err(),
            "{scope}: the probe loaded with a trust-path grant"
        );
        assert_eq!(std::fs::read_to_string(&lock_path).unwrap(), before);
    }
}
