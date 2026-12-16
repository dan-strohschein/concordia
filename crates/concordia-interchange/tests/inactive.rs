//! The inactive state on import (M21 21.6, ADR-0442): an inactive node lowers to `Inactive`, a
//! hidden one to `Hidden`; the subtree inherits them at run time, so children stay unmarked.

mod common;

use std::path::Path;

use common::*;
use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;
use serde_json::json;

const DEST: &str = "imported/level1";
const SCENE: &str = "imported/level1/scenes/godot-level.scene.ron";

fn lowered(nodes: Vec<IxNode>) -> (IxDocument, ImportPlan) {
    let mut d = doc();
    d.scenes.push(scene("godot:level", nodes));
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(&d, &plan);
    (d, plan)
}

/// The component names of the entity named `name`.
fn components(plan: &ImportPlan, name: &str) -> Vec<String> {
    let s = concordia_scene::read_scene(text(plan, SCENE), &registry()).unwrap();
    let e = s
        .entities
        .iter()
        .find(|e| e.components["Name"].to_json().unwrap() == json!(name))
        .unwrap_or_else(|| panic!("no entity named {name}"));
    e.components.keys().cloned().collect()
}

fn has(plan: &ImportPlan, name: &str, component: &str) -> bool {
    components(plan, name).iter().any(|c| c == component)
}

/// M5's Unity case: a GameObject with `m_IsActive: 0` reaches interchange as `active: false`.
#[test]
fn inactive_gameobject_imports_inactive() {
    let mut off = node("Crate", None);
    off.active = false;
    let (_, plan) = lowered(vec![
        off,
        node("Crate/Lid", Some("Crate")),
        node("Floor", None),
    ]);
    assert!(has(&plan, "Crate", "Inactive"));
    assert!(
        !has(&plan, "Crate", "Hidden"),
        "inactive already implies hidden"
    );
    assert!(
        !has(&plan, "Lid", "Inactive"),
        "the child inherits it at run time"
    );
    assert!(!has(&plan, "Floor", "Inactive"));
    assert!(
        plan.report.entries.iter().all(|e| e.feature != "inactive"),
        "no Approximated entry: the state is kept"
    );
}

#[test]
fn hidden_node_imports_hidden_and_still_active() {
    let mut ghost = node("Ghost", None);
    ghost.visible = false;
    let (_, plan) = lowered(vec![ghost, node("Ghost/Eyes", Some("Ghost"))]);
    assert!(has(&plan, "Ghost", "Hidden"));
    assert!(!has(&plan, "Ghost", "Inactive"));
    assert!(!has(&plan, "Eyes", "Hidden"));
}

#[test]
fn a_prefab_instance_can_hide_a_node() {
    let mut d = doc();
    d.prefabs.push(IxPrefab {
        id: id("godot:door.tscn"),
        name: "door".into(),
        nodes: vec![node("Door", None), node("Hinge", Some("Door"))],
        variant_of: None,
        overrides: Vec::new(),
        removed_components: Vec::new(),
        added_nodes: Vec::new(),
    });
    let mut instance = node("Front", None);
    instance.prefab_instance = Some(IxPrefabInstance {
        prefab: id("godot:door.tscn"),
        overrides: vec![
            IxOverride {
                target: id("Hinge"),
                property_path: "visible".into(),
                value: json!(false),
            },
            IxOverride {
                target: id("Hinge"),
                property_path: "active".into(),
                value: json!(false),
            },
        ],
        removed_components: Vec::new(),
        added_nodes: Vec::new(),
    });
    d.scenes.push(scene("godot:level", vec![instance]));
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert!(has(&plan, "Hinge", "Hidden") && has(&plan, "Hinge", "Inactive"));
    let bad = IxOverride {
        target: id("Hinge"),
        property_path: "visible".into(),
        value: json!("no"),
    };
    if let Some(i) = d.scenes[0].nodes[0].prefab_instance.as_mut() {
        i.overrides = vec![bad];
    }
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert!(!has(&plan, "Hinge", "Hidden"), "a bad value is refused");
    assert!(
        plan.report
            .entries
            .iter()
            .any(|e| e.source_ref.property_path == "visible" && e.severity == Severity::Dropped),
        "and reported"
    );
}

#[test]
fn visible_is_written_only_when_false_and_reads_back() {
    let mut n = node("Ghost", None);
    assert!(serde_json::to_value(&n).unwrap().get("visible").is_none());
    n.visible = false;
    let v = serde_json::to_value(&n).unwrap();
    assert_eq!(v["visible"], json!(false));
    assert_eq!(serde_json::from_value::<IxNode>(v).unwrap(), n);
    let mut old = serde_json::to_value(node("Old", None)).unwrap();
    old.as_object_mut().unwrap().remove("visible");
    assert!(
        serde_json::from_value::<IxNode>(old).unwrap().visible,
        "1.8 files read visible"
    );
}
