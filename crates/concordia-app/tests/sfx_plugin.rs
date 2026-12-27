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
    lock_echo(root, approved);
    dir
}

/// Locks the echo plugin as it is now in `root`, approved by a human when `approved`.
fn lock_echo(root: &Path, approved: bool) {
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
}

/// A material the fixed script writes whatever it is asked.
const FIXED_MATERIAL: &str =
    "(\n    base_color: (0.1, 0.2, 0.3, 1.0),\n    metallic: 1.0,\n    roughness: 0.25,\n)\n";

/// A process script that ignores its request and writes [`FIXED_MATERIAL`].
fn fixed_script() -> String {
    format!(
        "import json, sys\njob = json.load(sys.stdin)\nwith open(job[\"out\"], \"w\", newline=\"\\n\") as f:\n    \
         f.write({FIXED_MATERIAL:?})\nprint(json.dumps({{\"info\": {{\"script\": \"fixed\"}}}}))\n"
    )
}

/// `gen.run` of `provider`, asking it to write a material with `text`, into `path`.
fn run_material(rig: &mut Rig, provider: &str, path: &str) -> Value {
    let material =
        "(\n    base_color: (0.78, 0.76, 0.72, 1.0),\n    metallic: 0.0,\n    roughness: 0.9,\n)\n";
    rig.ok(
        "gen.run",
        json!({"provider": provider, "request": {"text": material}, "seed": 1, "path": path}),
    )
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

const SFX_PLUGIN: &str = "concordia.sfx";

/// Every Sfx preset at two seeds, plus a tuned request.
fn sfx_requests() -> Vec<(Value, u64)> {
    let presets = ["pickup", "hit", "jump", "explosion", "ui_click"];
    let mut requests: Vec<(Value, u64)> = presets
        .iter()
        .flat_map(|p| [(json!({"preset": p}), 3), (json!({"preset": p}), 7)])
        .collect();
    requests.push((
        json!({"preset": "jump", "pitch_sweep": 1.4, "duration_ms": 400}),
        5,
    ));
    requests
}

/// One `gen.run`: the bytes, the info and the provenance (provider, version, seed, inputs hash).
type Generated = (Vec<u8>, Value, (String, u32, u64, String));

/// What `gen.run` made for each request.
fn generate_all(rig: &mut Rig) -> Vec<Generated> {
    sfx_requests()
        .into_iter()
        .enumerate()
        .map(|(i, (request, seed))| {
            let path = format!("assets/sfx/s{i}.wav");
            let out = rig.ok(
                "gen.run",
                json!({"provider": "sfx", "request": request, "seed": seed, "path": path}),
            );
            let sidecar = Sidecar::read(&Sidecar::path_for(&rig.dir.path().join(&path))).unwrap();
            let p = sidecar.provenance.expect("provenance");
            (
                rig.bytes(&path),
                out["info"].clone(),
                (p.provider, p.provider_version, p.seed, p.inputs_hash),
            )
        })
        .collect()
}

/// `concordia.sfx`'s `plugin.list` row.
fn sfx_row(rig: &mut Rig) -> Value {
    let list = rig.ok("plugin.list", json!({}));
    list["plugins"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == SFX_PLUGIN)
        .cloned()
        .unwrap_or_else(|| panic!("{list}"))
}

/// With the first-party plugins enabled (as `concordia new` makes a project), the `sfx` provider
/// is the plugin's, and every preset gives the same bytes, info and provenance as before M6;
/// disabling the plugin falls back to the built-in, unchanged.
#[test]
fn sfx_suite_passes_unchanged_with_the_sfx_plugin_enabled() {
    let reference = generate_all(&mut Rig::new(project("")));
    let dir = project("");
    concordia_app::enable_first_party(dir.path(), "2026-12-06T00:00:00Z").unwrap();
    let mut rig = Rig::new(dir);
    let row = sfx_row(&mut rig);
    assert_eq!(row["loaded"], true, "{row}");
    assert_eq!(row["approval"], "approved", "{row}");
    let check = rig.ok("plugin.check", json!({}));
    assert!(
        !check.to_string().contains(SFX_PLUGIN),
        "no problems: {check}"
    );
    let ids = provider_ids(&mut rig);
    assert_eq!(
        ids.iter().filter(|id| *id == "sfx").count(),
        1,
        "the plugin's in place of the built-in: {ids:?}"
    );
    let enabled = generate_all(&mut rig);
    assert_eq!(
        blake3::hash(&enabled[6].0).to_hex().to_string(),
        EXPLOSION_SEED_3,
        "the explosion at seed 3 from before M6"
    );
    assert_eq!(
        enabled, reference,
        "byte for byte, with the same provenance"
    );

    rig.ok("plugin.disable", json!({"id": SFX_PLUGIN}));
    assert_eq!(sfx_row(&mut rig)["loaded"], false);
    assert!(
        provider_ids(&mut rig).contains(&"sfx".to_owned()),
        "the built-in is back"
    );
    assert_eq!(generate_all(&mut rig), reference, "the built-in, unchanged");
}

/// The `sfx` provider instance `gen` serves now.
fn serving_sfx(rig: &Rig) -> std::sync::Arc<dyn ContentProvider> {
    rig.engine
        .state::<concordia_gen::ProviderRegistry>()
        .and_then(|r| r.get("sfx"))
        .cloned()
        .expect("an sfx provider is registered")
}

/// `concordia.sfx` serves the same id as the built-in: enabling it replaces the built-in
/// instance, and every disable puts the built-in instance itself back, never the plugin's.
#[test]
fn toggling_the_sfx_plugin_leaves_the_built_in_sfx_provider_serving() {
    let dir = project("");
    concordia_app::enable_first_party(dir.path(), "2026-12-06T00:00:00Z").unwrap();
    let toml_path = dir.path().join("concordia.toml");
    let text = std::fs::read_to_string(&toml_path).unwrap();
    let id = concordia_evolve::PluginId::new(SFX_PLUGIN).unwrap();
    let mut entry = concordia_evolve::plugins_section(&text).unwrap()[&id].clone();
    entry.enabled = false;
    let text = concordia_evolve::with_plugin(&text, &id, &entry).unwrap();
    std::fs::write(&toml_path, text).unwrap();

    let mut rig = Rig::new(dir);
    assert_eq!(sfx_row(&mut rig)["loaded"], false);
    let built_in = serving_sfx(&rig);
    for round in 0..2 {
        rig.ok("plugin.enable", json!({"id": SFX_PLUGIN}));
        assert!(
            !std::sync::Arc::ptr_eq(&serving_sfx(&rig), &built_in),
            "round {round}: the plugin's provider serves while it is enabled"
        );
        rig.ok("plugin.disable", json!({"id": SFX_PLUGIN}));
        assert!(
            std::sync::Arc::ptr_eq(&serving_sfx(&rig), &built_in),
            "round {round}: the built-in serves again after disable"
        );
        let ids = provider_ids(&mut rig);
        assert_eq!(ids.iter().filter(|id| *id == "sfx").count(), 1, "{ids:?}");
    }
}

/// After the script changes, is approved again and the plugin reloads, `gen.run` runs the new
/// script.
#[test]
fn reloaded_process_plugin_runs_its_new_script() {
    let mut rig = Rig::new(echo_project(true));
    let root = rig.dir.path().to_owned();
    write(&root, "plugins/echo/bin/echo_plugin.py", &fixed_script());
    lock_echo(&root, true);
    rig.ok("plugin.reload", json!({"id": ECHO_ID}));
    let out = run_material(&mut rig, "echo", "assets/new.material.ron");
    assert_eq!(
        rig.bytes("assets/new.material.ron"),
        FIXED_MATERIAL.as_bytes()
    );
    assert_eq!(out["info"], json!({"script": "fixed"}));
}

/// A reload that changes the plugin's gen providers is refused: disable and enable it instead.
#[test]
fn reload_that_changes_the_gen_providers_is_refused() {
    let mut rig = Rig::new(echo_project(true));
    let root = rig.dir.path().to_owned();
    write(
        &root,
        "plugins/echo/evolve.toml",
        &ECHO_MANIFEST.replace("id = \"echo\"", "id = \"echo2\""),
    );
    lock_echo(&root, true);
    let err = rig
        .call("plugin.reload", json!({"id": ECHO_ID}))
        .unwrap_err();
    assert_eq!(
        err.kind,
        concordia_api::ApiErrorKind::NotPermitted,
        "{err:?}"
    );
    assert!(err.message.contains("disable and enable"), "{err:?}");
    let ids = provider_ids(&mut rig);
    assert!(
        ids.contains(&"echo".to_owned()) && !ids.contains(&"echo2".to_owned()),
        "{ids:?}"
    );
}

/// With two process modules, `gen.run` of each provider runs that module's own command.
#[test]
fn each_process_module_runs_its_own_command() {
    let dir = echo_project(true);
    let root = dir.path();
    let two = format!(
        "{ECHO_MANIFEST}\n[[module]]\nkind = \"process\"\npath = \"bin/fixed.py\"\n\
         targets = [\"tool\", \"editor\"]\nlauncher = [\"python3\", \"-I\"]\n\
         gen = {{ id = \"fixed\", kind = \"texture\", extensions = [\"ron\"] }}\n"
    );
    write(root, "plugins/echo/evolve.toml", &two);
    write(root, "plugins/echo/bin/fixed.py", &fixed_script());
    lock_echo(root, true);
    let mut rig = Rig::new(dir);
    let out = run_material(&mut rig, "fixed", "assets/fixed.material.ron");
    assert_eq!(
        rig.bytes("assets/fixed.material.ron"),
        FIXED_MATERIAL.as_bytes()
    );
    assert_eq!(out["info"], json!({"script": "fixed"}));
    let out = run_material(&mut rig, "echo", "assets/echo.material.ron");
    assert_ne!(
        rig.bytes("assets/echo.material.ron"),
        FIXED_MATERIAL.as_bytes()
    );
    assert_eq!(out["info"]["seed"], 1, "the echo script: {out}");
}
