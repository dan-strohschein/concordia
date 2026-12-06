//! The open scene keeps a missing plugin's components (M6 6.5a, ADR-0142): read-only, copied
//! by duplicate and prefab instantiation, restored by undo, saved byte for byte.

mod common;

use std::collections::BTreeSet;

use common::Harness;
use concordia_api::ApiErrorKind;
use concordia_evolve::PluginId;
use concordia_scene::{instantiate_prefab, read_prefab_with};
use serde_json::json;

const TURRET: &str = "0193a1c2-7e40-7000-8000-0000000000c1";
const BARREL: &str = "0193a1c2-7e40-7000-8000-0000000000c2";

const SCENE: &str = r#"// Concordia scene, format 1. Canonical form: `concordia fmt` rewrites this file.
Scene(
    format: 1,
    id: "0193a1c2-7e40-7000-8000-0000000000c0",
    name: "Plugins",
    entities: [
        Entity(
            id: "0193a1c2-7e40-7000-8000-0000000000c1",
            components: {
                "Name": "Turret",
                "acme.hello.Spinner": (
                    rate: 1.0e-7,
                    target: Some("0193a1c2-7e40-7000-8000-0000000000c2"),
                ),
            },
        ),
        Entity(
            id: "0193a1c2-7e40-7000-8000-0000000000c2",
            components: {
                "Name": "Barrel",
                "Parent": "0193a1c2-7e40-7000-8000-0000000000c1",
                "acme.hello.Tags": [
                    "barrel",
                ],
            },
        ),
    ],
)
"#;

const PREFAB: &str = r#"// Concordia prefab, format 1. Canonical form: `concordia fmt` rewrites this file.
Prefab(
    format: 1,
    id: "0193a1c2-7e40-7000-8000-0000000000d0",
    name: "Kit",
    root: "0193a1c2-7e40-7000-8000-0000000000d1",
    entities: [
        Entity(
            id: "0193a1c2-7e40-7000-8000-0000000000d1",
            components: {
                "Name": "Kit",
                "acme.hello.Spinner": (
                    rate: 2.0,
                    target: Some("0193a1c2-7e40-7000-8000-0000000000d2"),
                ),
            },
        ),
        Entity(
            id: "0193a1c2-7e40-7000-8000-0000000000d2",
            components: {
                "Name": "Part",
                "Parent": "0193a1c2-7e40-7000-8000-0000000000d1",
            },
        ),
    ],
)
"#;

fn hello() -> PluginId {
    PluginId::new("acme.hello").unwrap()
}

/// An engine that knows plugin `acme.hello` (not loaded), with `SCENE` open.
fn opened() -> Harness {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("scenes")).unwrap();
    std::fs::write(dir.path().join("scenes/p.scene.ron"), SCENE).unwrap();
    let mut h = Harness::with_config(dir, |c| c.known_plugins = BTreeSet::from([hello()]));
    h.ok(
        "session.open",
        json!({"client": "test", "actor": "agent:test"}),
    );
    h.ok("scene.open", json!({"path": "scenes/p.scene.ron"}));
    h
}

