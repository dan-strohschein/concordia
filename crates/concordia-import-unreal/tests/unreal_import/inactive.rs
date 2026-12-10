//! The inactive state (M21 21.6, ADR-0442): a component hidden in game (`bHiddenInGame`, or
//! `bVisible` false; bundle 1.0's `hidden_in_game` and `visible`) imports hidden. Entities inherit
//! hiding, so a hidden component that has shown components or actors attached is Approximated.

use std::path::Path;

use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;
use concordia_scene::builtin::Hidden;
use serde_json::{Value, json};

use crate::common::*;

/// A copy of the sample with `props` merged into component `component` of actor `actor`.
fn with_props(edits: &[(&str, &str, Value)]) -> tempfile::TempDir {
    edited(|root| {
        edit_json(root, LEVEL_FILE, |level| {
            for (actor, component, props) in edits {
                set_props(level_node(level, actor), component, props);
            }
        })
    })
}

fn set_props(actor: &mut Value, component: &str, props: &Value) {
    let raw = actor["components"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .map(|c| &mut c["Unknown"]["raw"])
        .find(|r| r["name"] == component)
        .unwrap_or_else(|| panic!("no component {component}"));
    for (k, v) in props.as_object().unwrap() {
        raw["properties"][k] = v.clone();
    }
}

/// How many entities the lowered level marks `Hidden`.
fn hidden_entities(doc: &IxDocument, root: &Path) -> usize {
    let plan = lowered(doc, root);
    assert_no_silent_drop(doc, &plan);
    let scene = plan
        .files
        .iter()
        .find(|f| f.path.ends_with("Courtyard.scene.ron"))
        .expect("the level's scene");
    let lower::PlannedContent::Text(text) = &scene.content else {
        panic!("scenes are text")
    };
    concordia_scene::read_components::<Hidden>(text, "Hidden")
        .unwrap()
        .len()
}

/// Every node the importer hid.
fn hidden_nodes(doc: &IxDocument) -> Vec<&str> {
    doc.scenes
        .iter()
        .flat_map(|s| &s.nodes)
        .filter(|n| !n.visible)
        .map(|n| n.id.as_str().trim_start_matches(ACTOR))
        .collect()
}

/// No `visible` or `hidden_in_game` left among a node's unread properties.
fn read_visibility(node: &IxNode) -> bool {
    !node.components.iter().any(|c| match c {
        IxComponent::Unknown { raw, .. } => {
            raw["properties"].get("visible").is_some()
                || raw["properties"].get("hidden_in_game").is_some()
        }
        _ => false,
    })
}

#[test]
fn the_sample_has_no_hidden_components() {
    let doc = sample();
    assert!(hidden_nodes(&doc).is_empty());
    assert!(entries(&doc, "hidden").is_empty());
    assert_eq!(hidden_entities(&doc, &sample_root()), 0);
}

#[test]
fn a_hidden_root_component_hides_its_actor() {
    let dir = with_props(&[
        ("Crate_1", "StaticMeshComponent0", json!({"visible": false})),
        (
            "Orb_1",
            "StaticMeshComponent0",
            json!({"hidden_in_game": true}),
        ),
    ]);
    let doc = read(dir.path());
    assert_eq!(hidden_nodes(&doc), vec!["Crate_1", "Orb_1"]);
    assert!(node(&doc, "Crate_1#glb").visible, "the mesh inherits it");
    assert!(read_visibility(node(&doc, "Crate_1")));
    assert!(
        entries(&doc, "hidden").is_empty(),
        "mapped exactly: nothing is attached to them"
    );
    assert_eq!(hidden_entities(&doc, dir.path()), 2);
}

#[test]
fn a_hidden_attached_component_hides_its_node_only() {
    let dir = with_props(&[("BP_Door_C_1", "DoorMesh", json!({"hidden_in_game": true}))]);
    let doc = read(dir.path());
    assert_eq!(hidden_nodes(&doc), vec!["BP_Door_C_1/DoorMesh"]);
    assert!(node(&doc, "BP_Door_C_1").visible);
    assert!(node(&doc, "BP_Door_C_1/Trigger").visible);
    assert!(read_visibility(node(&doc, "BP_Door_C_1/DoorMesh")));
    assert!(entries(&doc, "hidden").is_empty());
    assert_eq!(hidden_entities(&doc, dir.path()), 1);
}

#[test]
fn hiding_what_unreal_shows_is_approximated() {
    let dir = with_props(&[
        ("BP_Door_C_1", "DefaultSceneRoot", json!({"visible": false})),
        ("BP_Door_C_1", "Trigger", json!({"hidden_in_game": true})),
        ("Crate_2", "StaticMeshComponent0", json!({"visible": false})),
    ]);
    let doc = read(dir.path());
    assert_eq!(
        hidden_nodes(&doc),
        vec!["BP_Door_C_1", "BP_Door_C_1/Trigger", "Crate_2"]
    );
    let hidden = entries(&doc, "hidden");
    assert_eq!(hidden.len(), 2, "{hidden:#?}");
    assert!(
        hidden.iter().all(|e| e.severity == Severity::Approximated),
        "{hidden:#?}"
    );
    let door = &hidden[0].message;
    assert!(
        door.contains("DoorMesh") && !door.contains("Trigger") && !door.contains("actors"),
        "only the shown component: {door}"
    );
    assert!(
        hidden[1].message.contains("actors attached"),
        "Crate_3 is attached to Crate_2: {}",
        hidden[1].message
    );
    assert!(node(&doc, "Crate_3").visible, "it inherits it at run time");
}
