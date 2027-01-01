//! Process modules (M6 6.7b): an out-of-process gen provider declared in `evolve.toml` runs
//! through `concordia-gen`'s one `[[gen.plugin]]` runner, after the D3 approval gate.

use std::path::{Path, PathBuf};

use concordia_evolve::{
    ApprovalReason, HostError, LockEntry, Lockfile, ModuleKind, PluginDir, PluginManifest,
    PluginSource, approve, content_hash, process_providers,
};
use concordia_gen::{ContentProvider, GenContext, GenKind};
use serde_json::json;
use tempfile::TempDir;

const ID: &str = "acme.echo";

fn echo_script() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../concordia-gen/tests/fixtures/plugin/echo_plugin.py")
}

const MANIFEST: &str = r#"[plugin]
id = "acme.echo"
version = "0.1.0"
concordia = ">=0.0.0"
evolve_api = "^0.1"
license = "MIT OR Apache-2.0"
description = "Echoes its request's text into a file."

[[module]]
kind = "process"
path = "bin/echo_plugin.py"
targets = ["tool", "editor"]
launcher = ["python3", "-I"]
timeout_s = 30
gen = { id = "echo", kind = "texture", extensions = ["txt"] }

[provides]
gen_providers = ["echo"]
"#;

/// A plugin folder holding the echo process provider.
fn plugin() -> TempDir {
    plugin_with(MANIFEST, &[])
}

/// A plugin folder with `manifest`, the echo script and `files` (plugin-relative path, text).
fn plugin_with(manifest: &str, files: &[(&str, &str)]) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("bin")).unwrap();
    std::fs::copy(echo_script(), dir.path().join("bin/echo_plugin.py")).unwrap();
    std::fs::write(dir.path().join("evolve.toml"), manifest).unwrap();
    for (rel, text) in files {
        std::fs::write(dir.path().join(rel), text).unwrap();
    }
    dir
}

/// Runs `provider` with `request` in a fresh project.
fn run(
    provider: &concordia_gen::PluginProvider,
    request: serde_json::Value,
) -> Result<concordia_gen::Generated, concordia_gen::GenError> {
    let project = tempfile::tempdir().unwrap();
    provider.generate(&request, 1, &GenContext::new(project.path()))
}

/// `dir` locked at its current hash, approved by a human when `approved`.
fn lock(dir: &Path, approved: bool) -> Lockfile {
    let opened = PluginDir::open(dir).unwrap();
    let mut lock = Lockfile::default();
    lock.upsert(LockEntry::new(
        &opened.manifest,
        PluginSource::Path("plugins/echo".into()),
        content_hash(dir).unwrap(),
        Default::default(),
    ));
    if approved {
        approve(&mut lock, opened.id(), "human:ada", "2026-12-06T00:00:00Z").unwrap();
    }
    lock
}

fn providers(dir: &Path, lock: &Lockfile) -> Result<Vec<concordia_gen::PluginProvider>, HostError> {
    process_providers(&PluginDir::open(dir).unwrap(), lock)
}

/// The module's provider is the `[[gen.plugin]]` runner's: JSON on stdin, the file it writes,
/// its stdout's `info`; not procedural; its declared id, kind and extensions.
#[test]
fn process_module_runs_through_the_gen_plugin_runner() {
    let dir = plugin();
    let manifest = PluginManifest::parse(MANIFEST).unwrap();
    assert_eq!(manifest.modules[0].kind, ModuleKind::Process);
    let providers = providers(dir.path(), &lock(dir.path(), true)).unwrap();
    let [echo] = providers.as_slice() else {
        panic!("one provider: {providers:?}")
    };
    assert_eq!(echo.id(), "echo");
    assert_eq!(echo.kind(), GenKind::texture);
    assert_eq!(echo.extensions(), ["txt"]);
    assert!(!echo.procedural());
    let project = tempfile::tempdir().unwrap();
    let out = echo
        .generate(
            &json!({"text": "hello"}),
            9,
            &GenContext::new(project.path()),
        )
        .unwrap();
    assert_eq!(out.bytes, b"hello");
    assert_eq!(out.info, json!({"bytes": 5, "seed": 9}));
}

/// A failing process names the plugin, its provider, the exit code and its stderr.
#[test]
fn process_module_failure_is_reported_with_the_plugin_id() {
    let dir = plugin();
    let providers = providers(dir.path(), &lock(dir.path(), true)).unwrap();
    let project = tempfile::tempdir().unwrap();
    let err = providers[0]
        .generate(&json!({"fail": true}), 0, &GenContext::new(project.path()))
        .unwrap_err()
        .to_string();
    for part in [ID, "echo", "exited with 3", "asked to fail"] {
        assert!(err.contains(part), "{part:?} in {err}");
    }
}

/// Without a human approval of the plugin's content hash nothing runs, and the refusal is the
/// native host's, with the approve line.
#[test]
fn unapproved_process_module_is_not_run() {
    let dir = plugin();
    for lock in [Lockfile::default(), lock(dir.path(), false)] {
        let err = providers(dir.path(), &lock).unwrap_err();
        assert!(matches!(err, HostError::NotApproved { .. }), "{err}");
        let api = err.to_api_error();
        assert!(
            api.data
                .suggestions
                .iter()
                .any(|s| s == &format!("concordia plugin approve {ID}")),
            "{api:?}"
        );
    }
}

