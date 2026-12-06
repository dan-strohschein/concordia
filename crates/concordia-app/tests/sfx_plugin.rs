//! Sfx and process plugins in a real project (M6 6.7b): without `[plugins]`, `gen.run` makes the
//! same sound effects as before; an approved process plugin serves `gen.run` through
//! `concordia-gen`'s one runner. The process tests need `python3`.

use std::collections::BTreeMap;
use std::path::Path;

use concordia_api::{ApiError, Engine};
use concordia_app::Project;
use concordia_assets::Sidecar;
use concordia_core::id::SessionId;
use concordia_evolve::{LockEntry, Lockfile, PluginDir, PluginSource, approve, content_hash};
use concordia_gen::{ContentProvider, GenContext};
use serde_json::{Value, json};

/// BLAKE3 of `{"preset": "explosion"}` at seed 3, as `concordia-gen` made it before M6.
const EXPLOSION_SEED_3: &str = "e58b2f67ae2f2cc8f2f2c0591489abc2c5b08050ad3680d82b77f48496b5b9c8";

struct Rig {
    dir: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
}

impl Rig {
    /// The engine of the project in `dir`, with a session as `agent:test` and an open scene.
    fn new(dir: tempfile::TempDir) -> Self {
        let config = Project::load(dir.path()).unwrap().engine_config().unwrap();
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
            json!({"path": "scenes/a.scene.ron", "name": "A"}),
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

    fn bytes(&self, rel: &str) -> Vec<u8> {
        std::fs::read(self.dir.path().join(rel)).unwrap()
    }
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// A project with `[assets]`, `[gen]` and `extra` (e.g. a `[plugins]` table).
fn project(extra: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    write(
        dir.path(),
        "concordia.toml",
        &format!("[project]\nname = \"p\"\n\n[assets]\n\n[gen]\n{extra}"),
    );
    dir
}

/// With no `[plugins]`, the built-in `sfx` provider makes the same bytes, provenance and info as
/// before M6, and there is no plugins module.
#[test]
fn project_without_plugins_generates_sfx_byte_identically() {
    let mut rig = Rig::new(project(""));
    let request = json!({"preset": "explosion"});
    let out = rig.ok(
        "gen.run",
        json!({"provider": "sfx", "request": request, "seed": 3, "path": "assets/sfx/boom.wav"}),
    );
    let bytes = rig.bytes("assets/sfx/boom.wav");
    let direct = concordia_gen::sfx::SfxProvider
        .generate(&request, 3, &GenContext::new(rig.dir.path()))
        .unwrap();
    assert_eq!(bytes, direct.bytes, "the built-in provider's bytes");
    assert_eq!(
        blake3::hash(&bytes).to_hex().to_string(),
        EXPLOSION_SEED_3,
        "the bytes from before M6"
    );
    assert_eq!(out["info"], direct.info);
    let sidecar = Sidecar::read(&Sidecar::path_for(
        &rig.dir.path().join("assets/sfx/boom.wav"),
    ))
    .unwrap();
    let provenance = sidecar.provenance.expect("provenance");
    assert_eq!(
        (
            provenance.provider.as_str(),
            provenance.provider_version,
            provenance.seed
        ),
        ("sfx", 1, 3)
    );
    assert_eq!(
        provenance.inputs_hash,
        concordia_gen::inputs_hash("sfx", 1, &request, 3, &[])
    );
    let missing = rig.call("plugin.list", json!({})).unwrap_err();
    assert!(
        missing.message.contains("plugin.list"),
        "no plugins module without [plugins]: {missing:?}"
    );
}

const ECHO_ID: &str = "acme.echo";

const ECHO_MANIFEST: &str = r#"[plugin]
id = "acme.echo"
version = "2.1.0"
concordia = "*"
evolve_api = "^0.1"
license = "MIT"
description = "Echoes its request's text into a file."

[[module]]
kind = "process"
path = "bin/echo_plugin.py"
targets = ["tool", "editor"]
launcher = ["python3", "-I"]
gen = { id = "echo", kind = "texture", extensions = ["ron"] }
"#;

/// A project listing the echo process plugin, enabled, approved when `approved`.
fn echo_project(approved: bool) -> tempfile::TempDir {
    let dir = project("\n[plugins]\n\"acme.echo\" = { path = \"plugins/echo\" }\n");
    let root = dir.path();
    write(root, "plugins/echo/evolve.toml", ECHO_MANIFEST);
    let script = concordia_tests::repo_root()
        .join("crates/concordia-gen/tests/fixtures/plugin/echo_plugin.py");
    write(
        root,
        "plugins/echo/bin/echo_plugin.py",
        &std::fs::read_to_string(script).unwrap(),
    );
    let plugin = PluginDir::open(&root.join("plugins/echo")).unwrap();
    let mut lock = Lockfile::default();
    lock.insert(LockEntry::new(
        &plugin.manifest,
        PluginSource::Path("plugins/echo".into()),
        content_hash(&root.join("plugins/echo")).unwrap(),
        BTreeMap::new(),
    ));
    if approved {
        approve(&mut lock, plugin.id(), "human:ada", "2026-12-06T00:00:00Z").unwrap();
    }
    write(root, "evolve.lock", &lock.to_text());
    dir
}

fn provider_ids(rig: &mut Rig) -> Vec<String> {
    let list = rig.ok("gen.list", json!({}));
    list["providers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap().to_owned())
        .collect()
}

/// An approved process plugin's provider is listed and `gen.run` runs it through the runner:
/// the program's file and its `info`, with provenance under the plugin's semver major.
#[test]
fn enabled_process_plugin_serves_gen_run() {
    let mut rig = Rig::new(echo_project(true));
    assert!(provider_ids(&mut rig).contains(&"echo".to_owned()));
    // The file must import, so the echo writes a material.
    let material =
        "(\n    base_color: (0.78, 0.76, 0.72, 1.0),\n    metallic: 0.0,\n    roughness: 0.9,\n)\n";
    let out = rig.ok(
        "gen.run",
        json!({"provider": "echo", "request": {"text": material}, "seed": 9, "path": "assets/echo.material.ron"}),
    );
    assert_eq!(rig.bytes("assets/echo.material.ron"), material.as_bytes());
    assert_eq!(out["info"], json!({"bytes": material.len(), "seed": 9}));
    rig.ok("plugin.disable", json!({"id": ECHO_ID}));
    assert!(!provider_ids(&mut rig).contains(&"echo".to_owned()));
}

/// An unapproved process plugin isn't loaded: no provider, and `plugin.list` says why.
#[test]
fn unapproved_process_plugin_is_not_loaded_in_the_engine() {
    let mut rig = Rig::new(echo_project(false));
    assert!(!provider_ids(&mut rig).contains(&"echo".to_owned()));
    let err = rig.call("plugin.enable", json!({"id": ECHO_ID}));
    let text = format!("{err:?}");
    assert!(
        text.contains(&format!("concordia plugin approve {ECHO_ID}")),
        "{text}"
    );
}

/// A script edited after the plugin loaded is not run: every run checks the approval.
#[test]
fn process_script_changed_after_load_is_refused_until_reapproved() {
    let mut rig = Rig::new(echo_project(true));
    let script = rig.dir.path().join("plugins/echo/bin/echo_plugin.py");
    let text = std::fs::read_to_string(&script).unwrap();
    std::fs::write(&script, text + "\n# changed\n").unwrap();
    let err = rig
        .call(
            "gen.run",
            json!({"provider": "echo", "request": {"text": "x"}, "path": "assets/x.material.ron"}),
        )
        .unwrap_err();
    assert!(
        err.message.contains(ECHO_ID) && err.message.contains("approve"),
        "{err:?}"
    );
    assert!(!rig.dir.path().join("assets/x.material.ron").exists());
}

/// A plugin whose modules need two hosts (process and WASM) is refused whole, never loaded
/// through one host with the other module silently ignored.
#[test]
fn mixed_kind_plugin_is_refused_not_partly_loaded() {
    let dir = echo_project(false);
    let root = dir.path();
    let mixed = format!(
        "{ECHO_MANIFEST}\n[[module]]\nkind = \"wasm\"\npath = \"build/echo.wasm\"\ntargets = [\"runtime\"]\n"
    );
    write(root, "plugins/echo/evolve.toml", &mixed);
    write(root, "plugins/echo/build/echo.wasm", "\0asm");
    let plugin = PluginDir::open(&root.join("plugins/echo")).unwrap();
    let mut lock = Lockfile::default();
    lock.insert(LockEntry::new(
        &plugin.manifest,
        PluginSource::Path("plugins/echo".into()),
        content_hash(&root.join("plugins/echo")).unwrap(),
        BTreeMap::new(),
    ));
    approve(&mut lock, plugin.id(), "human:ada", "2026-12-06T00:00:00Z").unwrap();
    write(root, "evolve.lock", &lock.to_text());

    let mut rig = Rig::new(dir);
    assert!(
        !provider_ids(&mut rig).contains(&"echo".to_owned()),
        "its process module didn't load alone"
    );
    let err = rig
        .call("plugin.enable", json!({"id": ECHO_ID}))
        .unwrap_err();
    for part in [
        ECHO_ID,
        "process",
        "wasm",
        "split it into one plugin per kind",
    ] {
        assert!(err.message.contains(part), "{part:?} in {err:?}");
    }
    assert!(!provider_ids(&mut rig).contains(&"echo".to_owned()));
}
