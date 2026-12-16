//! The WASM fuel budget is the project's (M21 21.35): `ScriptsConfig::fuel` reaches the backend,
//! so a module under a tiny budget runs out of fuel (its description already needs more) while
//! the default budget loads and runs it.

use std::num::NonZeroUsize;
use std::sync::Arc;

use concordia_api::{Engine, EngineConfig};
use concordia_core::log::LogRing;
use concordia_script_wasm::Fuel;
use concordia_scripting::{ScriptEntry, ScriptKind, ScriptsConfig, ScriptsModule};
use serde_json::json;
use tracing_subscriber::layer::SubscriberExt;

const WASM: &str = "scripts/conformance.wasm";

/// Steps a conformance mover 3 ticks under `fuel` (when the module loaded); returns the warnings
/// and errors logged.
fn warnings(fuel: Fuel) -> Vec<String> {
    let ring = Arc::new(LogRing::new(NonZeroUsize::new(256).unwrap()));
    let subscriber = tracing_subscriber::registry().with(ring.layer());
    tracing::subscriber::with_default(subscriber, || {
        let dir = tempfile::tempdir().unwrap();
        let from = concordia_tests::wasm_fixture_path("conformance_guest")
            .unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir_all(dir.path().join("scripts")).unwrap();
        std::fs::copy(from, dir.path().join(WASM)).unwrap();
        let mut config = ScriptsConfig::for_project(dir.path(), 11);
        config.fuel = fuel;
        config.modules = vec![ScriptEntry {
            kind: ScriptKind::Wasm,
            path: dir.path().join(WASM),
            source: None,
        }];
        let mut engine_config = EngineConfig::new(dir.path());
        engine_config.deterministic_ids = Some(7);
        engine_config.threads = NonZeroUsize::MIN;
        engine_config.journal.sync = false;
        engine_config.log_ring = Some(Arc::clone(&ring));
        engine_config.modules = vec![Arc::new(ScriptsModule::new(config))];
        let mut engine = Engine::new(engine_config).unwrap();
        let session = engine.open_session();
        let ok = |engine: &mut Engine, method: &str, params: serde_json::Value| {
            engine
                .call(session, method, params.clone())
                .unwrap_or_else(|e| panic!("{method} {params}: {e:?}"))
        };
        ok(
            &mut engine,
            "session.open",
            json!({"client": "test", "actor": "agent:test"}),
        );
        ok(
            &mut engine,
            "scene.new",
            json!({"path": "scenes/t.scene.ron", "name": "T"}),
        );
        let mover = json!({"components": {
            "conf.Position": {"x": 1.0, "y": 2.0},
            "conf.Velocity": {"x": 1.0, "y": 3.0},
        }});
        if engine.call(session, "entity.spawn", mover).is_ok() {
            ok(&mut engine, "sim.step", json!({"ticks": 3}));
        }
        let records = ok(&mut engine, "log.tail", json!({"level": "warn"}))["records"].clone();
        records
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r.to_string())
            .collect()
    })
}

#[test]
fn the_configured_fuel_budget_reaches_the_wasm_backend() {
    let starved = warnings(Fuel::new(1_000, 1).unwrap());
    assert!(
        starved.iter().any(|w| w.contains("fuel")),
        "a 1,000-fuel module runs out of fuel: {starved:#?}"
    );
    let fed = warnings(Fuel::default());
    assert!(
        !fed.iter().any(|w| w.contains("fuel")),
        "the default budget runs it: {fed:#?}"
    );
}

#[test]
fn a_fuel_budget_needs_both_parts_and_defaults_to_todays() {
    assert_eq!(
        Fuel::default(),
        Fuel {
            per_run: 10_000_000,
            per_row: 50_000
        }
    );
    assert!(Fuel::new(0, 1).unwrap_err().contains("fuel_per_run"));
    assert!(Fuel::new(1, 0).unwrap_err().contains("fuel_per_row"));
    assert_eq!(Fuel::new(7, 9).unwrap().budget(2), 25);
    assert_eq!(
        ScriptsConfig::for_project(std::path::Path::new("."), 0).fuel,
        Fuel::default()
    );
}
