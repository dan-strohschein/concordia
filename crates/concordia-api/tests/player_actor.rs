//! `player:<n>` actors are reserved for the server's RPC dispatch (M22 22.2b): Engine API
//! clients may not claim them, on any method or in a batch.

mod common;

use common::Harness;
use concordia_api::refuse_plugin_actor;
use serde_json::{Value, json};

fn rpc(h: &mut Harness, text: &str) -> Option<Value> {
    h.engine
        .handle_jsonrpc(h.session, text)
        .map(|s| serde_json::from_str(&s).unwrap())
}

#[test]
fn player_actors_are_refused_and_lookalikes_are_not() {
    for actor in [json!("player:1"), json!("player:65535"), json!("player:")] {
        let err = refuse_plugin_actor(Some(&actor)).unwrap_err();
        assert_eq!(err.data.kind, "ActorMalformed", "{actor}");
        assert!(err.message.contains("rpc dispatch"), "{}", err.message);
    }
    for actor in [
        json!("player"),
        json!("players:1"),
        json!("agent:player"),
        json!("agent:player-1"),
    ] {
        assert!(refuse_plugin_actor(Some(&actor)).is_ok(), "{actor}");
    }
}

#[test]
fn a_client_spawn_as_a_player_is_refused_and_records_nothing() {
    let mut h = Harness::new().ready();
    let before = h.ok("txn.history", json!({}))["entries"].clone();
    let request = json!({"jsonrpc": "2.0", "id": 1, "method": "entity.spawn",
        "params": {"components": {}, "actor": "player:2"}});
    let response = rpc(&mut h, &request.to_string()).unwrap();
    let error = &response["error"];
    assert_eq!(error["data"]["kind"], "ActorMalformed", "{response}");
    assert!(
        error["message"].as_str().unwrap().contains("player actor"),
        "{response}"
    );
    let after = h.ok("txn.history", json!({}))["entries"].clone();
    assert_eq!(after, before, "nothing was recorded");
}

#[test]
fn a_session_cannot_open_as_a_player() {
    let mut h = Harness::new();
    let request = json!({"jsonrpc": "2.0", "id": 7, "method": "session.open",
        "params": {"client": "cheat", "actor": "player:1"}});
    let response = rpc(&mut h, &request.to_string()).unwrap();
    assert_eq!(
        response["error"]["data"]["kind"], "ActorMalformed",
        "{response}"
    );
}

#[test]
fn a_player_actor_in_a_batch_is_refused_alone() {
    let mut h = Harness::new().ready();
    let batch = json!([
        {"jsonrpc": "2.0", "id": 1, "method": "entity.spawn",
         "params": {"components": {}, "actor": "player:3"}},
        {"jsonrpc": "2.0", "id": 2, "method": "scene.info", "params": {}},
    ]);
    let response = rpc(&mut h, &batch.to_string()).unwrap();
    let items = response.as_array().unwrap();
    assert_eq!(items.len(), 2, "{response}");
    let refused = items.iter().find(|r| r["id"] == 1).unwrap();
    assert_eq!(
        refused["error"]["data"]["kind"], "ActorMalformed",
        "{response}"
    );
    let ok = items.iter().find(|r| r["id"] == 2).unwrap();
    assert_eq!(ok["result"]["name"], "Test", "{response}");
}
