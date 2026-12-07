//! The WASM plugin host (M6 6.4): the `concordia:evolve/plugin` world, scoped capabilities, fuel,
//! determinism and N-1 world loading, on `hello_wasm.wasm` and `evolve_probe_guest.wasm`
//! (`just wasm`).

use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::path::Path;
use std::sync::Arc;

use concordia_api::{ApiError, ApiErrorKind, Engine, EngineConfig};
use concordia_core::id::SessionId;
use concordia_evolve::{
    Capabilities, Capability, LockEntry, LockError, Lockfile, PluginManifest, PluginSource, Policy,
    Scope, content_hash, grant,
};
use concordia_evolve_api::{HostApi, PluginError, PluginId};
use concordia_script::conformance::Rig;
use concordia_script::{ScriptFault, ScriptModule, TickContext};
use concordia_script_wasm::{
    OUT_OF_FUEL, PluginComponent, PluginConfig, WasmBackend, WasmConfig, WorldVersion,
};
use concordia_terra::WorldHash;
use semver::Version;
use serde_json::{Value, json};

const HELLO: &str = "concordia.hello-wasm";
const PROBE: &str = "concordia.probe";

fn fixture(name: &str) -> Vec<u8> {
    let path = concordia_tests::wasm_fixture_path(name).unwrap_or_else(|e| panic!("{e}"));
    std::fs::read(path).expect("read fixture")
}

fn id(text: &str) -> PluginId {
    PluginId::new(text).unwrap()
}

/// `grants` written as an `evolve.lock` `grants` table.
fn grants(toml: &str) -> Capabilities {
    toml::from_str(toml).unwrap_or_else(|e| panic!("{toml}: {e}"))
}

fn load_in(
    name: &str,
    plugin: &str,
    root: &Path,
    grants: Capabilities,
) -> Result<Arc<PluginComponent>, String> {
    let config = PluginConfig::new(root, Policy::new(id(plugin), grants));
    WasmBackend::new(WasmConfig::default())
        .expect("engine")
        .load_plugin(&fixture(name), config)
        .map_err(|e| e.to_string())
}

fn hello(grants: Capabilities) -> Arc<PluginComponent> {
    load_in("hello_wasm", HELLO, Path::new("."), grants).unwrap()
}

fn probe_in(root: &Path, grants: Capabilities) -> Arc<PluginComponent> {
    load_in("evolve_probe_guest", PROBE, root, grants).unwrap()
}

fn probe(grants: Capabilities) -> Arc<PluginComponent> {
    probe_in(Path::new("."), grants)
}

/// A host that records calls and answers `{"ok": method}`; methods listed as `mutating` mutate,
/// `reading` are pure queries, anything else is unknown.
#[derive(Default)]
struct Recorder {
    calls: Vec<(String, Value)>,
    logs: Vec<String>,
    mutating: Vec<&'static str>,
    reading: Vec<&'static str>,
}

impl Recorder {
    fn engine_like() -> Self {
        Self {
            mutating: vec!["entity.spawn", "entity.despawn", "asset.import"],
            reading: vec!["scene.info", "entity.get"],
            ..Self::default()
        }
    }
}

impl HostApi for Recorder {
    fn invoke(&mut self, method: &str, params: Value) -> Result<Value, PluginError> {
        self.calls.push((method.to_owned(), params));
        Ok(json!({"ok": method, "id": "e-1"}))
    }

    fn log(&mut self, message: &str) {
        self.logs.push(message.to_owned());
    }

    fn mutates(&self, method: &str) -> Option<bool> {
        if self.mutating.contains(&method) {
            Some(true)
        } else if self.reading.contains(&method) {
            Some(false)
        } else {
            None
        }
    }

    fn is_pure_read(&self, method: &str) -> bool {
        self.reading.contains(&method)
    }
}

/// `probe.call` of `method`, as the probe plugin forwards it to `api-invoke`.
fn probe_call(
    plugin: &PluginComponent,
    host: &mut Recorder,
    method: &str,
) -> Result<Value, PluginError> {
    plugin.call_method("probe.call", &json!({"method": method, "params": {}}), host)
}