/// Changing the script the module runs changes the content hash: refused until re-approved.
#[test]
fn changed_process_executable_needs_reapproval() {
    let dir = plugin();
    let mut lock = lock(dir.path(), true);
    providers(dir.path(), &lock).expect("approved");
    let script = dir.path().join("bin/echo_plugin.py");
    let text = std::fs::read_to_string(&script).unwrap();
    std::fs::write(&script, text + "\n# changed\n").unwrap();
    let err = providers(dir.path(), &lock).unwrap_err();
    assert!(
        matches!(
            err,
            HostError::NotApproved {
                reason: ApprovalReason::HashChanged { .. },
                ..
            }
        ),
        "{err}"
    );
    let opened = PluginDir::open(dir.path()).unwrap();
    lock.upsert(LockEntry::new(
        &opened.manifest,
        PluginSource::Path("plugins/echo".into()),
        content_hash(dir.path()).unwrap(),
        Default::default(),
    ));
    approve(&mut lock, opened.id(), "human:ada", "2026-12-06T00:00:01Z").unwrap();
    providers(dir.path(), &lock).expect("re-approved");
}

/// The lock records a process module's launcher, args, timeout and provider, and reads back.
#[test]
fn process_module_lock_row_roundtrips() {
    let dir = plugin();
    let lock = lock(dir.path(), true);
    let text = lock.to_text();
    assert!(
        text.contains(r#"launcher = ["python3", "-I"]"#)
            && text.contains(r#"gen = { extensions = ["txt"], id = "echo", kind = "texture" }"#),
        "{text}"
    );
    assert_eq!(Lockfile::parse(&text).unwrap().to_text(), text);
}

/// A process that outlives `timeout_s` is stopped, and the error names the plugin.
#[test]
fn process_module_timeout_names_the_plugin() {
    let manifest = MANIFEST
        .replace("bin/echo_plugin.py", "bin/sleep.py")
        .replace("timeout_s = 30", "timeout_s = 1");
    let dir = plugin_with(
        &manifest,
        &[("bin/sleep.py", "import time\ntime.sleep(30)\n")],
    );
    let providers = providers(dir.path(), &lock(dir.path(), true)).unwrap();
    let started = std::time::Instant::now();
    let err = run(&providers[0], json!({"text": "x"}))
        .unwrap_err()
        .to_string();
    assert!(
        started.elapsed() < std::time::Duration::from_secs(20),
        "stopped early"
    );
    assert!(
        err.contains(ID) && err.contains("timed out after 1 s"),
        "{err}"
    );
}

/// The command is `launcher…, <plugin>/<path>, args…`, in that order.
#[test]
fn process_module_command_is_launcher_then_path_then_args() {
    // `python3 -I -c <code> <path> <args>`: Python sees `["-c", path, args…]`.
    let code = "import json,sys; job=json.load(sys.stdin); open(job['out'],'w').write(json.dumps(sys.argv))";
    let manifest = MANIFEST.replace(
        r#"launcher = ["python3", "-I"]"#,
        &format!("launcher = [\"python3\", \"-I\", \"-c\", {code:?}]\nargs = [\"--one\", \"two\"]"),
    );
    let dir = plugin_with(&manifest, &[]);
    let providers = providers(dir.path(), &lock(dir.path(), true)).unwrap();
    let out = run(&providers[0], json!({})).unwrap();
    let argv: Vec<String> = serde_json::from_slice(&out.bytes).unwrap();
    let path = dir.path().join("bin/echo_plugin.py");
    assert_eq!(argv, ["-c", path.to_str().unwrap(), "--one", "two"]);
}

/// M6 review S9: the program runs in its plugin's folder, not the engine's.
#[test]
fn process_module_runs_in_the_plugin_folder() {
    let code =
        "import json,sys,os; job=json.load(sys.stdin); open(job['out'],'w').write(os.getcwd())";
    let manifest = MANIFEST.replace(
        r#"launcher = ["python3", "-I"]"#,
        &format!("launcher = [\"python3\", \"-I\", \"-c\", {code:?}]"),
    );
    let dir = plugin_with(&manifest, &[]);
    let providers = providers(dir.path(), &lock(dir.path(), true)).unwrap();
    let out = run(&providers[0], json!({})).unwrap();
    let real = std::fs::canonicalize(dir.path()).unwrap();
    assert_eq!(
        String::from_utf8(out.bytes).unwrap(),
        real.to_str().unwrap()
    );
}

/// Each process module is its own provider.
#[test]
fn every_process_module_is_a_provider() {
    let manifest = MANIFEST.replace(
        "[provides]",
        "[[module]]\nkind = \"process\"\npath = \"bin/echo_plugin.py\"\ntargets = [\"tool\"]\n\
         launcher = [\"python3\", \"-I\"]\ngen = { id = \"echo-two\", kind = \"sfx\", extensions = [\"wav\"] }\n\n[provides]",
    );
    let dir = plugin_with(&manifest, &[]);
    let providers = providers(dir.path(), &lock(dir.path(), true)).unwrap();
    let ids: Vec<(&str, GenKind)> = providers.iter().map(|p| (p.id(), p.kind())).collect();
    assert_eq!(
        ids,
        [("echo", GenKind::texture), ("echo-two", GenKind::sfx)]
    );
}

/// A kind `concordia-gen` doesn't have is an error naming the plugin and provider, never a
/// fallback kind.
#[test]
fn unknown_gen_kind_is_an_error() {
    let manifest = MANIFEST.replace("kind = \"texture\"", "kind = \"hologram\"");
    let dir = plugin_with(&manifest, &[]);
    let err = providers(dir.path(), &lock(dir.path(), true)).unwrap_err();
    assert!(matches!(err, HostError::Descriptor { .. }), "{err}");
    let text = err.to_string();
    assert!(
        text.contains(ID) && text.contains("echo") && text.contains("hologram"),
        "{text}"
    );
}
