//! `script = ExtResource(...)`: a Script component (the ScriptSlot reference, kept in
//! provenance) with the node's exported values, and one translation unit per script file.

use concordia_interchange::*;
use serde_json::json;

use crate::support::*;

const DOORS: &str = r#"[gd_scene format=3]

[ext_resource type="Script" path="res://scripts/door.gd" id="1_door"]

[node name="Doors" type="Node3D"]

[node name="Door" type="Node3D" parent="."]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 2, 0, 0)
script = ExtResource("1_door")
speed = 4.0
target = NodePath("../Door2")
label = "front"

[node name="Door2" type="Node3D" parent="."]
script = ExtResource("1_door")

[node name="Odd" type="FancyThing" parent="."]
script = ExtResource("1_door")
level = 2

[connection signal="opened" from="Door" to="Door2" method="_on_opened"]
"#;

fn doors() -> Project {
    let p = Project::new();
    p.write(
        "scripts/door.gd",
        "extends Node3D\n@export var speed := 1.0\n",
    );
    p.write("scenes/doors.tscn", DOORS);
    p
}

#[test]
fn script_references_become_translation_units() {
    let p = doors();
    let doc = p.read();
    let doors_scene = scene(&doc, "scenes/doors.tscn");
    let door = node(doors_scene, "Door");
    assert_eq!(door.transform.translation, [2.0, 0.0, 0.0]);
    assert_eq!(
        kinds(door),
        ["Script", "SignalLinks"],
        "exported values are the script's, not unknowns; the connection is a link (M21 21.25)"
    );
    let IxComponent::Script(s) = component(door, "Script") else {
        unreachable!()
    };
    assert_eq!(s.unit_id, "scripts/door.gd");
    assert_eq!(s.language, IxScriptLanguage::GdScript);
    assert_eq!(s.source_path, "scripts/door.gd");
    assert_eq!(
        serde_json::to_value(&s.field_values).unwrap(),
        json!({"speed": 4.0, "target": {"node": "Door2"}, "label": "front"}),
        "a node path is a reference to the node it names (M5 5.8)"
    );
    // One unit per script file, however many nodes use it.
    assert_eq!(doc.scripts.len(), 1);
    assert_eq!(doc.scripts[0].unit_id, "scripts/door.gd");
    assert!(doc.scripts[0].field_values.is_empty());
    // Signal connections are wired as SignalLinks; binding the handler is translation's.
    assert!(
        entries(&doc.report.entries, "Door")
            .iter()
            .any(|e| e.feature == "connection" && e.severity == Severity::Approximated)
    );
    // Lowered: the reference is in provenance with a translate hint, and a unit stub is planned.
    let mut plan = p.lower(&doc);
    plan.add_units(&doc.scripts, &StubUnits).unwrap();
    assert!(
        plan.files
            .iter()
            .any(|f| f.path == "port/units/scripts/door.gd.unit.ron"),
        "{:?}",
        plan.files.iter().map(|f| &f.path).collect::<Vec<_>>()
    );
    let record = plan
        .provenance
        .records
        .iter()
        .find(|r| r.source == "godot:res://scenes/doors.tscn/Door")
        .unwrap();
    let slot = record
        .unmapped
        .iter()
        .find(|u| u.feature == "Script")
        .expect("the script reference is kept");
    assert_eq!(slot.value["Script"]["source_path"], "scripts/door.gd");
    let entry = plan
        .report
        .entries
        .iter()
        .find(|e| e.key == slot.report_key)
        .unwrap();
    assert_eq!(entry.severity, Severity::NeedsAgent);
    assert_eq!(
        entry.agent_hint.as_ref().map(|h| (&h.tool, &h.args)),
        Some((
            &"translate_inspect".to_owned(),
            &json!({"script": "scripts/door.gd"})
        )),
        "translate.inspect takes the script (it has no unit param)"
    );
}