fn denied(capability: &str, scope: Option<&str>) -> PluginError {
    PluginError::CapabilityDenied {
        plugin: PROBE.into(),
        capability: capability.into(),
        scope: scope.map(str::to_owned),
    }
}

#[test]
fn wasm_plugin_registers_components_systems_and_methods() {
    let plugin = hello(grants(r#"api.mutate = ["entity.*"]"#));
    let desc = plugin.desc();
    assert_eq!(desc.id.as_str(), HELLO);
    let components: Vec<_> = desc
        .module
        .components
        .iter()
        .map(|t| t.name.as_str())
        .collect();
    assert_eq!(components, ["concordia.hello-wasm.Counter"]);
    let systems: Vec<_> = desc
        .module
        .processors
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    assert_eq!(systems, ["concordia.hello-wasm.count"]);
    let methods: Vec<_> = desc
        .methods
        .iter()
        .map(|m| (m.name.as_str(), m.desc.mutates))
        .collect();
    assert_eq!(methods, [("hello-wasm.spawn_counter", true)]);
    assert_eq!(desc.methods[0].desc.params_schema["type"], "object");
    let providers: Vec<_> = desc.gen_providers.iter().map(|g| g.id.as_str()).collect();
    assert_eq!(providers, ["hello-wasm.noise"]);

    // The system runs on the script host: its component registers and the counter advances.
    let mut rig = Rig::with_host(plugin.clone(), 1, &[], |_| {});
    let counter = rig.spawn(&[("concordia.hello-wasm.Counter", json!({"count": 0}))]);
    rig.step(3);
    let count = rig.get(counter, "concordia.hello-wasm.Counter").unwrap()["count"]
        .as_u64()
        .unwrap();
    assert!((3..=9).contains(&count), "three steps of 1..=3: {count}");
    assert!(rig.host.faults().is_empty(), "{:?}", rig.host.faults());

    // The method dispatches, and its api-invoke reaches the host as the plugin.
    let mut host = Recorder::engine_like();
    let out = plugin
        .call_method("hello-wasm.spawn_counter", &json!({"start": 4}), &mut host)
        .unwrap();
    assert_eq!(out, json!({"id": "e-1"}));
    assert_eq!(host.calls.len(), 1, "{:?}", host.calls);
    let (method, params) = &host.calls[0];
    assert_eq!(method, "entity.spawn");
    assert_eq!(params["actor"], "plugin:concordia.hello-wasm");
    assert_eq!(
        params["components"]["concordia.hello-wasm.Counter"],
        json!({"count": 4})
    );
    assert_eq!(host.logs, ["hello-wasm spawned a counter"]);
}

#[test]
fn ungranted_capability_is_denied_with_the_grant_to_add() {
    let plugin = hello(Capabilities::default());
    let mut host = Recorder::engine_like();
    let err = plugin
        .call_method("hello-wasm.spawn_counter", &json!({}), &mut host)
        .unwrap_err();
    assert_eq!(
        err,
        PluginError::CapabilityDenied {
            plugin: HELLO.into(),
            capability: "api.mutate".into(),
            scope: Some("entity.spawn".into()),
        }
    );
    assert!(
        host.calls.is_empty(),
        "the host never saw the call: {:?}",
        host.calls
    );
    let line = "concordia plugin grant concordia.hello-wasm api.mutate=entity.spawn";
    assert!(err.to_string().contains(line), "{err}");

    // The engine reports it as −32020 with the grant line first.
    let PluginError::CapabilityDenied {
        plugin: p,
        capability,
        scope,
    } = err
    else {
        unreachable!()
    };
    let api = ApiError::capability_denied(&p, &capability, scope.as_deref());
    assert_eq!(api.kind, ApiErrorKind::CapabilityDenied);
    assert_eq!(api.code(), -32020);
    assert_eq!(api.data.suggestions[0], line);
}

#[test]
fn scoped_grant_allows_only_matching_methods() {
    let plugin = probe(grants(
        r#"
        api.read = ["scene.*"]
        api.mutate = ["entity.spawn"]
        "#,
    ));
    let mut host = Recorder::engine_like();
    assert!(probe_call(&plugin, &mut host, "scene.info").is_ok());
    assert!(probe_call(&plugin, &mut host, "entity.spawn").is_ok());
    let refused = [
        ("entity.get", denied("api.read", Some("entity.get"))),
        (
            "entity.despawn",
            denied("api.mutate", Some("entity.despawn")),
        ),
        // An unknown method counts as mutating.
        ("acme.unknown", denied("api.mutate", Some("acme.unknown"))),
        ("asset.import", denied("assets.import", None)),
    ];
    for (method, expected) in refused {
        assert_eq!(
            probe_call(&plugin, &mut host, method),
            Err(expected),
            "{method}"
        );
    }
    let seen: Vec<_> = host.calls.iter().map(|(m, _)| m.as_str()).collect();
    assert_eq!(seen, ["scene.info", "entity.spawn"]);
    assert!(
        host.calls[0].1.get("actor").is_none(),
        "reads carry no actor"
    );
    assert_eq!(host.calls[1].1["actor"], "plugin:concordia.probe");

    // `assets.import` covers `asset.import`; `true` covers every method.
    let plugin = probe(grants("assets.import = true\napi.read = true"));
    let mut host = Recorder::engine_like();
    assert!(probe_call(&plugin, &mut host, "asset.import").is_ok());
    assert!(probe_call(&plugin, &mut host, "entity.get").is_ok());

    // A grant may narrow a declared glob, never widen it.
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins/hello-wasm");
    let manifest =
        PluginManifest::parse(&std::fs::read_to_string(dir.join("evolve.toml")).unwrap()).unwrap();
    let mut lock = lock_for(&manifest, &dir);
    let only = |s: &str| Scope::Only(vec![s.to_owned()]);
    grant(
        &mut lock,
        &manifest,
        Capability::ApiMutate,
        only("entity.spawn"),
    )
    .unwrap();
    grant(
        &mut lock,
        &manifest,
        Capability::FsRead,
        only("assets/hello/sub"),
    )
    .unwrap();
    let wider = grant(&mut lock, &manifest, Capability::ApiMutate, only("scene.*"));
    assert!(
        matches!(wider, Err(LockError::BeyondDeclared { .. })),
        "{wider:?}"
    );
    let entry = lock.get(&id(HELLO)).unwrap();
    assert_eq!(entry.grants.api.mutate, Some(only("entity.spawn")));
}

fn lock_for(manifest: &PluginManifest, dir: &Path) -> Lockfile {
    let mut lock = Lockfile::default();
    let hash = content_hash(dir).unwrap();
    let source = PluginSource::Path("examples/plugins/hello-wasm".into());
    lock.insert(LockEntry::new(manifest, source, hash, BTreeMap::new()));
    lock
}

#[test]
fn filesystem_access_is_limited_to_granted_dirs() {
    let project = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let root = project.path();
    for dir in ["assets/hello", "secret", "out"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    std::fs::write(root.join("assets/hello/greeting.txt"), "hello").unwrap();
    std::fs::write(root.join("secret/key.txt"), "secret").unwrap();
    std::fs::write(outside.path().join("x.txt"), "outside").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.path(), root.join("assets/hello/escape")).unwrap();

    let plugin = probe_in(
        root,
        grants(
            r#"
            fs.read = ["assets/hello/**"]
            fs.write = ["out"]
            "#,
        ),
    );
    let mut host = Recorder::default();
    let mut read = |path: &str| {
        plugin
            .call_method("probe.read", &json!({ "path": path }), &mut host)
            .map(|v| v["text"].as_str().unwrap_or_default().to_owned())
    };
    assert_eq!(read("assets/hello/greeting.txt"), Ok("hello".into()));
    let outside_abs = outside.path().join("x.txt").display().to_string();
    let escapes = [
        "secret/key.txt",
        "assets/hello/../../secret/key.txt",
        "concordia.toml",
        "assets/hello/escape/x.txt",
        &outside_abs,
    ];
    for path in escapes {
        assert!(read(path).is_err(), "{path} must be unreachable");
    }

    let mut host = Recorder::default();
    let mut write = |path: &str| {
        plugin.call_method(
            "probe.write",
            &json!({"path": path, "text": "w"}),
            &mut host,
        )
    };
    assert!(write("out/new.txt").is_ok());
    assert_eq!(
        std::fs::read_to_string(root.join("out/new.txt")).unwrap(),
        "w"
    );
    for path in ["assets/hello/new.txt", "secret/new.txt", "new.txt"] {
        assert!(write(path).is_err(), "{path} is not writable");
        assert!(!root.join(path).exists(), "{path}");
    }

    // A granted directory that is a link out of the project refuses to load.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(outside.path(), root.join("linked")).unwrap();
        let err = load_in(
            "evolve_probe_guest",
            PROBE,
            root,
            grants(r#"fs.read = ["linked"]"#),
        )
        .unwrap_err();
        assert!(err.contains("outside the project"), "{err}");
    }
}

#[test]
fn fuel_limit_stops_a_runaway_plugin() {
    let plugin = probe(Capabilities::default());
    let mut host = Recorder::default();
    let spin = || plugin.call_method("probe.spin", &json!({}), &mut Recorder::default());
    let first = spin().unwrap_err();
    assert_eq!(first, PluginError::Failed(OUT_OF_FUEL.into()));
    assert_eq!(spin().unwrap_err(), first, "the same fault every time");
    // The next call gets a fresh budget.
    let err = plugin
        .call_method("probe.read", &json!({"path": "missing.txt"}), &mut host)
        .unwrap_err();
    assert!(
        matches!(err, PluginError::Failed(ref m) if m.starts_with("read:")),
        "{err}"
    );
}

/// The world hash and the counts after `ticks` of hello-wasm's system over 64 counters (counts
/// 0..64) on `threads` threads.
fn counters(plugin: &Arc<PluginComponent>, threads: usize, ticks: u32) -> (WorldHash, Vec<u64>) {
    let mut rig = Rig::with_host(plugin.clone(), threads, &[], |_| {});
    let ids: Vec<_> = (0..64)
        .map(|i| rig.spawn(&[("concordia.hello-wasm.Counter", json!({ "count": i }))]))
        .collect();
    rig.step(ticks);
    assert!(rig.host.faults().is_empty(), "{:?}", rig.host.faults());
    let counts = ids
        .iter()
        .map(|id| {
            rig.get(*id, "concordia.hello-wasm.Counter").unwrap()["count"]
                .as_u64()
                .unwrap()
        })
        .collect();
    (rig.hash(), counts)
}

#[test]
fn wasm_plugin_systems_are_deterministic_across_threads() {
    let plugin = hello(Capabilities::default());
    let one = counters(&plugin, 1, 30);
    assert_eq!(one, counters(&plugin, 8, 30), "1 and 8 threads");
    assert_eq!(one, counters(&plugin, 1, 30), "two runs");
    let steps: Vec<_> = one.1.iter().zip(0..).map(|(c, i)| c - i).collect();
    assert!(steps.iter().all(|s| (30..=90).contains(s)), "{steps:?}");
    assert!(
        steps.windows(2).any(|w| w[0] != w[1]),
        "seeded steps differ per entity"
    );
}

#[test]
fn net_grant_is_refused_in_m6() {
    // `concordia plugin grant … net` is refused at grant time…
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/plugins/hello-wasm");
    let manifest =
        PluginManifest::parse(&std::fs::read_to_string(dir.join("evolve.toml")).unwrap()).unwrap();
    assert!(
        manifest.capabilities.net.is_some(),
        "hello-wasm declares net"
    );
    let mut lock = lock_for(&manifest, &dir);
    let err = grant(&mut lock, &manifest, Capability::Net, Scope::All).unwrap_err();
    assert!(matches!(err, LockError::NotGrantable { .. }), "{err}");

    // …and a hand-edited lock that grants it still gets no network.
    let policy = Policy::new(id(PROBE), grants("net = true"));
    let net = policy.check_net().unwrap_err();
    assert_eq!(
        net.grant_line(),
        "concordia plugin grant concordia.probe net"
    );
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let plugin = probe(grants("net = true"));
    let err = plugin
        .call_method(
            "probe.connect",
            &json!({ "addr": addr }),
            &mut Recorder::default(),
        )
        .unwrap_err();
    assert!(
        matches!(err, PluginError::Failed(ref m) if m.starts_with("connect:")),
        "{err}"
    );
}

/// The engine as a plugin host: `Engine::call` on one session (6.5b builds the real one).
struct EngineHost<'a> {
    engine: &'a mut Engine,
    session: SessionId,
}

impl HostApi for EngineHost<'_> {
    fn invoke(&mut self, method: &str, params: Value) -> Result<Value, PluginError> {
        self.engine
            .call(self.session, method, params)
            .map_err(|e| PluginError::Host {
                code: i64::from(e.code()),
                message: e.message.clone(),
                data: serde_json::to_value(&e.data).unwrap_or_default(),
            })
    }

    fn log(&mut self, _message: &str) {}

    fn mutates(&self, method: &str) -> Option<bool> {
        self.engine.methods().lookup(method).map(|m| m.mutates())
    }

    fn is_pure_read(&self, method: &str) -> bool {
        self.engine
            .methods()
            .lookup(method)
            .is_some_and(|m| m.pure())
    }
}

