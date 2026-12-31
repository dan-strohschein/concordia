//! What `net.playtest.*` refuses before it starts any client. Playing with clients is tested in
//! `tests/integration/playtest.rs`.

use std::sync::Arc;

use concordia_api::{Engine, EngineConfig, EngineModule};
use concordia_net_engine::{NetModule, NetSection};
use concordia_playtest::{MAX_CLIENTS, PlaytestModule, Program};
use serde_json::{Value, json};

/// An engine that would find no program to run clients with.
fn engine(networked: bool) -> Engine {
    let playtest = PlaytestModule::new(Program::with_builds(vec!["/nowhere".into()]));
    let mut modules: Vec<Arc<dyn EngineModule>> = vec![Arc::new(playtest)];
    if networked {
        modules.push(Arc::new(NetModule::new(NetSection::default()).unwrap()));
    }
    let config = EngineConfig {
        modules,
        ..EngineConfig::new(".")
    };
    Engine::new(config).unwrap()
}

fn start(engine: &mut Engine, mut params: Value) -> String {
    params["actor"] = json!("agent:test");
    let session = engine.open_session();
    let refused = engine.call(session, "net.playtest.start", params);
    refused.unwrap_err().to_string()
}

#[test]
fn a_play_test_needs_one_to_four_clients_and_a_link_that_makes_sense() {
    let mut engine = engine(true);
    for clients in [0, MAX_CLIENTS + 1] {
        let said = start(&mut engine, json!({ "clients": clients }));
        assert!(said.contains("1 to 4"), "{said}");
    }
    let said = start(&mut engine, json!({"clients": 1, "loss": 2.0}));
    assert!(said.contains("loss"), "{said}");
    let session = engine.open_session();
    let status = engine.call(session, "net.playtest.status", json!({}));
    assert_eq!(status.unwrap()["clients"], json!([]));
}

#[test]
fn a_project_without_net_is_told_what_it_needs() {
    let said = start(&mut engine(false), json!({"clients": 1}));
    assert!(said.contains("[net]"), "{said}");
}
