//! Opaque components across a live disable and re-enable in one engine (M6 review C1, C2;
//! ADR-0142): the disabled plugin's types stay registered, and every opaque path still works.

mod common;

use common::{COMPONENT, ID, Rig, project};
use concordia_api::ApiErrorKind;
use serde_json::{Value, json};

const SCENE: &str = "scenes/test.scene.ron";

/// A prefab holding a greeter, imported by `acme.hello`'s `.greet` importer.
const PREFAB: &str = r#"// Concordia prefab, format 1. Canonical form: `concordia fmt` rewrites this file.
Prefab(
    format: 1,
    id: "0193a1c2-7e40-7000-8000-0000000000d0",
    name: "Greeter Kit",
    root: "0193a1c2-7e40-7000-8000-0000000000d1",
    entities: [
        Entity(
            id: "0193a1c2-7e40-7000-8000-0000000000d1",
            components: {
                "Name": "Kit",
                "acme.hello.Greeter": (
                    count: 3,
                    greeting: "howdy",
                ),
            },
        ),
    ],
)
"#;

/// Enables `acme.hello`, spawns a greeter, saves, disables, saves and reopens: the greeter is
/// opaque while its type is still registered. Returns the greeter's id and the saved bytes.
fn opaque_after_live_disable(rig: &mut Rig) -> (String, String) {
    rig.ok("plugin.enable", json!({"id": ID}));
    let out = rig.ok("hello.greet", json!({"name": "Ada"}));
    let id = out["id"].as_str().unwrap().to_owned();
    rig.ok("scene.save", json!({}));
    let saved = saved(rig);
    rig.ok("plugin.disable", json!({"id": ID}));
    rig.ok("scene.save", json!({}));
    rig.ok("scene.open", json!({"path": SCENE}));
    let view = greeter(rig, &id);
    assert_eq!(view["opaque"], true, "opaque after the reopen: {view}");
    (id, saved)
}

fn saved(rig: &Rig) -> String {
    std::fs::read_to_string(rig.dir.path().join(SCENE)).unwrap()
}

fn greeter(rig: &mut Rig, id: &str) -> Value {
    rig.ok(
        "component.get",
        json!({"entity": id, "component": COMPONENT}),
    )["value"]
        .clone()
}

#[test]
fn opaque_components_duplicate_and_undo_after_a_live_disable() {
    let mut rig = Rig::ready(project());
    let (id, saved_bytes) = opaque_after_live_disable(&mut rig);

    let copies = rig.ok("entity.duplicate", json!({"ids": [id]}));
    let copy = copies["ids"][0].as_str().unwrap().to_owned();
    let copied = greeter(&mut rig, &copy);
    assert_eq!(copied["opaque"], true, "{copied}");
    assert!(
        copied["ron"].as_str().unwrap().contains("\"hello\""),
        "the copy keeps the value: {copied}"
    );

    rig.ok("entity.despawn", json!({"id": id}));
    rig.ok("txn.undo", json!({}));
    let back = greeter(&mut rig, &id);
    assert_eq!(back["opaque"], true, "undo restores it opaque: {back}");
    rig.ok("txn.undo", json!({}));
    rig.ok("scene.save", json!({}));
    assert_eq!(
        saved(&rig),
        saved_bytes,
        "the opaque data saves byte for byte"
    );
}

#[test]
fn a_prefab_with_a_disabled_plugins_components_instantiates_opaque() {
    let mut rig = Rig::ready(project());
    common::write(rig.dir.path(), "assets/kit.greet", PREFAB);
    rig.ok("plugin.enable", json!({"id": ID}));
    let asset = rig.ok("asset.import", json!({"path": "assets/kit.greet"}))["id"]
        .as_str()
        .unwrap()
        .to_owned();
    rig.ok("plugin.disable", json!({"id": ID}));
    rig.ok("scene.save", json!({}));
    rig.ok("scene.open", json!({"path": SCENE}));
    let out = rig.ok(
        "prefab.instantiate",
        json!({"asset": format!("asset:{asset}")}),
    );
    let root = out["root"].as_str().unwrap().to_owned();
    let kit = greeter(&mut rig, &root);
    assert_eq!(kit["opaque"], true, "{kit}");
    assert!(kit["ron"].as_str().unwrap().contains("\"howdy\""), "{kit}");
    rig.ok("scene.save", json!({}));
    assert!(
        saved(&rig).contains("greeting: \"howdy\""),
        "{}",
        saved(&rig)
    );
}

