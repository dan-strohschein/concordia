//! Agent-actionable errors (M0 phase 0.6).

mod common;

use common::Harness;
use concordia_api::{ApiError, ApiErrorKind};
use serde_json::json;

#[test]
fn unknown_component_suggests_closest_names() {
    let mut h = Harness::new().ready();
    let id = h.spawn("A", 0.0);
    let err = h.err(
        "component.set",
        json!({"entity": id, "component": "Transfrom", "value": {}}),
    );
    assert_eq!(err.code(), -32002);
    assert_eq!(err.data.kind, "ComponentNotRegistered");
    assert!(
        err.data.suggestions[0].contains("Transform"),
        "{:?}",
        err.data.suggestions
    );
    assert_eq!(err.data.see.as_deref(), Some("concordia://schema/index"));
}

#[test]
fn invalid_value_includes_pointer_expected_schema_and_example() {
    let mut h = Harness::new().ready();
    let id = h.spawn("A", 0.0);
    let value =
        json!({"translation": "far", "rotation": [0.0, 0.0, 0.0, 1.0], "scale": [1.0, 1.0, 1.0]});
    let err = h.err(
        "component.set",
        json!({"entity": id, "component": "Transform", "value": value}),
    );
    assert_eq!(err.code(), -32003);
    assert_eq!(err.data.pointer.as_deref(), Some("/translation"));
    assert_eq!(err.data.expected.as_ref().unwrap()["maxItems"], 3);
    assert_eq!(
        err.data.example.as_ref().unwrap()["translation"],
        json!([0.0, 0.0, 0.0])
    );
    assert_eq!(
        err.data.see.as_deref(),
        Some("concordia://schema/component/Transform")
    );
}

#[test]
fn unknown_entity_suggests_query() {
    let mut h = Harness::new().ready();
    let player = h.spawn("Player", 0.0);
    let gone = h.spawn("Gone", 0.0);
    h.ok("entity.despawn", json!({"id": gone}));
    let ghost = "0190a000-0000-7000-8000-000000000000";
    let err = h.err("entity.get", json!({"id": ghost}));
    assert_eq!((err.code(), err.data.kind), (-32001, "EntityNotFound"));
    assert!(
        err.data.suggestions.iter().any(|s| s.contains("query.run")),
        "{:?}",
        err.data.suggestions
    );
    let err = h.err("entity.despawn", json!({"id": "Player"}));
    assert_eq!(err.data.kind, "EntityNotFound");
    assert!(
        err.data.suggestions.iter().any(|s| s.contains(&player)),
        "{:?}",
        err.data.suggestions
    );
}

#[test]
fn txn_conflict_names_holder() {
    let mut h = Harness::new().ready();
    h.ok("txn.begin", json!({"label": "mine"}));
    let other = h.engine.open_session();
    h.engine
        .call(
            other,
            "session.open",
            json!({"client": "b", "actor": "agent:b"}),
        )
        .unwrap();
    let err = h
        .engine
        .call(other, "entity.spawn", json!({"components": {}}))
        .unwrap_err();
    assert_eq!((err.code(), err.data.kind), (-32005, "TxnConflict"));
    let holder = &err.data.extra["holder"];
    assert_eq!(holder["actor"], "agent:test");
    assert_eq!(holder["label"], "mine");
    assert_eq!(holder["session"], h.session.to_string());
    assert!(holder["open_for_ms"].is_u64());
    assert!(
        err.data.suggestions.iter().any(|s| s.contains("retry")),
        "{:?}",
        err.data.suggestions
    );
}

#[test]
fn nothing_to_undo_explains_history_state() {
    let mut h = Harness::new().ready();
    let err = h.err("txn.undo", json!({}));
    assert_eq!((err.code(), err.data.kind), (-32006, "NothingToUndo"));
    assert!(err.message.contains("txn.history"), "{}", err.message);
}

#[test]
fn no_scene_open_suggests_scene_new() {
    let mut h = Harness::new();
    h.ok("session.open", json!({"client": "t", "actor": "agent:t"}));
    let err = h.err("entity.spawn", json!({"components": {}}));
    assert_eq!((err.code(), err.data.kind), (-32009, "NoSceneOpen"));
    assert!(err.data.suggestions.iter().any(|s| s.contains("scene.new")));
}

#[test]
fn every_error_kind_has_message_and_suggestion() {
    for kind in ApiErrorKind::ALL {
        let err = ApiError::from_kind(kind);
        assert!(!err.message.is_empty(), "{kind:?}");
        assert!(!err.data.suggestions.is_empty(), "{kind:?}");
        assert!(err.code() < 0, "{kind:?}");
        assert_eq!(err.data.kind, kind.name());
    }
}

#[test]
fn errors_serialize_as_jsonrpc_error_objects() {
    let err = ApiError::from_kind(ApiErrorKind::NotPlaying);
    let json = err.to_jsonrpc();
    assert_eq!(json["code"], -32011);
    assert_eq!(json["data"]["kind"], "NotPlaying");
    assert!(json["data"]["suggestions"].is_array());
}

#[test]
fn gpu_unavailable_has_its_own_code_and_hint() {
    let err = ApiError::from_kind(ApiErrorKind::GpuUnavailable);
    assert_eq!((err.code(), err.data.kind), (-32013, "GpuUnavailable"));
    assert!(
        err.data.suggestions.iter().any(|s| s.contains("gpu-probe")),
        "{:?}",
        err.data.suggestions
    );
}

