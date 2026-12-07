//! M6 live gate (`just gate-live M6`): outcome checks for a real Claude Code session that writes
//! a WASM plugin from the template, builds and adds it, enables it live over MCP and calls its
//! tool. Asserts outcomes, never transcripts: the plugin is locked at its built content, loads in
//! a fresh engine and answers `dice.double`; the served engine logged the plugin's own line for
//! the prompt's number (so the tool ran over MCP); the agent reported what the tool returned; and
//! no API key reached the agent.
//!
//! Reads the agent's project (`M6_LIVE_PROJECT`), the `claude -p --output-format json` result
//! (`M6_LIVE_RESULT`), the MCP server's log (`M6_LIVE_LOG`), the names of the variables in the
//! agent's environment (`M6_LIVE_ENV`) and the prompt's number (`M6_LIVE_NONCE`).

use std::path::PathBuf;

use concordia_api::Engine;
use concordia_evolve::{Lockfile, PluginId, content_hash};
use serde_json::{Value, json};

/// The plugin the prompt asks for.
const ID: &str = "acme.dice";

fn env_path(var: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("set {var} (run via `just gate-live M6`)"))
}

fn read(var: &str) -> String {
    let path = env_path(var);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// The prompt's number.
fn nonce() -> u64 {
    let text = std::env::var("M6_LIVE_NONCE").expect("set M6_LIVE_NONCE");
    text.trim().parse().expect("a number")
}

/// The plugin is in `[plugins]` and `evolve.lock`, locked at the content on disk (built, then
/// added), with nothing granted.
fn assert_locked(project: &std::path::Path) {
    let toml = std::fs::read_to_string(project.join("concordia.toml")).unwrap();
    assert!(
        toml.contains(&format!("\"{ID}\"")),
        "[plugins] lists {ID}: {toml}"
    );
    let lock =
        Lockfile::parse(&std::fs::read_to_string(project.join("evolve.lock")).unwrap()).unwrap();
    let entry = lock.get(&PluginId::new(ID).unwrap()).expect("locked");
    let dir = project.join("plugins").join(ID);
    assert_eq!(
        entry.hash,
        content_hash(&dir).unwrap(),
        "locked at its built content"
    );
    assert_eq!(
        serde_json::to_value(&entry.grants).unwrap(),
        json!({}),
        "nothing granted"
    );
}

/// A fresh engine on a copy of the project loads the plugin, which doubles `n`.
fn assert_doubles(project: &std::path::Path, n: u64) {
    let dir = tempfile::tempdir().unwrap();
    concordia_tests::copy_project_skipping(project, dir.path(), &[".concordia", "target"]).unwrap();
    let config = concordia_app::Project::load(dir.path())
        .unwrap()
        .engine_config()
        .unwrap();
    let mut engine = Engine::new(config).unwrap();
    let session = engine.open_session();
    let listed = engine.call(session, "plugin.list", json!({})).unwrap();
    let row = listed["plugins"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == ID)
        .cloned();
    let row = row.unwrap_or_else(|| panic!("{ID} listed: {listed}"));
    assert_eq!(row["loaded"], true, "{row}");
    let out = engine
        .call(session, "dice.double", json!({"n": n}))
        .unwrap();
    assert_eq!(out["value"], json!(2 * n), "{out}");
}

/// Live check: a WASM plugin from the template, enabled live and used over MCP.
#[test]
#[ignore = "live gate checker: run via `just gate-live M6`"]
fn m6_live_agent_writes_enables_and_uses_a_wasm_plugin() {
    let env = read("M6_LIVE_ENV");
    let keys: Vec<&str> = env
        .lines()
        .filter(|n| n.ends_with("_API_KEY") || n.ends_with("_AUTH_TOKEN"))
        .collect();
    assert!(keys.is_empty(), "no API key reaches the agent: {keys:?}");
    let n = nonce();
    let project = env_path("M6_LIVE_PROJECT");
    assert_locked(&project);
    assert_doubles(&project, n);

    let log = read("M6_LIVE_LOG");
    let line = format!("acme.dice doubled {n}");
    let logged = log
        .lines()
        .any(|l| l.contains(&line) && l.contains(&format!("plugin:{ID}")));
    assert!(
        logged,
        "the served engine ran the plugin's method for {n} (its log line)"
    );

    let result: Value = serde_json::from_str(&read("M6_LIVE_RESULT")).expect("claude's JSON");
    let text = result["result"].as_str().unwrap_or_default();
    let want = format!("RESULT: dice_double({n}) = {}", 2 * n);
    assert!(
        text.contains(&want),
        "the agent reports what the tool returned: {text}"
    );
}
