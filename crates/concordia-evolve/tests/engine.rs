//! Plugins in the engine (M6 6.5b, ADR-0143): `plugin.*`, live enable and disable through
//! `concordia.toml`, attribution, missing plugins.

mod common;

use std::sync::Arc;

use common::{COMPONENT, ID, IMPORTER, PROVIDER, PROVIDER_VERSION, Rig, Setup, TOML, project};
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
fn forwarded_provider_reports_its_declared_version() {
    let mut rig = Rig::ready(project());
    enable(&mut rig);
    let list = rig.ok("gen.list", json!({}));
    let provider = list["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["id"] == PROVIDER)
        .cloned()
        .expect("the plugin's provider is listed");
    assert_eq!(
        provider["version"],
        json!(PROVIDER_VERSION),
        "the declared version, not one derived from the plugin build: {provider}"
    );
}

#[test]
fn forwarded_provider_returns_its_info() {
    let mut rig = Rig::ready(project());
    enable(&mut rig);
    let run = json!({
        "provider": PROVIDER,
        "request": {"words": 3},
        "seed": 1,
        "path": "assets/made.greet",
    });
    let made = rig.ok("gen.run", run);
    assert_eq!(made["info"], json!({"words": 3}), "{made}");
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

fn last_label(rig: &mut Rig) -> Value {
    let history = rig.ok("txn.history", json!({}));
    history["entries"].as_array().unwrap().last().unwrap()["label"].clone()
}

fn row(rig: &mut Rig, id: &str) -> Value {
    let list = rig.ok("plugin.list", json!({}));
    let rows = list["plugins"].as_array().unwrap();
    rows.iter().find(|r| r["id"] == id).cloned().unwrap()
}

#[test]
fn disable_writes_the_toml_as_one_undo_step() {
    let mut rig = Rig::ready(project());
    enable(&mut rig);
    rig.ok("plugin.disable", json!({"id": ID}));
    assert_eq!(rig.toml(), TOML, "enabled = false again, comments kept");
    assert_eq!(last_label(&mut rig), "plugin.disable acme.hello");
    rig.ok("txn.undo", json!({}));
    assert_eq!(rig.toml(), TOML.replace(", enabled = false", ""));
    assert!(
        rig.has_method("hello.greet"),
        "undoing the disable loads it again"
    );
}

#[test]
fn reload_replaces_the_importer_and_provider_it_had() {
    let host =
        common::host::LinkedHost::hello().reloading(ID, || Box::new(common::host::HelloBare));
    let setup = Setup {
        host: Arc::new(host),
        ..Setup::default()
    };
    let mut rig = Rig::build(project(), setup);
    rig.ok(
        "scene.new",
        json!({"path": "scenes/test.scene.ron", "name": "Test"}),
    );
    enable(&mut rig);
    common::write(rig.dir.path(), "assets/note.greet", "hi");
    rig.ok("asset.import", json!({"path": "assets/note.greet"}));
    rig.ok("plugin.reload", json!({"id": ID}));
    let list = rig.ok("gen.list", json!({}));
    let ids: Vec<&Value> = list["providers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| &p["id"])
        .collect();
    assert!(
        !ids.contains(&&json!(PROVIDER)),
        "the old provider is gone: {ids:?}"
    );
    common::write(rig.dir.path(), "assets/other.greet", "hey");
    assert!(
        rig.call("asset.import", json!({"path": "assets/other.greet"}))
            .is_err(),
        "the old importer is gone"
    );
}

#[test]
fn undoing_an_enable_during_play_unloads_after_sim_stop() {
    let mut rig = Rig::ready(project());
    enable(&mut rig);
    rig.ok("sim.step", json!({"ticks": 1}));
    rig.ok("txn.undo", json!({}));
    assert_eq!(rig.toml(), TOML);
    assert!(
        rig.has_method("hello.greet"),
        "kept while the play world runs"
    );
    rig.ok("sim.stop", json!({}));
    rig.ok("plugin.list", json!({}));
    assert!(
        !rig.has_method("hello.greet"),
        "unloaded at the next call after sim.stop"
    );
    assert_eq!(row(&mut rig, ID)["loaded"], false);
}

#[test]
fn a_plugin_that_fails_to_load_is_listed_and_not_retried() {
    let dir = project();
    common::add_plugin(dir.path(), "acme.broken", true);
    let mut rig = Rig::ready(dir);
    assert_eq!(rig.host.attempts("acme.broken"), 1, "tried once at start");
    let broken = row(&mut rig, "acme.broken");
    assert_eq!(broken["loaded"], false, "{broken}");
    let error = broken["error"].as_str().unwrap_or_default();
    assert!(error.contains("not linked"), "{broken}");
    enable(&mut rig);
    assert_eq!(
        rig.host.attempts("acme.broken"),
        1,
        "a concordia.toml change doesn't retry a failed plugin"
    );
    let err = rig
        .call("plugin.enable", json!({"id": "acme.broken"}))
        .unwrap_err();
    assert!(err.message.contains("not linked"), "{err:?}");
    rig.ok("plugin.disable", json!({"id": "acme.broken"}));
    let broken = row(&mut rig, "acme.broken");
    assert_eq!(
        broken["error"],
        Value::Null,
        "a disabled plugin has no load error: {broken}"
    );
}

#[test]
fn a_plugin_describing_itself_as_another_is_refused() {
    let dir = project();
    common::add_plugin(dir.path(), "acme.liar", false);
    let host = common::host::LinkedHost::hello()
        .link_as("acme.liar", ID, || Box::new(common::host::Hello));
    let setup = Setup {
        host: Arc::new(host),
        ..Setup::default()
    };
    let mut rig = Rig::build(dir, setup);
    rig.ok(
        "scene.new",
        json!({"path": "scenes/test.scene.ron", "name": "Test"}),
    );
    let err = rig
        .call("plugin.enable", json!({"id": "acme.liar"}))
        .unwrap_err();
    assert!(
        err.message.contains("describes itself as acme.hello"),
        "{err:?}"
    );
    assert!(!rig.has_method("hello.greet"), "nothing of it stays");
    assert!(
        rig.toml()
            .contains("\"acme.liar\" = { path = \"plugins/acme.liar\", enabled = false }"),
        "concordia.toml is untouched"
    );
}

#[test]
fn a_plugin_whose_provider_fails_leaves_no_methods() {
    let dir = project();
    common::add_plugin(dir.path(), "acme.badgen", false);
    let host =
        common::host::LinkedHost::hello().link("acme.badgen", || Box::new(common::host::BadGen));
    let setup = Setup {
        host: Arc::new(host),
        ..Setup::default()
    };
    let mut rig = Rig::build(dir, setup);
    rig.ok(
        "scene.new",
        json!({"path": "scenes/test.scene.ron", "name": "Test"}),
    );
    let err = rig
        .call("plugin.enable", json!({"id": "acme.badgen"}))
        .unwrap_err();
    assert!(err.message.contains("unknown kind"), "{err:?}");
    assert!(
        !rig.has_method("badgen.ping"),
        "its methods are removed again"
    );
    assert_eq!(row(&mut rig, "acme.badgen")["loaded"], false);
}

#[test]
fn enable_without_an_open_scene_loads_nothing() {
    let mut rig = Rig::new(project());
    let err = rig.call("plugin.enable", json!({"id": ID})).unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::NoSceneOpen, "{err:?}");
    assert!(
        !rig.has_method("hello.greet"),
        "the fresh load is rolled back"
    );
    assert_eq!(rig.toml(), TOML);
    assert_eq!(row(&mut rig, ID)["loaded"], false);
}

#[test]
fn enabled_plugin_roles_reach_the_studio_roster() {
    let dir = project();
    concordia_studio::init(dir.path(), std::path::Path::new("studio")).unwrap();
    // Only the director: the other default roles need tools this engine doesn't serve.
    let off = [
        "animator",
        "composer",
        "gameplay-programmer",
        "level-designer",
        "modeler",
        "qa-playtester",
        "sound-designer",
        "tech-artist",
        "ui-ux",
        "vfx-artist",
        "writer",
    ];
    for role in off {
        std::fs::remove_file(dir.path().join(format!("studio/agents/{role}.md"))).unwrap();
    }
    let mut team = "[team]\nname = \"t\"\ndirector = \"director\"\n".to_owned();
    team += "\n[plugins.\"acme.hello\"]\nroles = [\"greeter\"]\n";
    common::write(dir.path(), "studio/team.toml", &team);
    let setup = Setup {
        studio: true,
        ..Setup::default()
    };
    let mut rig = Rig::build(dir, setup);
    rig.ok(
        "scene.new",
        json!({"path": "scenes/test.scene.ron", "name": "Test"}),
    );
    let greeter = |rig: &mut Rig| -> Option<Value> {
        let roster = rig.ok("studio.roster", json!({}));
        roster["roles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|r| r["role"] == "plugin-acme-hello-greeter")
            .cloned()
    };
    assert!(greeter(&mut rig).is_none(), "not loaded: not offered");
    enable(&mut rig);
    let role = greeter(&mut rig).expect("offered once loaded");
    assert_eq!(
        role["mcp_tools"],
        json!(["entity_get", "hello_greet"]),
        "{role}"
    );
    rig.ok("plugin.disable", json!({"id": ID}));
    assert!(greeter(&mut rig).is_none(), "withdrawn on disable");
}

#[test]
fn plugin_check_is_ok_without_errors() {
    let mut rig = Rig::ready(project());
    let check = rig.ok("plugin.check", json!({}));
    let errors = check["problems"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["severity"] == "error");
    assert_eq!(check["ok"], !errors, "{check}");
    common::write(rig.dir.path(), "plugins/hello/evolve.toml", "not toml [");
    let check = rig.ok("plugin.check", json!({}));
    assert_eq!(check["ok"], false, "a broken manifest is an error: {check}");
}

#[test]
fn disable_during_play_names_entities_holding_only_opaque_components() {
    let mut rig = Rig::ready(project());
    enable(&mut rig);
    let id = greet(&mut rig, "Ada");
    rig.ok("scene.save", json!({}));
    rig.ok("plugin.disable", json!({"id": ID}));
    rig.ok("scene.save", json!({}));
    rig.ok("scene.open", json!({"path": "scenes/test.scene.ron"}));
    rig.ok("sim.step", json!({"ticks": 1}));
    let err = rig.call("plugin.disable", json!({"id": ID})).unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::NotPermitted, "{err:?}");
    let data = err.to_jsonrpc()["data"].clone();
    assert_eq!(
        data["entities"],
        json!([id]),
        "the opaque holder is named: {data}"
    );
}

#[test]
fn methods_events_follow_only_real_changes() {
    let dir = project();
    common::write(
        dir.path(),
        "concordia.toml",
        &TOML.replace(", enabled = false", ""),
    );
    let mut rig = Rig::new(dir);
    assert!(rig.has_method("hello.greet"), "loaded at start");
    rig.ok("events.subscribe", json!({"topics": ["methods"]}));
    rig.ok("plugin.list", json!({}));
    rig.ok("plugin.list", json!({}));
    let methods_events = |rig: &Rig| {
        let events = rig.events.lock().unwrap();
        events
            .iter()
            .filter(|e| e["params"]["topic"] == json!(Topic::methods))
            .count()
    };
    assert_eq!(methods_events(&rig), 0, "the start's methods are not news");
    rig.ok(
        "scene.new",
        json!({"path": "scenes/test.scene.ron", "name": "Test"}),
    );
    rig.ok("plugin.disable", json!({"id": ID}));
    rig.ok("plugin.list", json!({}));
    rig.ok("plugin.list", json!({}));
    assert_eq!(methods_events(&rig), 1, "one event per change");
}

#[test]
fn an_undeclared_provider_version_survives_a_minor_update() {
    let host = common::host::LinkedHost::default()
        .link(ID, || Box::new(common::host::HelloUndeclared))
        .reloading(ID, || Box::new(common::host::HelloUndeclared));
    let setup = Setup {
        host: Arc::new(host),
        ..Setup::default()
    };
    let mut rig = Rig::build(project(), setup);
    rig.ok(
        "scene.new",
        json!({"path": "scenes/test.scene.ron", "name": "Test"}),
    );
    enable(&mut rig);
    let version = |rig: &mut Rig| -> Value {
        let list = rig.ok("gen.list", json!({}));
        let provider = list["providers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == PROVIDER)
            .cloned();
        provider.expect("listed")["version"].clone()
    };
    assert_eq!(version(&mut rig), json!(1), "the plugin's major (1.0.0)");
    let run = json!({"provider": PROVIDER, "request": {"words": 2}, "seed": 4, "path": "assets/kept.greet"});
    rig.ok("gen.run", run);

    // A rebuild at 1.4.0: same major, so the recipe still matches.
    let manifest = rig.dir.path().join("plugins/hello/evolve.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(
        &manifest,
        text.replace("version = \"1.0.0\"", "version = \"1.4.0\""),
    )
    .unwrap();
    rig.ok("plugin.reload", json!({"id": ID}));
    assert_eq!(version(&mut rig), json!(1));
    let path = rig.dir.path().join("assets/kept.greet");
    let made = std::fs::read(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    let restored = rig.ok("gen.restore", json!({}));
    assert_eq!(
        restored["restored"],
        json!(["assets/kept.greet"]),
        "{restored}"
    );
    assert_eq!(std::fs::read(&path).unwrap(), made);
}

#[test]
fn reload_swaps_in_process_importers_without_duplicates() {
    let host = common::host::LinkedHost::hello()
        .reloading(ID, || Box::new(common::host::Hello))
        .importing(ID, || vec![Arc::new(common::host::StubImporter)]);
    let setup = Setup {
        host: Arc::new(host),
        ..Setup::default()
    };
    let mut rig = Rig::build(project(), setup);
    rig.ok(
        "scene.new",
        json!({"path": "scenes/test.scene.ron", "name": "Test"}),
    );
    let stubs = |rig: &Rig| {
        let db = rig.engine.state::<concordia_assets::AssetDb>().unwrap();
        db.importers()
            .iter()
            .filter(|i| i.name() == "stubx")
            .count()
    };
    enable(&mut rig);
    assert_eq!(stubs(&rig), 1);
    rig.ok("plugin.reload", json!({"id": ID}));
    assert_eq!(stubs(&rig), 1, "the reload's instance replaced the old one");
    rig.ok("plugin.disable", json!({"id": ID}));
    assert_eq!(stubs(&rig), 0);
}

type Make = fn() -> Box<dyn concordia_evolve_api::Plugin>;

fn takes_texture() -> Box<dyn concordia_evolve_api::Plugin> {
    Box::new(common::host::TakesTexture)
}

fn copies_words() -> Box<dyn concordia_evolve_api::Plugin> {
    Box::new(common::host::CopiesWords)
}

fn imports_stubx() -> Box<dyn concordia_evolve_api::Plugin> {
    Box::new(common::host::ImportsStubx)
}

/// A rig whose project also lists `extra` (disabled), each linked to its plugin, a scene open.
fn rig_with(extra: &[(&str, Make)], setup: Setup) -> Rig {
    let dir = project();
    let mut host = common::host::LinkedHost::hello()
        .importing(ID, || vec![Arc::new(common::host::StubImporter)]);
    for (id, make) in extra {
        common::add_plugin(dir.path(), id, false);
        host = host.link(id, *make);
    }
    let setup = Setup {
        host: Arc::new(host),
        ..setup
    };
    let mut rig = Rig::build(dir, setup);
    rig.ok(
        "scene.new",
        json!({"path": "scenes/test.scene.ron", "name": "Test"}),
    );
    rig
}

/// The `gen.list` provider ids.
fn provider_ids(rig: &mut Rig) -> Vec<String> {
    let list = rig.ok("gen.list", json!({}));
    list["providers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap().to_owned())
        .collect()
}

/// Whether the built-in `texture` provider (not a plugin's) serves `texture`.
fn texture_is_built_in(rig: &Rig) -> bool {
    let registry = rig
        .engine
        .state::<concordia_gen::ProviderRegistry>()
        .unwrap();
    registry
        .get("texture")
        .is_some_and(|p| p.request_schema() != json!({"type": "object"}))
}

#[test]
fn a_forwarded_provider_cannot_take_a_built_in_id() {
    let mut rig = rig_with(&[("acme.texture", takes_texture)], Setup::default());
    assert!(texture_is_built_in(&rig));
    let err = rig
        .call("plugin.enable", json!({"id": "acme.texture"}))
        .unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::NotPermitted, "{err:?}");
    for owner in ["texture", "the engine", "plugin acme.texture"] {
        assert!(err.message.contains(owner), "{owner}: {err:?}");
    }
    assert!(texture_is_built_in(&rig), "the built-in still serves");
    assert!(!rig.has_method("texture.ping"), "nothing of it stays");
    assert_eq!(row(&mut rig, "acme.texture")["loaded"], false);

    rig.ok("plugin.disable", json!({"id": "acme.texture"}));
    assert!(texture_is_built_in(&rig), "disabling it removes nothing");
    assert!(provider_ids(&mut rig).contains(&"texture".to_owned()));
}

#[test]
fn a_second_plugin_reusing_a_first_plugins_provider_id_is_refused() {
    let mut rig = rig_with(&[("acme.copy", copies_words)], Setup::default());
    enable(&mut rig);
    let err = rig
        .call("plugin.enable", json!({"id": "acme.copy"}))
        .unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::NotPermitted, "{err:?}");
    for owner in [PROVIDER, "plugin acme.hello", "plugin acme.copy"] {
        assert!(err.message.contains(owner), "{owner}: {err:?}");
    }
    rig.ok("plugin.disable", json!({"id": "acme.copy"}));
    let run = json!({
        "provider": PROVIDER,
        "request": {"words": 2},
        "seed": 1,
        "path": "assets/two.greet",
    });
    rig.ok("gen.run", run);
}

#[test]
fn a_forwarded_importer_cannot_shadow_a_registered_extension() {
    // Another plugin's (acme.hello's in-process `stubx` importer)…
    let mut rig = rig_with(&[("acme.stubby", imports_stubx)], Setup::default());
    enable(&mut rig);
    let err = rig
        .call("plugin.enable", json!({"id": "acme.stubby"}))
        .unwrap_err();
    assert_eq!(err.kind, ApiErrorKind::NotPermitted, "{err:?}");
    for owner in ["stubx", "plugin acme.hello", "plugin acme.stubby"] {
        assert!(err.message.contains(owner), "{owner}: {err:?}");
    }
    assert!(!rig.has_method("stubby.ping"), "nothing of it stays");

    // …and the engine's own.
    let setup = Setup {
        importers: vec![Arc::new(common::host::StubImporter)],
        ..Setup::default()
    };
    let mut rig = rig_with(&[("acme.stubby", imports_stubx)], setup);
    let err = rig
        .call("plugin.enable", json!({"id": "acme.stubby"}))
        .unwrap_err();
    for owner in ["stubx", "the engine", "plugin acme.stubby"] {
        assert!(err.message.contains(owner), "{owner}: {err:?}");
    }
    rig.ok("plugin.disable", json!({"id": "acme.stubby"}));
    let db = rig.engine.state::<concordia_assets::AssetDb>().unwrap();
    let stubs: Vec<&str> = db
        .importers()
        .iter()
        .filter(|i| i.extensions().contains(&"stubx"))
        .map(|i| i.name())
        .collect();
    assert_eq!(stubs, ["stubx"], "the engine's importer stays alone");
}