fn text(h: &mut Harness) -> String {
    h.ok("scene.text", json!({}))["text"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The RON text of an entity's opaque component, as `component.get` shows it.
fn opaque_ron(h: &mut Harness, entity: &str, component: &str) -> String {
    let value = h.ok(
        "component.get",
        json!({"entity": entity, "component": component}),
    )["value"]
        .clone();
    assert_eq!(value["opaque"], json!(true), "{value}");
    assert_eq!(value["plugin"], json!("acme.hello"), "{value}");
    value["ron"].as_str().unwrap().to_owned()
}

#[test]
fn opening_and_saving_keeps_plugin_components_byte_identical() {
    let mut h = opened();
    assert_eq!(text(&mut h), SCENE);
    h.ok("scene.save", json!({}));
    let saved = std::fs::read_to_string(h.dir.path().join("scenes/p.scene.ron")).unwrap();
    assert_eq!(saved, SCENE);
    assert_eq!(
        opaque_ron(&mut h, BARREL, "acme.hello.Tags"),
        "[\n    \"barrel\",\n]"
    );
}

#[test]
fn setting_an_opaque_component_names_the_missing_plugin() {
    let mut h = opened();
    let calls = [
        (
            "component.set",
            json!({"entity": TURRET, "component": "acme.hello.Spinner", "value": {}}),
        ),
        (
            "component.patch",
            json!({"entity": TURRET, "component": "acme.hello.Spinner", "patch": {"rate": 1.0}}),
        ),
        (
            "component.add",
            json!({"entity": BARREL, "component": "acme.hello.Spinner"}),
        ),
        (
            "component.remove",
            json!({"entity": BARREL, "component": "acme.hello.Tags"}),
        ),
    ];
    for (method, params) in calls {
        let err = h.err(method, params);
        assert_eq!(err.kind, ApiErrorKind::NotPermitted, "{method}: {err:?}");
        assert!(
            err.message.contains("acme.hello"),
            "{method}: {}",
            err.message
        );
        assert_eq!(err.data.extra["plugin"], json!("acme.hello"), "{method}");
        let suggestions = err.data.suggestions.join("\n");
        assert!(
            suggestions.contains("concordia plugin add acme.hello"),
            "{method}: {suggestions}"
        );
        assert!(
            suggestions.contains("plugin.enable"),
            "{method}: {suggestions}"
        );
    }
    assert_eq!(text(&mut h), SCENE, "nothing changed");
    assert!(opaque_ron(&mut h, TURRET, "acme.hello.Spinner").contains("rate: 1.0e-7"));

    let other = h.err(
        "component.set",
        json!({"entity": TURRET, "component": "acme.other.Thing", "value": 1}),
    );
    assert_eq!(
        other.kind,
        ApiErrorKind::ComponentNotRegistered,
        "an unknown plugin is still an unknown component"
    );
}

#[test]
fn despawn_and_undo_restore_opaque_components() {
    let mut h = opened();
    h.ok("entity.despawn", json!({"id": BARREL}));
    assert!(!text(&mut h).contains("acme.hello.Tags"));
    h.ok("txn.undo", json!({}));
    assert_eq!(text(&mut h), SCENE, "undo restores the opaque entries");
    h.ok("txn.redo", json!({}));
    assert!(!text(&mut h).contains("acme.hello.Tags"));
    h.ok("txn.undo", json!({}));

    h.ok("entity.despawn", json!({"id": TURRET}));
    let gone = text(&mut h);
    assert!(!gone.contains("acme.hello.Spinner"), "{gone}");
    h.ok("txn.undo", json!({}));
    assert_eq!(text(&mut h), SCENE);
    h.ok("scene.save", json!({}));
    let saved = std::fs::read_to_string(h.dir.path().join("scenes/p.scene.ron")).unwrap();
    assert_eq!(saved, SCENE);
}

#[test]
fn opaque_component_survives_duplicate_and_prefab() {
    let mut h = opened();
    let copies = h.ok("entity.duplicate", json!({"ids": [TURRET]}))["ids"].clone();
    let copy = copies[0].as_str().unwrap().to_owned();
    let children = h.ok(
        "query.run",
        json!({"with": ["Parent"], "where": [{"path": "Parent", "op": "eq", "value": copy}]}),
    );
    let rows = children["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 1, "{children}");
    let copied_barrel = rows[0]["id"].as_str().unwrap().to_owned();
    assert_ne!(copied_barrel, BARREL);
    let spinner = opaque_ron(&mut h, &copy, "acme.hello.Spinner");
    assert!(
        spinner.contains(&format!("target: Some({copied_barrel:?})")),
        "the reference follows the copy: {spinner}"
    );
    assert_eq!(
        opaque_ron(&mut h, &copied_barrel, "acme.hello.Tags"),
        "[\n    \"barrel\",\n]"
    );
    h.ok("txn.undo", json!({}));
    assert_eq!(text(&mut h), SCENE, "one undo removes the copies");

    let options = h.engine.scene_read_options();
    let prefab = read_prefab_with(PREFAB, h.engine.registry(), &options).unwrap();
    let (root, ops) = instantiate_prefab(&prefab, h.engine.ids_mut()).unwrap();
    h.engine
        .commit_edits_as("agent:test".parse().unwrap(), "Instantiate Kit", ops)
        .unwrap();
    let root = root.to_string();
    let part = h.ok(
        "query.run",
        json!({"with": ["Parent"], "where": [{"path": "Parent", "op": "eq", "value": root}]}),
    )["rows"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let spinner = opaque_ron(&mut h, &root, "acme.hello.Spinner");
    assert!(
        spinner.contains(&format!("target: Some({part:?})")),
        "the prefab's reference is remapped: {spinner}"
    );
}

#[test]
fn opaque_components_are_not_writable_in_play() {
    let mut h = opened();
    h.ok("sim.play", json!({}));
    let err = h.err(
        "component.set",
        json!({"entity": TURRET, "component": "acme.hello.Spinner", "value": {}, "world": "play"}),
    );
    assert_eq!(err.kind, ApiErrorKind::NotPermitted, "{err:?}");
    let seen = h.ok(
        "component.get",
        json!({"entity": TURRET, "component": "acme.hello.Spinner", "world": "play"}),
    )["value"]
        .clone();
    assert_eq!(seen["opaque"], json!(true), "{seen}");
    h.ok("sim.step", json!({"ticks": 3}));
    h.ok("sim.stop", json!({}));
    assert_eq!(
        text(&mut h),
        SCENE,
        "play never touches the edit world's opaque values"
    );
}

#[test]
fn unknown_plugin_components_stay_unregistered_for_every_write() {
    let mut h = opened();
    let calls = [
        (
            "component.add",
            json!({"entity": TURRET, "component": "acme.other.Thing"}),
        ),
        (
            "component.patch",
            json!({"entity": TURRET, "component": "acme.other.Thing", "patch": {}}),
        ),
        (
            "component.remove",
            json!({"entity": TURRET, "component": "acme.other.Thing"}),
        ),
    ];
    for (method, params) in calls {
        let err = h.err(method, params);
        assert_eq!(
            err.kind,
            ApiErrorKind::ComponentNotRegistered,
            "{method}: {err:?}"
        );
    }
}

#[test]
fn getting_a_missing_opaque_component_is_an_unknown_component() {
    let get = |h: &mut Harness, entity: &str| {
        h.err(
            "component.get",
            json!({"entity": entity, "component": "acme.hello.Spinner"}),
        )
        .kind
    };
    let mut h = opened();
    assert_eq!(
        get(&mut h, BARREL),
        ApiErrorKind::ComponentNotRegistered,
        "the entity lacks it"
    );
    assert_eq!(
        get(&mut h, "0193a1c2-7e40-7000-8000-0000000000ff"),
        ApiErrorKind::ComponentNotRegistered,
        "no such entity"
    );
    let mut empty = Harness::with_config(tempfile::tempdir().unwrap(), |c| {
        c.known_plugins = BTreeSet::from([hello()])
    });
    assert_eq!(
        get(&mut empty, TURRET),
        ApiErrorKind::ComponentNotRegistered,
        "no scene open"
    );
}

#[test]
fn a_malformed_opaque_value_is_a_value_error_on_save() {
    let mut h = opened();
    let forged = concordia_command::EditOp::Opaque {
        id: TURRET.parse().unwrap(),
        component: "acme.hello.Forged".into(),
        value: Some(json!({
            "name": "acme.hello.Forged",
            "plugin": "acme.hello",
            "value": {"Num": "1),\n    evil: ("},
        })),
    };
    h.engine
        .commit_edits_as("agent:test".parse().unwrap(), "forge", vec![forged])
        .unwrap();
    let err = h.err("scene.text", json!({}));
    assert_eq!(err.kind, ApiErrorKind::ValueInvalid, "{err:?}");
    assert_eq!(err.kind.code(), -32003);
    assert!(
        err.message
            .starts_with("opaque component \"acme.hello.Forged\": it is not a scene value"),
        "{}",
        err.message
    );
    assert_eq!(err.data.extra["component"], json!("acme.hello.Forged"));
}