#[test]
fn api_mutate_is_journaled_as_plugin_actor() {
    let dir = tempfile::tempdir().unwrap();
    let mut config = EngineConfig::new(dir.path());
    config.deterministic_ids = Some(7);
    config.threads = NonZeroUsize::new(1).unwrap();
    config.journal.sync = false;
    let mut engine = Engine::new(config).unwrap();
    let session = engine.open_session();
    let human = json!({"client": "test", "actor": "human:dan"});
    engine.call(session, "session.open", human).unwrap();
    let scene = json!({"path": "scenes/test.scene.ron", "name": "Test"});
    engine.call(session, "scene.new", scene).unwrap();

    let plugin = hello(grants(r#"api.mutate = ["entity.*"]"#));
    let counter = &plugin.desc().module.components[0];
    concordia_terra::register_dynamic_component(engine.registry_and_play_mut().0, counter).unwrap();

    let mut host = EngineHost {
        engine: &mut engine,
        session,
    };
    let out = plugin
        .call_method("hello-wasm.spawn_counter", &json!({"start": 5}), &mut host)
        .unwrap();
    let entity = out["id"].as_str().unwrap().to_owned();

    let history = engine.call(session, "txn.history", json!({})).unwrap();
    let actors: Vec<_> = history["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["actor"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        actors.last().map(String::as_str),
        Some("plugin:concordia.hello-wasm"),
        "{history}"
    );
    let got = engine
        .call(session, "entity.get", json!({ "id": entity }))
        .unwrap();
    assert_eq!(
        got["components"]["concordia.hello-wasm.Counter"],
        json!({"count": 5}),
        "{got}"
    );
}

#[test]
fn unsupported_export_answers_clearly() {
    let plugin = hello(grants("assets.import = true"));
    let err = plugin
        .import_asset("hello-wasm.png", "a.png", b"", &json!({}))
        .unwrap_err();
    assert_eq!(
        err,
        PluginError::Unsupported {
            export: "import-asset".into()
        }
    );
    assert_eq!(
        err.to_string(),
        "unsupported: this plugin does not provide import-asset"
    );

    let probe = probe(Capabilities::default());
    let err = probe.generate("probe.noise", &json!({}), 1).unwrap_err();
    assert_eq!(
        err.to_string(),
        "unsupported: this plugin does not provide generate"
    );
    let tick = TickContext {
        tick: 1,
        dt: 1.0 / 60.0,
        time: 0.0,
        seed: 1,
    };
    let report = probe.run("concordia.probe.none", &tick, &Default::default());
    assert_eq!(
        report.result.unwrap_err(),
        ScriptFault::Returned("unsupported: this plugin does not provide run".into())
    );
}

#[test]
fn previous_minor_world_version_loads() {
    let mut config = PluginConfig::new(".", Policy::none(id(HELLO)));
    config.world = WorldVersion::speaking(Version::new(0, 2, 0));
    let plugin = WasmBackend::new(WasmConfig::default())
        .unwrap()
        .load_plugin(&fixture("hello_wasm"), config)
        .expect("a 0.1 component loads on a 0.2 host");
    assert_eq!(plugin.world(), &Version::new(0, 1, 0));
    assert_eq!(plugin.desc().id.as_str(), HELLO);
    assert!(
        plugin
            .generate("hello-wasm.noise", &json!({"samples": 8}), 3)
            .is_ok()
    );
}

#[test]
fn older_world_version_is_refused_naming_both() {
    let mut config = PluginConfig::new(".", Policy::none(id(HELLO)));
    config.world = WorldVersion::speaking(Version::new(0, 3, 0));
    let err = WasmBackend::new(WasmConfig::default())
        .unwrap()
        .load_plugin(&fixture("hello_wasm"), config)
        .unwrap_err()
        .to_string();
    for needle in ["concordia:evolve@0.1.0", "concordia:evolve@0.3.0", HELLO] {
        assert!(err.contains(needle), "{needle}: {err}");
    }
}

#[test]
fn wasm_gen_provider_is_deterministic() {
    let plugin = hello(Capabilities::default());
    let request = json!({"samples": 512});
    let a = plugin.generate("hello-wasm.noise", &request, 7).unwrap();
    assert_eq!(
        a,
        plugin.generate("hello-wasm.noise", &request, 7).unwrap(),
        "same seed"
    );
    assert_ne!(
        a,
        plugin.generate("hello-wasm.noise", &request, 8).unwrap(),
        "seed matters"
    );
    assert_eq!(&a[..4], b"RIFF");
    assert_eq!(a.len(), 44 + 2 * 512);
    assert_eq!(
        a,
        hello_wasm::noise_wav(512, 7),
        "the WASM build matches the native one"
    );
    let bad = plugin.generate("hello-wasm.noise", &json!({"samples": 0}), 7);
    assert!(matches!(bad, Err(PluginError::InvalidParams(_))), "{bad:?}");
}

/// `grants` with `capability` set to the one `item`, bypassing the lock's own checks (a
/// hand-edited `evolve.lock`).
fn hand_edited(capability: Capability, item: &str) -> Capabilities {
    let mut grants = Capabilities::default();
    grants.set(capability, Some(Scope::Only(vec![item.to_owned()])));
    grants
}

#[test]
fn hand_edited_fs_grants_outside_the_project_are_refused_at_load() {
    let project = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(project.path().join("assets")).unwrap();
    for item in ["../x", "/etc", "assets/../../x", "assets/*/x"] {
        for capability in [Capability::FsRead, Capability::FsWrite] {
            let err = load_in(
                "evolve_probe_guest",
                PROBE,
                project.path(),
                hand_edited(capability, item),
            )
            .unwrap_err();
            for needle in [PROBE, capability.as_str(), item] {
                assert!(err.contains(needle), "{item} {capability}: {needle}: {err}");
            }
        }
    }
}

#[test]
fn whole_project_and_trust_path_fs_grants_refuse_to_load() {
    let project = tempfile::tempdir().unwrap();
    let root = project.path();
    for dir in ["plugins", ".git", ".claude", ".concordia", "assets"] {
        std::fs::create_dir_all(root.join(dir)).unwrap();
    }
    std::fs::write(root.join("evolve.lock"), "version = 1\n").unwrap();
    for (toml, trust) in [
        ("fs.read = true", "the project root"),
        ("fs.write = true", "the project root"),
        ("fs.write = [\"plugins\"]", "plugins"),
        ("fs.write = [\".git/hooks\"]", ".git"),
        ("fs.read = [\".claude\"]", ".claude"),
        ("fs.write = [\".concordia/plugins\"]", ".concordia"),
        ("fs.write = [\"evolve.lock\"]", "evolve.lock"),
    ] {
        let err = load_in("evolve_probe_guest", PROBE, root, grants(toml)).unwrap_err();
        assert!(err.contains(trust), "{toml}: {err}");
    }
    assert_eq!(
        std::fs::read_to_string(root.join("evolve.lock")).unwrap(),
        "version = 1\n"
    );
    let writer = probe_in(root, grants("fs.write = [\"assets\"]"));
    let write = json!({"path": "assets/new.txt", "text": "w"});
    writer
        .call_method("probe.write", &write, &mut Recorder::default())
        .unwrap();
}

#[test]
fn importer_gate_denies_without_assets_import_and_by_name() {
    let unsupported = PluginError::Unsupported {
        export: "import-asset".into(),
    };
    let import = |plugin: &PluginComponent, importer: &str| {
        plugin.import_asset(importer, "m.obj", b"o", &json!({}))
    };

    let none = hello(Capabilities::default());
    let err = import(&none, "obj").unwrap_err();
    assert_eq!(
        err,
        PluginError::CapabilityDenied {
            plugin: HELLO.into(),
            capability: "assets.import".into(),
            scope: Some("obj".into()),
        }
    );
    let line = "concordia plugin grant concordia.hello-wasm assets.import=obj";
    let PluginError::CapabilityDenied {
        plugin,
        capability,
        scope,
    } = err
    else {
        unreachable!()
    };
    let api = ApiError::capability_denied(&plugin, &capability, scope.as_deref());
    assert_eq!(api.code(), -32020);
    assert_eq!(api.data.suggestions[0], line);

    // A scoped grant lets `obj` reach the guest (which has no importers) and stops `gltf`.
    let scoped = hello(grants(r#"assets.import = ["obj"]"#));
    assert_eq!(import(&scoped, "obj"), Err(unsupported));
    assert_eq!(
        import(&scoped, "gltf"),
        Err(PluginError::CapabilityDenied {
            plugin: HELLO.into(),
            capability: "assets.import".into(),
            scope: Some("gltf".into()),
        })
    );
}

#[test]
fn a_plugin_describing_another_id_is_refused() {
    let err = load_in(
        "evolve_impostor_guest",
        PROBE,
        Path::new("."),
        Capabilities::default(),
    )
    .unwrap_err();
    for needle in ["concordia.impostor", PROBE, "describes itself as"] {
        assert!(err.contains(needle), "{needle}: {err}");
    }
}

#[test]
fn wasi_has_no_udp_dns_environment_or_stdin() {
    let plugin = probe(grants("net = true"));
    let mut host = Recorder::default();
    let mut call = |method: &str, params: Value| plugin.call_method(method, &params, &mut host);

    let socket = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
    let addr = socket.local_addr().unwrap().to_string();
    let udp = call("probe.udp", json!({ "addr": addr })).unwrap_err();
    assert!(
        matches!(udp, PluginError::Failed(ref m) if m.starts_with("udp:")),
        "{udp}"
    );
    socket.set_nonblocking(true).unwrap();
    assert!(socket.recv(&mut [0; 16]).is_err(), "nothing arrived");

    let dns = call("probe.resolve", json!({"host": "localhost"})).unwrap_err();
    assert!(
        matches!(dns, PluginError::Failed(ref m) if m.starts_with("resolve:")),
        "{dns}"
    );

    // The host's environment (cargo sets plenty) never reaches the guest.
    let env = call("probe.env", json!({})).unwrap();
    assert_eq!(env["vars"], json!([]), "no environment");
    assert_eq!(env["args"], json!([]), "no arguments");

    let stdin = call("probe.stdin", json!({}));
    assert!(
        matches!(stdin, Ok(ref v) if v["bytes"] == 0) || stdin.is_err(),
        "stdin is closed: {stdin:?}"
    );
}

/// `rows` fresh entity ids, as a system's batch.
fn rows(rows: usize) -> concordia_script_protocol::Batch {
    use concordia_core::id::{DeterministicIdGen, IdSource};
    let mut ids = DeterministicIdGen::new(7);
    concordia_script_protocol::Batch {
        ids: (0..rows).map(|_| ids.next_id().unwrap()).collect(),
        ..Default::default()
    }
}

#[test]
fn plugin_systems_fault_cleanly_and_cannot_invoke() {
    let tick = TickContext {
        tick: 1,
        dt: 1.0 / 60.0,
        time: 0.0,
        seed: 1,
    };
    let with_fuel = |per_run: u64, per_row: u64| {
        let config = WasmConfig {
            fuel: Some(concordia_script_wasm::Fuel { per_run, per_row }),
            ..WasmConfig::default()
        };
        WasmBackend::new(config)
            .unwrap()
            .load_plugin(
                &fixture("evolve_probe_guest"),
                PluginConfig::new(".", Policy::none(id(PROBE))),
            )
            .unwrap()
    };

    // A runaway system is an out-of-fuel fault, not a trap.
    let plugin = probe(grants("api.read = true\napi.mutate = true"));
    let spin = plugin.run("concordia.probe.spin", &tick, &rows(1)).result;
    assert_eq!(spin, Err(ScriptFault::OutOfFuel(OUT_OF_FUEL.into())));

    // The budget grows with the batch: 64 rows of burn need far more than the per-run fuel.
    let none_per_row = with_fuel(10_000_000, 0);
    let burn = none_per_row
        .run("concordia.probe.burn", &tick, &rows(64))
        .result;
    assert_eq!(burn, Err(ScriptFault::OutOfFuel(OUT_OF_FUEL.into())));
    assert!(
        none_per_row
            .run("concordia.probe.burn", &tick, &rows(1))
            .result
            .is_ok()
    );
    let per_row = with_fuel(10_000_000, 10_000_000);
    assert!(
        per_row
            .run("concordia.probe.burn", &tick, &rows(64))
            .result
            .is_ok()
    );

    // Delivered signals count as rows too: 64 pokes to no matched entity.
    let mut pokes = rows(0);
    pokes.signals.push(concordia_script_protocol::SignalColumn {
        name: "concordia.probe.Poke".into(),
        targets: rows(64).ids,
        data: Vec::new(),
    });
    let starved = none_per_row
        .run("concordia.probe.burn", &tick, &pokes)
        .result;
    assert_eq!(starved, Err(ScriptFault::OutOfFuel(OUT_OF_FUEL.into())));
    let fed = per_row.run("concordia.probe.burn", &tick, &pokes).result;
    assert!(fed.is_ok(), "{fed:?}");

    // Systems change the world through their output, never through api-invoke.
    let invoke = plugin.run("concordia.probe.invoke", &tick, &rows(1)).result;
    assert!(
        matches!(invoke, Err(ScriptFault::Returned(ref m)) if m.contains("available only to plugin methods")),
        "{invoke:?}"
    );
}

/// A host that keeps `HostApi::mutates`' default.
#[derive(Default)]
struct Plain(Vec<(String, Value)>);

impl HostApi for Plain {
    fn invoke(&mut self, method: &str, params: Value) -> Result<Value, PluginError> {
        self.0.push((method.to_owned(), params));
        Ok(json!({}))
    }

    fn log(&mut self, _: &str) {}
}

#[test]
fn a_host_without_mutates_counts_every_method_as_mutating() {
    assert_eq!(Plain::default().mutates("scene.info"), None);
    let call = |plugin: &PluginComponent, host: &mut Plain| {
        plugin.call_method(
            "probe.call",
            &json!({"method": "scene.info", "params": {}}),
            host,
        )
    };
    let mut host = Plain::default();
    let reader = probe(grants(r#"api.read = ["scene.*"]"#));
    assert_eq!(
        call(&reader, &mut host),
        Err(denied("api.mutate", Some("scene.info")))
    );
    assert!(host.0.is_empty());
    let writer = probe(grants(r#"api.mutate = ["scene.*"]"#));
    call(&writer, &mut host).unwrap();
    assert_eq!(host.0[0].1["actor"], "plugin:concordia.probe");
}

#[test]
fn previous_minor_plugin_reaches_api_invoke() {
    // 0.1 → 0.2 has no import differences yet (0.2 doesn't exist); this pins that a 0.1
    // component's api-invoke still goes through the gate on a 0.2 host.
    let mut config = PluginConfig::new(
        ".",
        Policy::new(id(PROBE), grants(r#"api.read = ["scene.*"]"#)),
    );
    config.world = WorldVersion::speaking(Version::new(0, 2, 0));
    let plugin = WasmBackend::new(WasmConfig::default())
        .unwrap()
        .load_plugin(&fixture("evolve_probe_guest"), config)
        .unwrap();
    let mut host = Recorder::engine_like();
    assert!(probe_call(&plugin, &mut host, "scene.info").is_ok());
    assert_eq!(
        probe_call(&plugin, &mut host, "entity.spawn"),
        Err(denied("api.mutate", Some("entity.spawn")))
    );
    let seen: Vec<_> = host.calls.iter().map(|(m, _)| m.as_str()).collect();
    assert_eq!(seen, ["scene.info"]);
}
