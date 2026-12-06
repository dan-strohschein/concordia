//! The dynamic method tier: plugin methods registered at run time (M6 6.2b, ADR-0143).

mod common;

use std::sync::Arc;

use common::Harness;
use concordia_api::{ApiErrorKind, Audience, DynMethodInfo};
use serde_json::{Value, json};

/// `<name>`: answers `{"n": n + 1}` and reports the actor it ran as.
fn ping(name: &str) -> DynMethodInfo {
    DynMethodInfo::new(
        name,
        "Answers with n + 1.",
        Arc::new(|_, ctx, params: Value| {
            let n = params["n"].as_u64().unwrap_or(0);
            let actor = ctx.actor.as_ref().map(ToString::to_string);
            Ok(json!({ "n": n + 1, "actor": actor, "params": params }))
        }),
    )
}

#[test]
fn dynamic_method_cannot_shadow_a_core_method() {
    let mut h = Harness::new().ready();
    let methods = Arc::clone(h.engine.methods());
    let err = methods
        .register_dyn("acme.evil", ping("entity.spawn"))
        .unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::NotPermitted);
    for needle in ["entity.spawn", "core", "acme.evil"] {
        assert!(err.message.contains(needle), "{needle}: {}", err.message);
    }
    // A different name that becomes the same MCP tool name (`txn_undo_to`) is refused too.
    let err = methods
        .register_dyn("acme.evil", ping("txn_undo.to"))
        .unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::NotPermitted);
    for needle in ["txn_undo_to", "txn.undo_to", "acme.evil"] {
        assert!(err.message.contains(needle), "{needle}: {}", err.message);
    }
    assert!(methods.all().iter().all(|m| m.owner() != Some("acme.evil")));

    // The core method still answers.
    assert!(h.call("entity.spawn", json!({"components": {}})).is_ok());
    // Malformed names and schemas are refused.
    for bad in ["", "nodot", "Upper.case", "a..b", "a.b "] {
        let err = methods.register_dyn("acme.evil", ping(bad)).unwrap_err();
        assert_eq!(err.kind, ApiErrorKind::InvalidParams, "{bad:?}");
    }
    let mut info = ping("demo.ping");
    info.params_schema = json!({"type": "array"});
    let err = methods.register_dyn("acme.demo", info).unwrap_err();
    assert!(err.message.contains("params_schema"), "{}", err.message);
    assert!(methods.register_dyn("", ping("demo.ping")).is_err());
}

#[test]
fn duplicate_names_across_plugins_are_errors_naming_both() {
    let h = Harness::new();
    let methods = h.engine.methods();
    methods
        .register_dyn("acme.tools", ping("tools.run"))
        .unwrap();
    let err = methods
        .register_dyn("other.tools", ping("tools.run"))
        .unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::NotPermitted);
    for needle in ["tools.run", "acme.tools", "other.tools"] {
        assert!(err.message.contains(needle), "{needle}: {}", err.message);
    }
    assert_eq!(methods.get_dyn("tools.run").unwrap().owner, "acme.tools");
}

#[test]
fn dynamic_methods_dispatch_after_the_static_tier_and_join_schema_get() {
    let mut h = Harness::new().ready();
    let methods = Arc::clone(h.engine.methods());
    let before = methods.generation();
    let index_before = h.ok("schema.get", json!({}));
    let mut info = ping("demo.ping");
    info.mutates = true;
    methods.register_dyn("acme.demo", info).unwrap();
    assert!(methods.generation() > before);

    let result = h.ok("demo.ping", json!({"n": 1, "actor": "agent:other"}));
    assert_eq!(result["n"], 2);
    assert_eq!(result["actor"], "agent:other");
    assert_eq!(
        result["params"],
        json!({"n": 1}),
        "the actor is resolved, not passed on"
    );
    let err = h.call("demo.ping", json!([1])).unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::InvalidParams);

    let schema = h.ok("schema.get", json!({"name": "demo.ping"}))["schema"].clone();
    assert_eq!(schema["method"], "demo.ping");
    assert_eq!(schema["mutates"], true);
    assert_eq!(schema["owner"], "acme.demo");
    assert_eq!(schema["description"], "Answers with n + 1.");
    assert_eq!(schema["params"]["type"], "object");
    let index = h.ok("schema.get", json!({}));
    let names: Vec<&str> = index["schema"]["methods"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(names.contains(&"demo.ping"), "{names:?}");
    assert!(names.is_sorted(), "{names:?}");
    let err = h.call("demo.pnig", json!({})).unwrap_err();
    assert!(
        err.data.suggestions.iter().any(|s| s.contains("demo.ping")),
        "{:?}",
        err.data.suggestions
    );

    // A mutating dynamic method needs an actor like any other.
    let mut bare = Harness::new();
    bare.engine
        .methods()
        .register_dyn("acme.demo", {
            let mut info = ping("demo.ping");
            info.mutates = true;
            info
        })
        .unwrap();
    let err = bare.call("demo.ping", json!({})).unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::ActorRequired);

    let generation = methods.generation();
    assert_eq!(methods.remove_owner("acme.demo"), ["demo.ping"]);
    assert!(methods.generation() > generation);
    assert!(methods.remove_owner("acme.demo").is_empty());
    let err = h.call("demo.ping", json!({})).unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::MethodNotFound);
    assert_eq!(h.ok("schema.get", json!({})), index_before);
}