#[test]
fn studio_error_kinds_have_their_own_codes() {
    let codes: Vec<(i32, &str)> = [
        ApiErrorKind::TaskNotFound,
        ApiErrorKind::TaskTransition,
        ApiErrorKind::NotPermitted,
    ]
    .into_iter()
    .map(|kind| {
        let err = ApiError::from_kind(kind);
        (err.code(), err.data.kind)
    })
    .collect();
    assert_eq!(
        codes,
        [
            (-32014, "TaskNotFound"),
            (-32015, "TaskTransition"),
            (-32016, "NotPermitted")
        ]
    );
}

#[test]
fn errors_round_trip_through_jsonrpc_with_kind_and_data() {
    let err = ApiError::new(ApiErrorKind::TxnConflict, "held by agent:a#1")
        .suggest(["retry after agent:a#1 commits".to_owned()])
        .at("/txn")
        .see("concordia://docs/agent-guide")
        .with("holder", json!("agent:a#1"));
    let back = ApiError::from_jsonrpc(&err.to_jsonrpc());
    assert_eq!(back, err);
    for kind in ApiErrorKind::ALL {
        let err = ApiError::from_kind(kind);
        assert_eq!(ApiError::from_jsonrpc(&err.to_jsonrpc()).kind, kind);
    }
    let foreign = ApiError::from_jsonrpc(&json!({"code": -1, "message": "odd"}));
    assert_eq!(
        (foreign.kind, foreign.message.as_str()),
        (ApiErrorKind::Internal, "odd")
    );
}

#[test]
fn engine_exited_has_its_own_code_and_a_reconnect_hint() {
    let err = ApiError::from_kind(ApiErrorKind::EngineExited);
    assert_eq!((err.code(), err.data.kind), (-32017, "EngineExited"));
    assert!(err.data.suggestions[0].contains("reconnect"), "{err:?}");
}

#[test]
fn script_failed_has_its_own_code_and_a_reload_hint() {
    let err = ApiError::from_kind(ApiErrorKind::ScriptFailed);
    assert_eq!((err.code(), err.data.kind), (-32018, "ScriptFailed"));
    assert!(err.data.suggestions[0].contains("script.reload"), "{err:?}");
    assert!(ApiErrorKind::ALL.contains(&ApiErrorKind::ScriptFailed));
}

#[test]
fn replay_mismatch_has_its_own_code_and_a_force_hint() {
    let err = ApiError::from_kind(ApiErrorKind::ReplayMismatch);
    assert_eq!((err.code(), err.data.kind), (-32019, "ReplayMismatch"));
    assert!(err.data.suggestions[0].contains("force"), "{err:?}");
    assert!(ApiErrorKind::ALL.contains(&ApiErrorKind::ReplayMismatch));
}

#[test]
fn package_failed_has_code_32021_and_points_at_the_report() {
    let err = ApiError::from_kind(ApiErrorKind::PackageFailed);
    assert_eq!((err.code(), err.data.kind), (-32021, "PackageFailed"));
    assert!(
        err.data.suggestions[0].contains("package.report"),
        "{err:?}"
    );
    assert!(ApiErrorKind::ALL.contains(&ApiErrorKind::PackageFailed));
}

#[test]
fn capability_denied_has_code_32020_and_a_grant_suggestion() {
    assert!(ApiErrorKind::ALL.contains(&ApiErrorKind::CapabilityDenied));
    let err = ApiError::capability_denied("acme.hello", "fs.read", Some("assets/"));
    assert_eq!((err.code(), err.data.kind), (-32020, "CapabilityDenied"));
    assert_eq!(err.data.extra["plugin"], "acme.hello");
    assert_eq!(err.data.extra["capability"], "fs.read");
    assert_eq!(err.data.extra["scope"], "assets/");
    assert_eq!(
        err.data.suggestions[0],
        "concordia plugin grant acme.hello fs.read=assets/"
    );
    assert!(
        err.message.contains("acme.hello") && err.message.contains("fs.read=assets/"),
        "{}",
        err.message
    );
    let json = err.to_jsonrpc();
    assert_eq!(json["code"], -32020);
    assert_eq!(json["data"]["kind"], "CapabilityDenied");
    assert_eq!(ApiError::from_jsonrpc(&json), err);

    let unscoped = ApiError::capability_denied("acme.hello", "api.read", None);
    assert!(unscoped.data.extra.get("scope").is_none(), "{unscoped:?}");
    assert_eq!(
        unscoped.data.suggestions[0],
        "concordia plugin grant acme.hello api.read"
    );
}

#[test]
fn capability_denied_default_message_and_suggestion() {
    let err = ApiError::from_kind(ApiErrorKind::CapabilityDenied);
    assert_eq!(err.message, "the plugin was not granted that capability");
    assert_eq!(
        err.data.suggestions,
        ["a human grants it with concordia plugin grant <id> <capability>=<scope>, then retry"]
    );
    let scoped = ApiError::capability_denied("acme.hello", "fs.read", Some("assets/"));
    assert_eq!(
        scoped.data.suggestions[1],
        "a human grants it with concordia plugin grant <id> <capability>=<scope>, then retry"
    );
}

#[test]
fn play_recorded_has_code_32022_and_says_how_to_go_on() {
    let err = ApiError::from_kind(ApiErrorKind::PlayRecorded);
    assert_eq!((err.code(), err.data.kind), (-32022, "PlayRecorded"));
    assert!(ApiErrorKind::ALL.contains(&ApiErrorKind::PlayRecorded));
    assert!(err.data.suggestions[0].contains("restart"));
}
