//! Plugins in the engine (M6 6.5b, ADR-0143): `plugin.*`, live enable and disable through
//! `concordia.toml`, attribution, missing plugins.

mod common;

use common::{COMPONENT, ID, IMPORTER, PROVIDER, Rig, TOML, project};
use concordia_api::{ApiErrorKind, Topic};
use serde_json::{Value, json};

fn enable(rig: &mut Rig) -> Value {
    rig.ok("plugin.enable", json!({"id": ID}))
}

fn greet(rig: &mut Rig, name: &str) -> String {
    let out = rig.ok("hello.greet", json!({"name": name}));
    out["id"].as_str().unwrap().to_owned()
}

#[test]
fn plugin_mutations_are_journaled_as_plugin_actor() {
    let mut rig = Rig::ready(project());
    enable(&mut rig);
    let id = greet(&mut rig, "Ada");
    let history = rig.ok("txn.history", json!({}));
    let last = history["entries"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(last["actor"], "plugin:acme.hello", "{last}");
    assert_eq!(last["entities"], json!([id]));
    let greeter = rig.ok(
        "component.get",
        json!({"entity": id, "component": COMPONENT}),
    );
    assert_eq!(greeter["value"]["greeting"], "hello", "{greeter}");
}

#[test]
fn enable_registers_methods_and_notifies_tools_list_changed() {
    let mut rig = Rig::ready(project());
    rig.ok("events.subscribe", json!({"topics": ["methods"]}));
    assert!(!rig.has_method("hello.greet"));
    let mut changes = rig.engine.methods().subscribe();
    changes.mark_unchanged();
    let out = enable(&mut rig);
    assert_eq!(out["methods"], json!(["hello.greet"]), "{out}");
    assert_eq!(out["changed"], true);
    assert!(rig.has_method("hello.greet"));
    assert!(
        changes.has_changed().unwrap(),
        "the registry generation moved"
    );
    assert!(
        rig.engine.registry().get_by_name(COMPONENT).is_some(),
        "its component type is registered"
    );
    let events = rig.events.lock().unwrap().clone();
    let methods: Vec<&Value> = events
        .iter()
        .filter(|e| e["params"]["topic"] == json!(Topic::methods))
        .collect();
    assert_eq!(methods.len(), 1, "{events:?}");
    let dynamic = &methods[0]["params"]["dynamic"];
    assert_eq!(dynamic[0]["method"], "hello.greet", "{dynamic}");
    assert_eq!(dynamic[0]["owner"], ID);
    let again = enable(&mut rig);
    assert_eq!(again["changed"], false, "enabling twice changes nothing");
}

#[test]
fn enable_is_one_undo_step_in_concordia_toml() {
    let mut rig = Rig::ready(project());
    let before = rig.ok("txn.history", json!({}))["entries"]
        .as_array()
        .unwrap()
        .len();
    enable(&mut rig);
    assert_eq!(
        rig.toml(),
        TOML.replace(", enabled = false", ""),
        "only the entry changed; comments survive"
    );
    let history = rig.ok("txn.history", json!({}));
    let entries = history["entries"].as_array().unwrap();
    assert_eq!(entries.len(), before + 1, "{history}");
    let last = entries.last().unwrap();
    assert_eq!(last["label"], "plugin.enable acme.hello");
    assert_eq!(last["actor"], "agent:test");
    rig.ok("txn.undo", json!({}));
    assert_eq!(rig.toml(), TOML, "undo restores the file byte for byte");
    assert!(!rig.has_method("hello.greet"), "undo disables it again");
    rig.ok("txn.redo", json!({}));
    assert!(rig.has_method("hello.greet"), "redo enables it again");
}

#[test]
fn disable_refuses_while_components_are_in_a_play_world() {
    let mut rig = Rig::ready(project());
    enable(&mut rig);
    let id = greet(&mut rig, "Ada");
    rig.ok("sim.step", json!({"ticks": 1}));
    let err = rig.call("plugin.disable", json!({"id": ID})).unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::NotPermitted, "{err:?}");
    assert!(
        err.message.contains(&id),
        "names the entity: {}",
        err.message
    );
    assert_eq!(err.data.extra["entities"], json!([id]), "{err:?}");
    assert!(rig.has_method("hello.greet"), "nothing changed");
    assert!(!rig.toml().contains("enabled = false"));
    rig.ok("sim.stop", json!({}));
    rig.ok("plugin.disable", json!({"id": ID}));
    assert!(!rig.has_method("hello.greet"));
}