#[test]
fn reenabling_a_plugin_makes_its_opaque_components_typed_again() {
    let mut rig = Rig::ready(project());
    let (id, saved_bytes) = opaque_after_live_disable(&mut rig);
    rig.ok("plugin.enable", json!({"id": ID}));

    let typed = greeter(&mut rig, &id);
    assert_eq!(
        typed,
        json!({"greeting": "hello", "count": 0}),
        "enable is live: the saved value is typed again"
    );
    let check = rig.ok("plugin.check", json!({}));
    assert_eq!(check["missing"], json!([]), "{check}");
    let err = rig
        .call(
            "component.add",
            json!({"entity": id, "component": COMPONENT}),
        )
        .unwrap_err();
    assert_eq!(
        err.kind,
        ApiErrorKind::ValueInvalid,
        "no second greeter: {err:?}"
    );
    rig.ok("scene.save", json!({}));
    assert_eq!(saved(&rig), saved_bytes, "the saved value is kept");
}

#[test]
fn undoing_a_reenable_and_a_despawn_brings_the_value_back_opaque() {
    let mut rig = Rig::ready(project());
    let (id, saved_bytes) = opaque_after_live_disable(&mut rig);
    rig.ok("entity.despawn", json!({"id": id}));
    rig.ok("plugin.enable", json!({"id": ID}));
    rig.ok("txn.undo", json!({}));
    rig.ok("txn.undo", json!({}));
    let back = greeter(&mut rig, &id);
    assert_eq!(back["opaque"], true, "disabled again: {back}");
    rig.ok("txn.redo", json!({}));
    rig.ok("txn.redo", json!({}));
    rig.ok("txn.undo", json!({}));
    rig.ok("txn.undo", json!({}));
    rig.ok("plugin.enable", json!({"id": ID}));
    let typed = greeter(&mut rig, &id);
    assert_eq!(typed, json!({"greeting": "hello", "count": 0}), "{typed}");
    rig.ok("scene.save", json!({}));
    assert_eq!(saved(&rig), saved_bytes);
}

#[test]
fn a_value_that_does_not_fit_stays_opaque_and_read_only_after_a_reenable() {
    let mut rig = Rig::ready(project());
    let (id, _) = opaque_after_live_disable(&mut rig);
    let path = rig.dir.path().join(SCENE);
    let bad = saved(&rig).replace("count: 0,", "count: \"many\",");
    std::fs::write(&path, &bad).unwrap();
    rig.ok("scene.open", json!({"path": SCENE}));
    rig.ok("plugin.enable", json!({"id": ID}));

    let view = greeter(&mut rig, &id);
    assert_eq!(view["opaque"], true, "shown, not hidden: {view}");
    let value = json!({"greeting": "x", "count": 1});
    let writes = [
        (
            "component.add",
            json!({"entity": id, "component": COMPONENT}),
        ),
        (
            "component.set",
            json!({"entity": id, "component": COMPONENT, "value": value}),
        ),
    ];
    for (method, params) in writes {
        let err = rig.call(method, params).unwrap_err();
        assert_eq!(err.kind, ApiErrorKind::NotPermitted, "{method}: {err:?}");
        assert!(err.message.contains("opaque"), "{method}: {}", err.message);
    }
    rig.ok("scene.save", json!({}));
    assert_eq!(saved(&rig), bad, "save keeps the value, no panic");
}