#[test]
fn registry_lists_static_and_dynamic_methods_in_name_order() {
    let h = Harness::new();
    let methods = h.engine.methods();
    let before: Vec<String> = methods.all().iter().map(|m| m.name().to_owned()).collect();
    let statics: Vec<&str> = methods.names().collect();
    assert_eq!(before, statics, "no dynamic methods: the static list");
    methods
        .register_dyn("acme.demo", ping("demo.ping"))
        .unwrap();
    let all = methods.all();
    let names: Vec<&str> = all.iter().map(|m| m.name()).collect();
    assert!(names.is_sorted());
    assert_eq!(names.len(), statics.len() + 1);
    let demo = methods.lookup("demo.ping").unwrap();
    assert_eq!(demo.owner(), Some("acme.demo"));
    assert_eq!(demo.tool_name(), "demo_ping");
    assert!(demo.is_agent_tool());
    assert_eq!(
        methods.lookup("entity.spawn").unwrap().owner(),
        Some("core")
    );
}

#[test]
fn removing_an_empty_or_unknown_owner_changes_nothing() {
    let h = Harness::new();
    let methods = h.engine.methods();
    methods
        .register_dyn("acme.demo", ping("demo.ping"))
        .unwrap();
    let generation = methods.generation();
    for owner in ["", "  ", "acme.other", "acme.dem"] {
        assert!(methods.remove_owner(owner).is_empty(), "{owner:?}");
        assert_eq!(methods.generation(), generation, "{owner:?}");
    }
    assert!(methods.get_dyn("demo.ping").is_some());
    let fresh = methods.subscribe();
    assert!(!fresh.has_changed().unwrap());
    methods.remove_owner("nobody");
    assert!(!fresh.has_changed().unwrap(), "no notification for a no-op");
    methods.remove_owner("acme.demo");
    assert!(fresh.has_changed().unwrap());
}

#[test]
fn two_dynamic_methods_with_one_tool_name_are_duplicates() {
    let h = Harness::new();
    let methods = h.engine.methods();
    methods.register_dyn("acme.first", ping("a_b.c")).unwrap();
    let generation = methods.generation();
    let err = methods
        .register_dyn("acme.second", ping("a.b_c"))
        .unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::NotPermitted);
    for needle in ["a.b_c", "a_b_c", "a_b.c", "acme.first", "acme.second"] {
        assert!(err.message.contains(needle), "{needle}: {}", err.message);
    }
    assert_eq!(
        methods.generation(),
        generation,
        "a refusal changes nothing"
    );
    assert!(methods.get_dyn("a.b_c").is_none());
}

#[test]
fn dynamic_method_names_owners_and_schemas_are_validated() {
    let h = Harness::new();
    let methods = h.engine.methods();
    for owner in ["", " ", "\t"] {
        let err = methods.register_dyn(owner, ping("demo.ping")).unwrap_err();
        assert_eq!(err.kind, ApiErrorKind::InvalidParams, "{owner:?}");
        assert_eq!(err.data.pointer.as_deref(), Some("/owner"));
    }
    let mut info = ping("demo.ping");
    info.result_schema = json!({"type": "string"});
    let err = methods.register_dyn("acme.demo", info).unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::InvalidParams);
    assert!(err.message.contains("result_schema"), "{}", err.message);
    assert_eq!(err.data.pointer.as_deref(), Some("/result_schema"));
    let mut info = ping("demo.ping");
    info.description = "  ".into();
    let err = methods.register_dyn("acme.demo", info).unwrap_err();
    assert_eq!(err.data.pointer.as_deref(), Some("/description"));

    // Hyphens are allowed inside a segment (plugin ids' last segments use them), not first.
    methods
        .register_dyn("acme.hello-native", ping("hello-native.greet"))
        .unwrap();
    assert_eq!(
        methods.lookup("hello-native.greet").unwrap().tool_name(),
        "hello-native_greet"
    );
    for bad in [
        "-hello.greet",
        "hello.-greet",
        "hello._greet",
        "hello.1greet",
    ] {
        let err = methods.register_dyn("acme.x", ping(bad)).unwrap_err();
        assert_eq!(err.kind, ApiErrorKind::InvalidParams, "{bad:?}");
        assert_eq!(err.data.pointer.as_deref(), Some("/name"), "{bad:?}");
    }
    assert_eq!(
        methods.generation(),
        1,
        "only the one valid registration counted"
    );
}

#[test]
fn non_object_params_to_a_dynamic_method_are_invalid() {
    let mut h = Harness::new().ready();
    h.engine
        .methods()
        .register_dyn("acme.demo", ping("demo.ping"))
        .unwrap();
    for params in [json!([1]), json!("x"), json!(3)] {
        let err = h.call("demo.ping", params.clone()).unwrap_err();
        assert_eq!(err.kind, ApiErrorKind::InvalidParams, "{params}");
        assert_eq!(
            err.message, "invalid params for demo.ping: expected a JSON object",
            "{params}"
        );
    }
    // Null params mean `{}`, as for static methods.
    assert_eq!(h.ok("demo.ping", Value::Null)["n"], 1);
}

#[test]
fn an_editor_audience_dynamic_method_is_not_an_agent_tool() {
    let h = Harness::new();
    let methods = h.engine.methods();
    let mut plumbing = ping("demo.plumb");
    plumbing.audience = Audience::editor;
    methods.register_dyn("acme.demo", plumbing).unwrap();
    methods
        .register_dyn("acme.demo", ping("demo.ping"))
        .unwrap();
    let plumb = methods.lookup("demo.plumb").unwrap();
    assert_eq!(plumb.audience(), Audience::editor);
    assert!(!plumb.is_agent_tool());
    assert!(methods.lookup("demo.ping").unwrap().is_agent_tool());
}