#[test]
fn disable_removes_tools_and_next_open_loads_opaque() {
    let mut rig = Rig::ready(project());
    enable(&mut rig);
    let id = greet(&mut rig, "Ada");
    rig.ok("scene.save", json!({}));
    let saved = std::fs::read_to_string(rig.dir.path().join("scenes/test.scene.ron")).unwrap();
    let out = rig.ok("plugin.disable", json!({"id": ID}));
    assert_eq!(out["methods"], json!(["hello.greet"]), "{out}");
    assert!(!rig.has_method("hello.greet"), "its tools go at once");
    let typed = rig.ok(
        "component.get",
        json!({"entity": id, "component": COMPONENT}),
    );
    assert_eq!(
        typed["value"]["greeting"], "hello",
        "typed until the next open: {typed}"
    );
    // The toml edit is in the scene's command log, so the scene is dirty like after graph.apply.
    rig.ok("scene.save", json!({}));
    rig.ok("scene.open", json!({"path": "scenes/test.scene.ron"}));
    let opaque = rig.ok(
        "component.get",
        json!({"entity": id, "component": COMPONENT}),
    );
    assert_eq!(opaque["value"]["opaque"], true, "{opaque}");
    assert_eq!(opaque["value"]["plugin"], ID);
    rig.ok("scene.save", json!({}));
    let again = std::fs::read_to_string(rig.dir.path().join("scenes/test.scene.ron")).unwrap();
    assert_eq!(again, saved, "the scene saves byte for byte");
}

#[test]
fn missing_plugin_components_are_reported_not_dropped() {
    let mut rig = Rig::ready(project());
    enable(&mut rig);
    greet(&mut rig, "Ada");
    greet(&mut rig, "Bo");
    rig.ok("scene.save", json!({}));
    rig.ok("plugin.disable", json!({"id": ID}));
    rig.ok("scene.save", json!({}));
    rig.ok("scene.open", json!({"path": "scenes/test.scene.ron"}));
    let check = rig.ok("plugin.check", json!({}));
    assert_eq!(
        check["missing"],
        json!([{"plugin": ID, "components": [COMPONENT], "entities": 2}]),
        "{check}"
    );
    let info = rig.ok("scene.info", json!({}));
    assert_eq!(info["entity_count"], 2, "kept, not dropped: {info}");
    enable(&mut rig);
    let check = rig.ok("plugin.check", json!({}));
    assert_eq!(
        check["missing"],
        json!([]),
        "a loaded plugin is not missing: {check}"
    );
}

#[test]
fn plugin_list_shows_state_and_what_a_plugin_provides() {
    let mut rig = Rig::ready(project());
    let list = rig.ok("plugin.list", json!({}));
    let row = &list["plugins"][0];
    assert_eq!(row["id"], ID);
    assert_eq!(row["enabled"], false);
    assert_eq!(row["loaded"], false);
    assert_eq!(row["kinds"], json!(["native"]));
    enable(&mut rig);
    let list = rig.ok("plugin.list", json!({}));
    let row = &list["plugins"][0];
    assert_eq!(row["enabled"], true, "{row}");
    assert_eq!(row["loaded"], true);
    assert_eq!(row["methods"], json!(["hello.greet"]));
    assert_eq!(row["components"], json!([COMPONENT]));
}

#[test]
fn enabled_plugins_load_when_the_engine_starts() {
    let dir = project();
    common::write(
        dir.path(),
        "concordia.toml",
        &TOML.replace(", enabled = false", ""),
    );
    let rig = Rig::new(dir);
    assert!(rig.has_method("hello.greet"));
}

#[test]
fn unknown_plugin_is_refused_naming_the_listed_ones() {
    let mut rig = Rig::ready(project());
    let err = rig
        .call("plugin.enable", json!({"id": "acme.nope"}))
        .unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::InvalidParams, "{err:?}");
    assert!(err.message.contains("acme.hello"), "{}", err.message);
    assert!(
        err.data.suggestions[0].contains("concordia plugin add"),
        "{err:?}"
    );
}