/// On a type the table doesn't map, the script is still a Script component, and its reference
/// isn't repeated among the unknown properties.
#[test]
fn scripts_on_unmapped_types_are_kept_once() {
    let doc = doors().read();
    let odd = node(scene(&doc, "scenes/doors.tscn"), "Odd");
    assert_eq!(kinds(odd), ["Script", "Unknown"]);
    assert_eq!(
        component(odd, "Unknown"),
        &IxComponent::Unknown {
            source_type: "FancyThing".into(),
            raw: json!({"level": 2}),
        }
    );
}

const PATHS: &str = r#"[gd_scene format=3]

[ext_resource type="Script" path="res://scripts/door.gd" id="1_door"]

[node name="Root" type="Node3D"]

[node name="Door" type="Node3D" parent="."]
script = ExtResource("1_door")
child = NodePath("Hinge/Panel")
itself = NodePath(".")
root = NodePath("..")
cousin = NodePath("../Wall/Mesh")
absolute = NodePath("/root/GameState")
property = NodePath("Hinge:rotation")
empty = NodePath("")
escape = NodePath("../../Outside")

[node name="Hinge" type="Node3D" parent="Door"]

[node name="Panel" type="Node3D" parent="Door/Hinge"]

[node name="Wall" type="Node3D" parent="."]

[node name="Mesh" type="Node3D" parent="Wall"]
"#;

/// Node paths in exported values resolve against the scripted node to the flattened node ids
/// (`{"node": <id>}`, M5 5.8), so lowering can bind them to entities; absolute paths (autoloads),
/// property paths, empty paths and paths above the scene's root stay raw.
#[test]
fn script_node_paths_become_node_references() {
    let p = Project::new();
    p.write("scripts/door.gd", "extends Node3D\n");
    p.write("scenes/paths.tscn", PATHS);
    let doc = p.read();
    let door = node(scene(&doc, "scenes/paths.tscn"), "Door");
    let IxComponent::Script(s) = component(door, "Script") else {
        unreachable!()
    };
    assert_eq!(
        serde_json::to_value(&s.field_values).unwrap(),
        json!({
            "child": {"node": "Door/Hinge/Panel"},
            "itself": {"node": "Door"},
            "root": {"node": "."},
            "cousin": {"node": "Wall/Mesh"},
            "absolute": {"godot": "NodePath(\"/root/GameState\")"},
            "property": {"godot": "NodePath(\"Hinge:rotation\")"},
            "empty": {"godot": "NodePath(\"\")"},
            "escape": {"godot": "NodePath(\"../../Outside\")"},
        })
    );
    assert_eq!(
        IxScriptRef::node_ref(&s.field_values["child"]),
        Some(IxId::new("Door/Hinge/Panel"))
    );
    assert_eq!(IxScriptRef::node_ref(&json!({"node": 3})), None);
    assert_eq!(IxScriptRef::node_ref(&json!("Door")), None);
}

const ROOT_SCRIPT: &str = r#"[gd_scene format=3]

[ext_resource type="Script" path="res://scripts/door.gd" id="1_door"]

[node name="Root" type="Node3D"]
script = ExtResource("1_door")
child = NodePath("Door/Hinge")
itself = NodePath(".")

[node name="Door" type="Node3D" parent="."]

[node name="Hinge" type="Node3D" parent="Door"]
"#;

/// A script on the scene's root resolves its node paths from the root (`.`), to the same ids
/// as the nodes' own (M5 5.8).
#[test]
fn root_script_node_paths_resolve_from_the_root() {
    let p = Project::new();
    p.write("scripts/door.gd", "extends Node3D\n");
    p.write("scenes/root.tscn", ROOT_SCRIPT);
    let doc = p.read();
    let scene = scene(&doc, "scenes/root.tscn");
    let root = node(scene, ".");
    let IxComponent::Script(s) = component(root, "Script") else {
        unreachable!()
    };
    assert_eq!(
        serde_json::to_value(&s.field_values).unwrap(),
        json!({"child": {"node": "Door/Hinge"}, "itself": {"node": "."}})
    );
    node(scene, "Door/Hinge");
}
