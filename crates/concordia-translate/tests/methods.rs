//! The `translate.*` methods' filters and refusals (M5 5.7), on our mini Godot project.

mod common;

use common::{ACTOR, Rig, mini};
use concordia_interchange::{IxScriptLanguage, IxScriptRef, UnitWriter};
use concordia_translate::unit::TranslateUnits;
use serde_json::{Value, json};

/// A rig holding units for `ids`, as an import writes them.
fn rig_with_units(ids: &[&str]) -> Rig {
    let rig = Rig::new();
    for id in ids {
        let file = TranslateUnits
            .unit(&IxScriptRef {
                unit_id: (*id).into(),
                language: IxScriptLanguage::GdScript,
                source_path: (*id).into(),
                field_values: Default::default(),
                singleton: None,
            })
            .unwrap();
        rig.write(&file.path, &file.text);
    }
    rig
}

fn source() -> String {
    mini().to_str().unwrap().to_owned()
}

fn ids(list: &Value) -> Vec<&str> {
    list["units"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["id"].as_str().unwrap())
        .collect()
}

#[test]
fn translate_list_ready_keeps_units_whose_dependencies_are_verified() {
    let mut rig = rig_with_units(&["scripts/base_actor.gd", "scripts/hero.gd"]);
    let all = rig.ok("translate.list", json!({"source": source()}));
    let unit = |id: &str| {
        all["units"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| u["id"] == id)
            .unwrap()
            .clone()
    };
    assert_eq!(unit("scripts/base_actor.gd")["ready"], true, "{all:#}");
    let hero = unit("scripts/hero.gd");
    assert!(
        hero["dependencies"]
            .as_array()
            .unwrap()
            .contains(&json!("scripts/base_actor.gd")),
        "{hero:#}"
    );
    assert_eq!(hero["ready"], false, "base_actor isn't verified: {hero:#}");
    let ready = rig.ok("translate.list", json!({"source": source(), "ready": true}));
    assert_eq!(ids(&ready), ["scripts/base_actor.gd"]);
    let err = rig
        .call("translate.list", json!({"ready": true}))
        .unwrap_err();
    assert!(err.message.contains("ready needs source"), "{err:?}");
    let plain = rig.ok("translate.list", json!({}));
    assert_eq!(ids(&plain).len(), 2);
}

#[test]
fn translate_inspect_separates_dependencies_from_dependents() {
    let mut rig = Rig::new();
    let out = rig.ok(
        "translate.inspect",
        json!({"source": source(), "script": "scripts/base_actor.gd"}),
    );
    let from: Vec<&str> = out["dependents"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["from"].as_str().unwrap())
        .collect();
    assert!(from.contains(&"res://scripts/hero.gd"), "{out:#}");
    assert!(
        out["dependents"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["to"] == "res://scripts/base_actor.gd"),
        "{out:#}"
    );
}

#[test]
fn translate_map_filters_by_status() {
    let mut rig = Rig::new();
    let out = rig.ok("translate.map", json!({"status": "Partial"}));
    let entries = out["entries"].as_array().unwrap();
    assert!(!entries.is_empty());
    assert!(entries.iter().all(|e| e["status"] == "Partial"), "{out:#}");
}

#[test]
fn translate_scaffold_takes_a_script_suites_or_both_but_not_neither() {
    let mut rig = Rig::new();
    let count = |out: &Value| out["files"].as_array().unwrap().len();
    let script = rig.ok(
        "translate.scaffold",
        json!({"source": source(), "script": "scripts/weapon.gd"}),
    );
    assert_eq!(count(&script), 1);
    let suites = rig.ok(
        "translate.scaffold",
        json!({"source": source(), "suites": [{"path": "tests/test_weapon.gd", "name": "Weapon"}]}),
    );
    assert_eq!(count(&suites), 1);
    let err = rig
        .call("translate.scaffold", json!({"source": source()}))
        .unwrap_err();
    assert!(
        err.message.contains("name a script, suites, or both"),
        "{err:?}"
    );
}

#[test]
fn translate_oracle_trace_names_may_have_dashes_but_not_slashes() {
    let mut rig = Rig::new();
    rig.write(
        "port/oracle/t.trace.json",
        r#"{"kind": "trace", "hz": 60, "frames": 5, "samples": []}"#,
    );
    rig.write(
        "port/oracle/t.bindings.ron",
        "(scene: \"scenes/main.scene.ron\")",
    );
    let trace = |name: &str| json!({"trace": {"trace": "port/oracle/t.trace.json", "bindings": "port/oracle/t.bindings.ron", "name": name}, "actor": ACTOR});
    let out = rig.ok("translate.oracle", trace("walk-to-door"));
    assert_eq!(out["playtest"], "port/oracle/walk-to-door.playtest.ron");
    let err = rig
        .call("translate.oracle", trace("../escape"))
        .unwrap_err();
    assert!(err.message.contains("trace name"), "{err:?}");
}
