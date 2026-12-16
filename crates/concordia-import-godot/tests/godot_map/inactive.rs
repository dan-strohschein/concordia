//! `visible` and `process_mode` (M21 21.6, ADR-0442): a hidden node gets `Hidden`; a disabled one
//! `PauseMode { mode: Disabled }`, ticks off and still visible (M21 21.48, ADR-0483; it was
//! `Inactive`); INHERIT follows the parent through the hierarchy.

use concordia_interchange::*;

use crate::support::*;

const ROOMS: &str = r#"[gd_scene format=3]

[node name="Rooms" type="Node3D"]

[node name="Ghost" type="Node3D" parent="."]
visible = false

[node name="Sleeper" type="Node3D" parent="."]
process_mode = 4

[node name="Child" type="Node3D" parent="Sleeper"]
process_mode = 0

[node name="Logic" type="Node" parent="."]
process_mode = 4

[node name="Always" type="Node3D" parent="."]
process_mode = 3

[node name="Odd" type="Node3D" parent="."]
process_mode = 9

[node name="Plain" type="Node3D" parent="."]
process_mode = 1
"#;

fn rooms() -> (Project, IxDocument) {
    let p = Project::new();
    p.write("scenes/rooms.tscn", ROOMS);
    let doc = p.read();
    (p, doc)
}

fn entry<'d>(doc: &'d IxDocument, object: &str, feature: &str) -> Option<&'d ReportEntry> {
    entries(&doc.report.entries, object)
        .into_iter()
        .find(|e| e.feature == feature)
}

#[test]
fn visible_and_process_mode_map_to_the_node() {
    let (_, doc) = rooms();
    let s = scene(&doc, "scenes/rooms.tscn");
    let ghost = node(s, "Ghost");
    assert!(!ghost.visible && ghost.active, "hidden, still processed");
    let sleeper = node(s, "Sleeper");
    assert!(sleeper.active && sleeper.visible, "ticks off, not inactive");
    assert!(
        sleeper
            .components
            .contains(&IxComponent::PauseMode(IxPauseMode::Disabled))
    );
    assert!(
        node(s, "Sleeper/Child").active,
        "INHERIT: the hierarchy decides at run time"
    );
    assert!(
        node(s, "Logic")
            .components
            .contains(&IxComponent::PauseMode(IxPauseMode::Disabled)),
        "any Node, not only Node3D"
    );
    assert!(node(s, "Plain").active, "PAUSABLE processes normally");
    assert!(node(s, "Always").active);
    // M21 21.27: the pause modes map to `PauseMode` (they were Approximated before).
    assert!(entry(&doc, "Always", "process_mode").is_none());
    assert!(
        node(s, "Always")
            .components
            .contains(&IxComponent::PauseMode(IxPauseMode::Always))
    );
    let odd = entry(&doc, "Odd", "process_mode").expect("a bad mode is refused and reported");
    assert_eq!(odd.severity, Severity::Dropped);
    assert!(node(s, "Odd").active, "INHERIT is used");
}

#[test]
fn importing_hidden_and_disabled_nodes_gives_the_components() {
    let (p, doc) = rooms();
    let plan = p.lower(&doc);
    assert!(
        plan.report.entries.iter().all(|e| e.feature != "inactive"),
        "no Approximated drop of the inactive state"
    );
    let file = plan
        .files
        .iter()
        .find(|f| f.path.ends_with("rooms.scene.ron"))
        .unwrap();
    let lower::PlannedContent::Text(text) = &file.content else {
        panic!("text")
    };
    let scene = concordia_scene::read_scene(text, &registry()).unwrap();
    let components = |name: &str| -> Vec<String> {
        let e = scene
            .entities
            .iter()
            .find(|e| e.components["Name"].to_json().ok() == Some(serde_json::json!(name)))
            .unwrap_or_else(|| panic!("no {name}"));
        e.components.keys().cloned().collect()
    };
    let has = |name: &str, c: &str| components(name).iter().any(|k| k == c);
    assert!(has("Ghost", "Hidden") && !has("Ghost", "Inactive"));
    assert!(has("Sleeper", "PauseMode") && !has("Sleeper", "Hidden"));
    assert!(
        !has("Sleeper", "Inactive"),
        "M21 21.48: disabled is ticks off, not inactive"
    );
    assert!(has("Logic", "PauseMode"));
    assert!(
        !has("Child", "PauseMode"),
        "inherited through Parent, not copied"
    );
    assert!(!has("Plain", "Inactive") && !has("Plain", "Hidden"));
}
