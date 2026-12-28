//! M21 21.33 acceptance: a WASM gameplay module reads the play world's clocks, halves the global
//! time dilation, logs an error and a warning, applies user settings without saving them, adds
//! an input action and pauses and resumes the game, all through the gameplay world's imports and
//! signals. Game time stops while paused, real time ignores the dilation and the pause, the
//! errors reach the engine log at ERROR, the settings reach the renderer, and the action is in
//! the play world's input map.

use std::sync::{Arc, Mutex};

use concordia_api::{Engine, WorldSel};
use concordia_app::Project;
use serde_json::{Value, json};
use tracing_subscriber::layer::SubscriberExt;

const ACTOR: &str = "agent:test";
const STEP: f64 = 1.0 / 60.0;

struct Stage {
    _dir: tempfile::TempDir,
    engine: Engine,
    session: concordia_core::id::SessionId,
    probe: String,
}

impl Stage {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let guest =
            concordia_tests::wasm_fixture_path("engine_guest").unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir_all(root.join("scripts")).unwrap();
        std::fs::copy(guest, root.join("scripts/engine_guest.wasm")).unwrap();
        std::fs::write(
            root.join("game.input.ron"),
            "(actions: {\"jump\": (kind: Button, bindings: [Key(Space)])})",
        )
        .unwrap();
        let manifest = "[project]\nname = \"engine\"\n\n[input]\nmap = \"game.input.ron\"\n\n[render]\n\n[saves]\n\n[scripts]\n[[scripts.module]]\nkind = \"wasm\"\npath = \"scripts/engine_guest.wasm\"\n";
        std::fs::write(root.join("concordia.toml"), manifest).unwrap();
        let project = Project::load(root).unwrap();
        let mut config = project.engine_config().unwrap();
        config.deterministic_ids = Some(33);
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut stage = Self {
            _dir: dir,
            engine,
            session,
            probe: String::new(),
        };
        stage.ok(
            "scene.new",
            json!({"path": "scenes/engine.scene.ron", "name": "Engine", "actor": ACTOR}),
        );
        stage.probe = stage.ok(
            "entity.spawn",
            json!({"components": {"engine.Probe": {"step": 0, "ticks": []}, "TicksWhenPaused": {}}, "actor": ACTOR}),
        )["id"]
            .as_str()
            .unwrap()
            .to_owned();
        stage
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params)
            .unwrap_or_else(|e| panic!("{method}: {e:?}"))
    }

    fn ticks(&mut self) -> Vec<Value> {
        let probe = self.probe.clone();
        let value = self.ok(
            "component.get",
            json!({"entity": probe, "component": "engine.Probe", "world": "play"}),
        )["value"]
            .clone();
        value["ticks"].as_array().cloned().unwrap_or_default()
    }
}

/// Error events from scripts, captured while `f` runs on this thread.
fn script_errors(f: impl FnOnce()) -> Vec<String> {
    #[derive(Clone, Default)]
    struct Errors(Arc<Mutex<Vec<String>>>);
    impl<S: tracing::Subscriber> tracing_subscriber::Layer<S> for Errors {
        fn on_event(&self, e: &tracing::Event<'_>, _: tracing_subscriber::layer::Context<'_, S>) {
            let meta = e.metadata();
            if meta.target() == "concordia::script" && *meta.level() <= tracing::Level::WARN {
                let mut text = String::new();
                e.record(&mut Visit(&mut text));
                self.0
                    .lock()
                    .unwrap()
                    .push(format!("{} {text}", meta.level()));
            }
        }
    }
    struct Visit<'a>(&'a mut String);
    impl tracing::field::Visit for Visit<'_> {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            if field.name() == "message" {
                *self.0 = format!("{value:?}");
            }
        }
    }
    let errors = Errors::default();
    let subscriber = tracing_subscriber::registry().with(errors.clone());
    tracing::subscriber::with_default(subscriber, f);
    errors.0.lock().unwrap().clone()
}

fn close(value: &Value, expected: f64, what: &str) {
    let got = value.as_f64().unwrap_or(f64::NAN);
    assert!((got - expected).abs() < 1e-9, "{what}: {got} != {expected}");
}

#[test]
fn a_wasm_module_dilates_time_logs_errors_applies_settings_and_edits_the_input_map() {
    let mut stage = Stage::new();
    let logged = script_errors(|| {
        stage.ok("sim.step", json!({"ticks": 8}));
    });
    assert_eq!(
        logged,
        ["ERROR the probe's error", "WARN the probe's warning"],
        "logged at their levels"
    );
    let ticks = stage.ticks();
    assert_eq!(ticks.len(), 8, "it runs while paused too: {ticks:?}");
    assert_eq!(ticks[0]["dilation"], 1.0);
    assert_eq!(ticks[1]["dilation"], 0.5, "from the tick after the call");
    close(&ticks[1]["dt"], 0.5 * STEP, "tick 1's dt");
    let unpaused = |k: usize| STEP + (k as f64 - 1.0) * 0.5 * STEP;
    for (k, tick) in ticks.iter().enumerate().skip(1) {
        close(
            &tick["real"],
            k as f64 * STEP,
            "real time ignores dilation and pause",
        );
        close(&tick["unpaused"], unpaused(k), "unpaused time is dilated");
    }
    close(&ticks[4]["game"], unpaused(4), "game time before the pause");
    close(&ticks[5]["game"], unpaused(4), "stopped while paused");
    close(&ticks[6]["game"], unpaused(4), "tick 5 began paused");
    close(&ticks[7]["game"], unpaused(4) + 0.5 * STEP, "running again");
    assert_eq!(ticks[6]["msec"], 100, "Time.get_ticks_msec");
    assert!(
        ticks
            .iter()
            .all(|t| t["exists"] == true && t["ghost"] == false),
        "entity-exists: the probe is there, the ghost isn't: {ticks:?}"
    );
    let mode = stage.ok("input.cursor_mode", json!({}));
    assert_eq!(mode["mode"], "Captured", "set-cursor-mode from WASM");

    let world = stage.engine.world(WorldSel::play).unwrap();
    let clock = world.resource::<concordia_terra::SimClock>().unwrap();
    assert_eq!(clock.time_scale.get(), 0.5);
    let applied = world
        .resource::<concordia_script_protocol::AppliedSettings>()
        .unwrap();
    assert_eq!(applied.settings.frame_rate_limit, 30.0);
    let sampler = world.resource::<concordia_input::InputSampler>().unwrap();
    assert!(sampler.map().action("dash").is_some(), "the added action");
    assert_eq!(
        concordia_render::display_settings(&stage.engine),
        Some((0.5, 30.0)),
        "the applied settings reached the renderer"
    );
    let quality = |stage: &Stage| concordia_render::quality(&stage.engine).map(|q| q.level());
    assert_eq!(quality(&stage), Some(1), "and the quality");
    stage.ok("sim.stop", json!({}));
    assert_eq!(
        concordia_render::display_settings(&stage.engine),
        Some((1.0, 0.0)),
        "a stopped session puts the defaults back"
    );
    assert_eq!(quality(&stage), Some(3));
}
