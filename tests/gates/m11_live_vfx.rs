//! M11 live gate (`just gate-live M11`): outcome checks for a real Claude Code session in which
//! the VFX artist builds an effect over MCP ("a pickup sparkle readable at 10 m, under 0.3 ms
//! GPU"). Asserts outcomes, never transcripts: the effect file validates, an entity in the scene
//! plays it, and `vfx.stats` shows it within budget.
//!
//! Reads the agent's project (`M11_LIVE_PROJECT`), the `claude -p --output-format json` result
//! (`M11_LIVE_RESULT`) and the names of the variables in the agent's environment
//! (`M11_LIVE_ENV`). Written with the gate (11.0); 11.12 enabled the VFX artist it runs as, and
//! made the check play frames (counts come from the renderer) and read the per-pass GPU time.

use std::path::PathBuf;

use concordia_api::{Engine, EngineConfig};
use concordia_core::id::SessionId;
use serde_json::{Value, json};

/// Where the prompt asks for the scene.
const SCENE: &str = "scenes/pickup.scene.ron";
/// The prompt's GPU budget for the effect (ms).
const BUDGET_MS: f64 = 0.3;

fn env_path(var: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .unwrap_or_else(|| panic!("set {var} (run via `just gate-live M11`)"))
}

fn read(var: &str) -> String {
    let path = env_path(var);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// An engine on a copy of the agent's project (checking changes nothing it left behind).
struct Check {
    _dir: tempfile::TempDir,
    engine: Engine,
    session: SessionId,
}

impl Check {
    fn open() -> Self {
        let dir = tempfile::tempdir().unwrap();
        concordia_tests::copy_project(&env_path("M11_LIVE_PROJECT"), dir.path()).unwrap();
        let mut config = EngineConfig::new(dir.path());
        config.modules = concordia_app::Project::load(dir.path())
            .and_then(|p| p.modules())
            .unwrap();
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut check = Self {
            _dir: dir,
            engine,
            session,
        };
        check.ok(
            "session.open",
            json!({"client": "m11-live-check", "actor": "tool:m11-live-check"}),
        );
        check
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params)
            .unwrap_or_else(|e| panic!("{method}: {e:?}"))
    }
}

#[test]
#[ignore = "run via just gate-live M11"]
fn m11_live_vfx_artist_builds_an_effect() {
    let result: Value = serde_json::from_str(&read("M11_LIVE_RESULT")).unwrap();
    assert_eq!(result["is_error"], false, "the agent run failed: {result}");
    for name in read("M11_LIVE_ENV").lines() {
        assert!(
            !name.ends_with("_API_KEY") && !name.ends_with("_AUTH_TOKEN"),
            "the agent's environment had {name}"
        );
    }
    let mut check = Check::open();
    check.ok("scene.open", json!({"path": SCENE}));
    let rows = check.ok(
        "query.run",
        json!({"with": ["VfxEffect"], "select": ["VfxEffect"], "world": "edit"}),
    );
    let rows = rows["rows"].as_array().unwrap().clone();
    assert!(!rows.is_empty(), "an entity in {SCENE} plays an effect");
    let files = check.ok("project.files", json!({}));
    for row in &rows {
        let effect = row["components"]["VfxEffect"]["effect"].as_str().unwrap();
        let id = effect.trim_start_matches("asset:");
        let path = files["files"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["asset"].as_str() == Some(id))
            .and_then(|f| f["path"].as_str())
            .unwrap_or_else(|| panic!("{effect} is a file of the project"))
            .to_owned();
        let validated = check.ok("vfx.validate", json!({"path": path}));
        assert_eq!(validated["ok"], true, "{path} validates: {validated}");
    }
    // Two seconds of play, a tick and a frame at a time: the renderer simulates particles as it
    // draws (at most a few steps a frame) and reads their counts back two frames late.
    for _ in 0..120 {
        check.ok("sim.step", json!({"ticks": 1}));
        check.ok(
            "capture.screenshot",
            json!({"width": 96, "height": 54, "world": "play", "ui": false}),
        );
    }
    let stats = check.ok("vfx.stats", json!({}));
    assert!(
        stats["counts_frame"].is_u64(),
        "counts were read back: {stats}"
    );
    let instances = stats["instances"].as_array().cloned().unwrap_or_default();
    assert!(!instances.is_empty(), "vfx.stats sees the effect: {stats}");
    for instance in &instances {
        for emitter in instance["emitters"].as_array().cloned().unwrap_or_default() {
            let alive = emitter["alive"].as_u64().unwrap_or(0);
            assert!(alive > 0, "the effect is alive: {emitter}");
        }
    }
    // GPU time is per pass (11.11b): the scene's only effect is all of `sparx.*`; the project
    // times passes (`[render] perf_mode`, set by the gate's skeleton).
    let gpu = &stats["gpu_us"];
    let simulate = gpu["simulate"]
        .as_f64()
        .unwrap_or_else(|| panic!("the particle passes were timed: {stats}"));
    let ms = (simulate + gpu["sort"].as_f64().unwrap_or(0.0) + gpu["draw"].as_f64().unwrap_or(0.0))
        / 1000.0;
    assert!(ms <= BUDGET_MS, "within {BUDGET_MS} ms GPU: {stats}");
}