#[test]
fn no_approve_or_grant_method_exists() {
    let rig = Rig::ready(project());
    let names = rig.engine.methods().all_names();
    let plugin: Vec<&String> = names.iter().filter(|n| n.starts_with("plugin.")).collect();
    assert_eq!(
        plugin,
        [
            "plugin.check",
            "plugin.disable",
            "plugin.enable",
            "plugin.list",
            "plugin.reload"
        ],
        "approval and grants stay human-only, through the CLI"
    );
}

#[test]
fn saving_after_plugin_enable_or_disable_leaves_the_scene_bytes_unchanged() {
    let mut rig = Rig::ready(project());
    enable(&mut rig);
    greet(&mut rig, "Ada");
    rig.ok("entity.spawn", json!({"components": {"Name": "Wall"}}));
    let path = rig.dir.path().join("scenes/test.scene.ron");
    let open = json!({"path": "scenes/test.scene.ron"});
    rig.ok("scene.save", json!({}));
    let saved = std::fs::read_to_string(&path).unwrap();
    let save = |rig: &mut Rig, step: &str| {
        rig.ok("scene.save", json!({}));
        let now = std::fs::read_to_string(&path).unwrap();
        assert_eq!(now, saved, "after {step}");
    };
    rig.ok("plugin.disable", json!({"id": ID}));
    save(&mut rig, "disable (typed until the next open)");
    rig.ok("scene.open", open.clone());
    save(&mut rig, "reopening disabled (opaque)");
    enable(&mut rig);
    save(&mut rig, "enable (opaque until the next open)");
    rig.ok("scene.open", open);
    save(&mut rig, "reopening enabled (typed)");
}

#[test]
fn plugin_importer_registers_and_imports() {
    let mut rig = Rig::ready(project());
    common::write(rig.dir.path(), "assets/note.greet", "hi there");
    let import = json!({"path": "assets/note.greet"});
    assert!(
        rig.call("asset.import", import.clone()).is_err(),
        "no importer claims .greet before the plugin is enabled"
    );
    enable(&mut rig);
    let out = rig.ok("asset.import", import.clone());
    let notes = out["notes"].as_array().unwrap();
    assert!(
        notes.contains(&json!("upper-cased")),
        "the plugin imported it: {out}"
    );
    let sidecar =
        std::fs::read_to_string(rig.dir.path().join("assets/note.greet.import.ron")).unwrap();
    let name = format!("{ID}/{IMPORTER}");
    assert!(
        sidecar.contains(&name),
        "the importer is named by its plugin: {sidecar}"
    );

    rig.ok("plugin.disable", json!({"id": ID}));
    rig.ok("scene.save", json!({}));
    assert!(
        rig.call("asset.import", import).is_err(),
        "a disabled plugin's importer is gone"
    );
}

#[test]
fn plugin_gen_provider_runs_and_restores() {
    let mut rig = Rig::ready(project());
    let listed = |rig: &mut Rig| -> Option<Value> {
        let list = rig.ok("gen.list", json!({}));
        list["providers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == PROVIDER)
            .cloned()
    };
    assert!(listed(&mut rig).is_none());
    enable(&mut rig);
    let provider = listed(&mut rig).expect("the plugin's provider is listed");
    assert_eq!(
        provider["procedural"], true,
        "procedural as declared: {provider}"
    );

    let run = json!({
        "provider": PROVIDER,
        "request": {"words": 3},
        "seed": 1,
        "path": "assets/made.greet",
    });
    rig.ok("gen.run", run);
    let path = rig.dir.path().join("assets/made.greet");
    let made = std::fs::read_to_string(&path).unwrap();
    assert_eq!(made, "hi hey hello", "the plugin's bytes for seed 1");

    std::fs::remove_file(&path).unwrap();
    let restored = rig.ok("gen.restore", json!({}));
    assert_eq!(
        restored["restored"],
        json!(["assets/made.greet"]),
        "{restored}"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), made);

    rig.ok("plugin.disable", json!({"id": ID}));
    assert!(
        listed(&mut rig).is_none(),
        "a disabled plugin's provider is gone"
    );
}
