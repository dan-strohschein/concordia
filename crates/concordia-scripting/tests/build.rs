//! Build & Reload (ADR-0384; M18 18.22): `script.build` runs the project's cargo on a module's
//! crate without blocking the engine, reports compiler errors by project path, copies a good
//! build to the module's file and tries to load it. Builds a tiny no-dependency crate, so it
//! needs only `cargo` and the `wasm32-wasip2` target.

use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use concordia_api::{ApiErrorKind, Engine, EngineConfig};
use concordia_core::id::SessionId;
use concordia_scripting::{ScriptEntry, ScriptKind, ScriptsConfig, ScriptsModule};
use serde_json::{Value, json};

const CARGO_TOML: &str = "[package]\nname = \"tiny\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[lib]\ncrate-type = [\"cdylib\"]\n\n[workspace]\n";

struct Project {
    dir: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
    events: Arc<Mutex<Vec<Value>>>,
}

fn project(lib_rs: &str) -> Project {
    let dir = tempfile::tempdir().unwrap();
    let crate_dir = dir.path().join("scripts/tiny");
    std::fs::create_dir_all(crate_dir.join("src")).unwrap();
    std::fs::write(crate_dir.join("Cargo.toml"), CARGO_TOML).unwrap();
    std::fs::write(crate_dir.join("src/lib.rs"), lib_rs).unwrap();
    let mut config = ScriptsConfig::for_project(dir.path(), 1);
    config.modules = vec![
        ScriptEntry {
            kind: ScriptKind::Wasm,
            path: dir.path().join("build/tiny.wasm"),
            // A `src/` source, as native modules give one: the build finds the crate above it.
            source: Some(crate_dir.join("src")),
        },
        ScriptEntry {
            kind: ScriptKind::Wasm,
            path: dir.path().join("build/prebuilt.wasm"),
            source: None,
        },
    ];
    let mut engine_config = EngineConfig::new(dir.path());
    engine_config.threads = NonZeroUsize::MIN;
    engine_config.modules = vec![Arc::new(ScriptsModule::new(config))];
    let mut engine = Engine::new(engine_config).unwrap();
    let session = engine.open_session();
    let events = Arc::new(Mutex::new(Vec::new()));
    let sink = events.clone();
    engine.set_event_sink(session, Box::new(move |v| sink.lock().unwrap().push(v)));
    let mut p = Project {
        dir,
        engine,
        session,
        events,
    };
    p.call(
        "session.open",
        json!({"client": "test", "actor": "human:test"}),
    )
    .unwrap();
    p.call("events.subscribe", json!({"topics": ["build"]}))
        .unwrap();
    p
}

impl Project {
    fn call(&mut self, method: &str, params: Value) -> Result<Value, concordia_api::ApiError> {
        self.engine.call(self.session, method, params)
    }

    /// Polls until the `finished` build event arrives (a cold build of a tiny crate is seconds).
    fn finished(&mut self) -> Value {
        let deadline = Instant::now() + Duration::from_secs(300);
        loop {
            self.engine.poll(Instant::now());
            let done = self
                .events
                .lock()
                .unwrap()
                .iter()
                .find(|e| e["params"]["event"] == "finished")
                .cloned();
            if let Some(event) = done {
                return event["params"].clone();
            }
            assert!(Instant::now() < deadline, "the build never finished");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn path(&self, rel: &str) -> std::path::PathBuf {
        self.dir.path().join(rel)
    }
}

fn toolchain() -> bool {
    std::process::Command::new(concordia_scripting_cargo())
        .args(["--version"])
        .output()
        .is_ok_and(|o| o.status.success())
}

fn concordia_scripting_cargo() -> std::path::PathBuf {
    std::env::var_os("CARGO").map_or_else(|| "cargo".into(), Into::into)
}

#[test]
fn a_compile_error_comes_back_by_project_path_and_nothing_is_copied() {
    if !toolchain() {
        eprintln!("skipped: no cargo");
        return;
    }
    let mut p = project("pub fn speed() -> f32 {\n    missing_value\n}\n");
    let started = p
        .call("script.build", json!({"path": "scripts/tiny/src/lib.rs"}))
        .unwrap();
    assert_eq!(started["module"], "build/tiny.wasm");
    let first = p.events.lock().unwrap()[0]["params"].clone();
    assert_eq!(first["event"], "started");
    assert_eq!(first["module"], "build/tiny.wasm");

    let done = p.finished();
    assert_eq!(done["ok"], false, "{done}");
    assert_eq!(done["reloaded"], false);
    let errors: Vec<&Value> = done["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["severity"] == "error")
        .collect();
    assert!(!errors.is_empty(), "{done}");
    assert_eq!(errors[0]["path"], "scripts/tiny/src/lib.rs");
    assert_eq!(errors[0]["line"], 2);
    assert!(!p.path("build/tiny.wasm").exists());
    // The build left its output under .concordia, not in the crate.
    assert!(!p.path("scripts/tiny/target").exists());
}

#[test]
fn a_good_build_is_copied_to_the_module_file_and_loaded() {
    if !toolchain() {
        eprintln!("skipped: no cargo");
        return;
    }
    let mut p = project("#[unsafe(no_mangle)]\npub extern \"C\" fn speed() -> f32 {\n    4.0\n}\n");
    p.call("script.build", json!({"path": "scripts/tiny/Cargo.toml"}))
        .unwrap();
    // One build at a time.
    let again = p.call("script.build", json!({"path": "scripts/tiny/src/lib.rs"}));
    assert_eq!(again.unwrap_err().kind, ApiErrorKind::ScriptFailed);
    let modules = p.call("script.modules", json!({})).unwrap();
    assert_eq!(modules["building"], "build/tiny.wasm");

    let done = p.finished();
    assert_eq!(done["ok"], true, "{done}");
    assert!(p.path("build/tiny.wasm").exists());
    // A plain core module isn't a Concordia component, so the load fails and says so.
    assert_eq!(done["reloaded"], false);
    assert!(
        done["error"]
            .as_str()
            .unwrap_or_default()
            .contains("reload failed"),
        "{done}"
    );
    assert_eq!(
        p.call("script.modules", json!({})).unwrap()["building"],
        Value::Null
    );
}

#[test]
fn only_files_of_a_module_with_a_source_folder_build() {
    let mut p = project("");
    for (path, kind) in [
        ("notes/readme.md", ApiErrorKind::ScriptFailed),
        ("build/prebuilt.wasm", ApiErrorKind::ScriptFailed),
        ("../escape.rs", ApiErrorKind::InvalidParams),
        ("", ApiErrorKind::InvalidParams),
    ] {
        let err = p.call("script.build", json!({"path": path})).unwrap_err();
        assert_eq!(err.kind, kind, "{path}: {}", err.message);
    }
    let modules = p.call("script.modules", json!({})).unwrap();
    let listed: Vec<(&str, &str, Value)> = modules["modules"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            (
                m["path"].as_str().unwrap(),
                m["kind"].as_str().unwrap(),
                m["source"].clone(),
            )
        })
        .collect();
    assert_eq!(
        listed,
        [
            ("build/tiny.wasm", "wasm", json!("scripts/tiny/src")),
            ("build/prebuilt.wasm", "wasm", Value::Null),
        ]
    );
    assert!(
        modules["modules"][0]["error"].is_string(),
        "never built, so it failed to load"
    );
    assert_eq!(
        modules["modules"][0]["crate_dir"], "scripts/tiny",
        "the crate above `src/`"
    );
}
