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
    if let Err(why) = check_stats(&stats, BUDGET_MS) {
        panic!("{why}: {stats}");
    }
}

/// Holds a `vfx.stats` result to the gate: counts read back, every instance's emitters alive,
/// and the particle passes' GPU time within `budget_ms`. A required measurement that is missing
/// fails, naming it (never counted as 0).
fn check_stats(stats: &Value, budget_ms: f64) -> Result<(), String> {
    if !stats["counts_frame"].is_u64() {
        return Err("counts_frame missing: the particle counts were not read back".into());
    }
    let instances = stats["instances"].as_array().map_or(&[][..], Vec::as_slice);
    if instances.is_empty() {
        return Err("instances missing: vfx.stats sees no effect".into());
    }
    for instance in instances {
        check_emitters(instance)?;
    }
    let ms = particle_gpu_ms(&stats["gpu_us"])?;
    if ms > budget_ms {
        return Err(format!(
            "particle passes over budget: {ms:.3} ms GPU > {budget_ms} ms"
        ));
    }
    Ok(())
}

/// Every emitter of `instance` has counts read back and particles alive.
fn check_emitters(instance: &Value) -> Result<(), String> {
    let entity = &instance["entity"];
    let emitters = instance["emitters"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    if emitters.is_empty() {
        return Err(format!("emitters missing: instance {entity} has none"));
    }
    for emitter in emitters {
        let name = &emitter["name"];
        let alive = emitter["alive"].as_u64().ok_or_else(|| {
            format!("alive missing: emitter {name} of {entity}'s counts were not read back")
        })?;
        if alive == 0 {
            return Err(format!("emitter {name} of {entity} has no particles alive"));
        }
    }
    Ok(())
}

/// The particle passes' GPU time (ms) from `vfx.stats`' `gpu_us`. Perf mode times
/// `sparx.simulate` and `sparx.sort` every frame (the sort pass runs even when nothing sorts), so
/// both are required; `draw` is optional (always null: the sprites draw inside the forward pass)
/// and counted when present.
fn particle_gpu_ms(gpu_us: &Value) -> Result<f64, String> {
    let simulate = required_us(gpu_us, "simulate")?;
    let sort = required_us(gpu_us, "sort")?;
    let draw = match &gpu_us["draw"] {
        Value::Null => 0.0,
        _ => required_us(gpu_us, "draw")?,
    };
    Ok((simulate + sort + draw) / 1000.0)
}

/// `gpu_us.<pass>` (µs): an error naming it when it is missing, not a number or negative.
fn required_us(gpu_us: &Value, pass: &str) -> Result<f64, String> {
    let us = gpu_us[pass]
        .as_f64()
        .ok_or_else(|| format!("gpu_us.{pass} missing: the particle {pass} pass was not timed"))?;
    if us < 0.0 {
        return Err(format!("gpu_us.{pass} is negative ({us} µs)"));
    }
    Ok(us)
}

/// The checker on `vfx.stats` samples, without a window or a live session.
mod checker {
    use serde_json::{Value, json};

    use super::{BUDGET_MS, check_stats};

    /// A full sample: counts read back, one emitter alive, both passes timed (0.2 ms).
    fn complete() -> Value {
        json!({
            "counts_frame": 118,
            "gpu_us": {"simulate": 150.0, "sort": 50.0, "draw": null},
            "instances": [{
                "entity": 7,
                "effect": "asset:0b5c3f9e",
                "playing": true,
                "kernel_generation": 1,
                "reload": null,
                "emitters": [{
                    "name": "sparkle", "alive": 64, "capacity": 256,
                    "spawned": 300, "killed": 236, "dropped": 0
                }]
            }]
        })
    }

    fn fails_with(stats: &Value, expected: &str) {
        let why = check_stats(stats, BUDGET_MS).expect_err("the checker fails");
        assert!(why.contains(expected), "{why:?} names {expected:?}");
    }

    #[test]
    fn a_complete_sample_within_budget_passes() {
        assert_eq!(check_stats(&complete(), BUDGET_MS), Ok(()));
    }

    #[test]
    fn a_missing_sort_time_fails_naming_it() {
        let mut stats = complete();
        stats["gpu_us"].as_object_mut().unwrap().remove("sort");
        fails_with(
            &stats,
            "gpu_us.sort missing: the particle sort pass was not timed",
        );
        stats["gpu_us"]["sort"] = Value::Null;
        fails_with(&stats, "gpu_us.sort missing");
    }

    #[test]
    fn a_missing_simulate_time_fails_naming_it() {
        let mut stats = complete();
        stats["gpu_us"]["simulate"] = Value::Null;
        fails_with(
            &stats,
            "gpu_us.simulate missing: the particle simulate pass was not timed",
        );
    }

    #[test]
    fn an_over_budget_sample_fails() {
        let mut stats = complete();
        stats["gpu_us"]["sort"] = json!(160.0);
        fails_with(&stats, "over budget");
    }

    #[test]
    fn a_draw_time_is_optional_but_counted_when_present() {
        let mut stats = complete();
        stats["gpu_us"].as_object_mut().unwrap().remove("draw");
        assert_eq!(check_stats(&stats, BUDGET_MS), Ok(()));
        stats["gpu_us"]["draw"] = json!(110.0);
        fails_with(&stats, "over budget");
    }

    #[test]
    fn a_missing_alive_count_fails_naming_it() {
        let mut stats = complete();
        stats["instances"][0]["emitters"][0]["alive"] = Value::Null;
        fails_with(&stats, "alive missing");
    }

    #[test]
    fn missing_counts_or_emitters_fail_naming_them() {
        let mut stats = complete();
        stats["counts_frame"] = Value::Null;
        fails_with(&stats, "counts_frame missing");
        let mut stats = complete();
        stats["instances"][0]["emitters"] = json!([]);
        fails_with(&stats, "emitters missing");
    }
}
