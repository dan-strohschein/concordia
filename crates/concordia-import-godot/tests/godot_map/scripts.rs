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

/// M21 21.66: an exported `Color` is its four components as Godot holds them, an HDR colour's
/// above 1 kept (a translated `Color` is `[f32; 4]`), so it lowers instead of having no engine
/// value.
#[test]
fn exported_colours_are_their_components() {
    let p = Project::new();
    p.write("scripts/door.gd", "extends Node3D\n");
    p.write(
        "scenes/tints.tscn",
        "[gd_scene format=3]\n\n[ext_resource type=\"Script\" path=\"res://scripts/door.gd\" id=\"1_door\"]\n\n\
         [node name=\"Doors\" type=\"Node3D\"]\n\n\
         [node name=\"Door\" type=\"Node3D\" parent=\".\"]\nscript = ExtResource(\"1_door\")\n\
         tint = Color(1.2, 1.7, 2.2, 1)\nplain = Color(0.5, 0.25, 0, 0.5)\n",
    );
    let doc = p.read();
    let door = node(scene(&doc, "scenes/tints.tscn"), "Door");
    let IxComponent::Script(s) = component(door, "Script") else {
        unreachable!()
    };
    assert_eq!(
        serde_json::to_value(&s.field_values).unwrap(),
        json!({"tint": [1.2, 1.7, 2.2, 1.0], "plain": [0.5, 0.25, 0.0, 0.5]})
    );
}

/// M21 21.72: exported vectors and arrays of them are plain arrays, so a translated `[f64; 2]`
/// (or glam) field gets them; what has no plain form stays `{"godot": ..}`.
#[test]
fn exported_vectors_are_plain_arrays() {
    let p = Project::new();
    p.write("scripts/door.gd", "extends Node3D\n");
    p.write(
        "scenes/vectors.tscn",
        "[gd_scene format=3]\n\n[ext_resource type=\"Script\" path=\"res://scripts/door.gd\" id=\"1_door\"]\n\n\
         [node name=\"Doors\" type=\"Node3D\"]\n\n\
         [node name=\"Door\" type=\"Node3D\" parent=\".\"]\nscript = ExtResource(\"1_door\")\n\
         afterburn = Vector2(5, 8)\ncells = Array[Vector2i]([Vector2i(1, 2), Vector2i(3, 4)])\n\
         path = PackedVector3Array(0, 1, 2, 3, 4, 5)\nopaque = Transform2D(1, 0, 0, 1, 0, 0)\n",
    );
    let doc = p.read();
    let door = node(scene(&doc, "scenes/vectors.tscn"), "Door");
    let IxComponent::Script(s) = component(door, "Script") else {
        unreachable!()
    };
    assert_eq!(
        serde_json::to_value(&s.field_values).unwrap(),
        json!({
            "afterburn": [5.0, 8.0],
            "cells": [[1, 2], [3, 4]],
            "path": [[0.0, 1.0, 2.0], [3.0, 4.0, 5.0]],
            "opaque": {"godot": "Transform2D(1, 0, 0, 1, 0, 0)"},
        })
    );
}

/// M21 21.72: each variant's plain JSON form, and `{"godot": ..}` for what has none.
#[test]
fn variants_as_plain_json() {
    use concordia_import_godot::GodotVariant as V;
    use concordia_import_godot::map::value::{plain_json, raw_json};
    let cases = [
        (V::Vector2([5.0, 8.0]), json!([5.0, 8.0])),
        (V::Vector2i([5, -8]), json!([5, -8])),
        (V::Vector3([1.0, 2.0, 3.0]), json!([1.0, 2.0, 3.0])),
        (V::Vector3i([1, 2, 3]), json!([1, 2, 3])),
        (
            V::Vector4([1.0, 2.0, 3.0, 4.0]),
            json!([1.0, 2.0, 3.0, 4.0]),
        ),
        (V::Vector4i([1, 2, 3, 4]), json!([1, 2, 3, 4])),
        (
            V::Quaternion([0.0, 0.0, 0.0, 1.0]),
            json!([0.0, 0.0, 0.0, 1.0]),
        ),
        (V::Color([1.5, 0.5, 0.0, 1.0]), json!([1.5, 0.5, 0.0, 1.0])),
        (
            V::Rect2([1.0, 2.0, 30.0, 40.0]),
            json!([1.0, 2.0, 30.0, 40.0]),
        ),
        (V::Rect2i([1, 2, 30, 40]), json!([1, 2, 30, 40])),
        (
            V::Array(vec![
                V::Int(1),
                V::Vector2([1.0, 2.0]),
                V::String("a".into()),
            ]),
            json!([1, [1.0, 2.0], "a"]),
        ),
        (V::PackedByteArray(vec![1, 255]), json!([1, 255])),
        (V::PackedInt32Array(vec![-1, 2]), json!([-1, 2])),
        (V::PackedInt64Array(vec![1 << 40]), json!([1_i64 << 40])),
        (V::PackedFloat32Array(vec![0.5]), json!([0.5])),
        (V::PackedFloat64Array(vec![0.25]), json!([0.25])),
        (V::PackedStringArray(vec!["a".into()]), json!(["a"])),
        (V::PackedVector2Array(vec![[1.0, 2.0]]), json!([[1.0, 2.0]])),
        (
            V::PackedVector4Array(vec![[1.0, 2.0, 3.0, 4.0]]),
            json!([[1.0, 2.0, 3.0, 4.0]]),
        ),
        (
            V::PackedColorArray(vec![[1.0, 0.0, 0.0, 1.0]]),
            json!([[1.0, 0.0, 0.0, 1.0]]),
        ),
    ];
    for (variant, plain) in cases {
        assert_eq!(plain_json(&variant), Some(plain.clone()), "{variant:?}");
        assert_eq!(raw_json(&variant), plain, "{variant:?}");
    }
    for none in [
        V::Callable,
        V::Vector2([f64::NAN, 0.0]),
        V::Array(vec![V::Int(1), V::Callable]),
        V::Transform2D([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]),
    ] {
        assert_eq!(plain_json(&none), None, "{none:?}");
        assert!(raw_json(&none)["godot"].is_string(), "{none:?}");
    }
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

const META: &str = r#"[gd_scene format=3]

[ext_resource type="Material" path="res://materials/skin.tres" id="2_skin"]

[node name="Root" type="Node3D"]

[node name="Hero" type="Node3D" parent="."]
metadata/hp = 3
metadata/title = "front"
metadata/target = NodePath("../Other")
metadata/skins = [ExtResource("2_skin")]
metadata/_edit_lock_ = true

[node name="Other" type="Node3D" parent="."]
"#;

/// M21 21.50 (gap 61): a node's `metadata/<name>` values become a `Meta` component in the
/// exported-value form (node paths are node references, resources asset references; the
/// editor's `_edit_*` state is left out), lowered to a `NodeMeta` whose resource values name the
/// imported material.
#[test]
fn node_metadata_becomes_node_meta() {
    let p = Project::new();
    p.write(
        "materials/skin.tres",
        "[gd_resource type=\"StandardMaterial3D\" format=3]\n\n[resource]\nalbedo_color = Color(1, 0, 0, 1)\n",
    );
    p.write("scenes/meta.tscn", META);
    let doc = p.read();
    let hero = node(scene(&doc, "scenes/meta.tscn"), "Hero");
    assert_eq!(kinds(hero), ["Meta"], "metadata isn't unknown");
    let IxComponent::Meta(values) = component(hero, "Meta") else {
        unreachable!()
    };
    assert_eq!(
        values.keys().collect::<Vec<_>>(),
        ["hp", "skins", "target", "title"]
    );
    assert_eq!(values["hp"], json!(3));
    assert_eq!(values["target"], json!({"node": "Other"}));
    let skin = &values["skins"][0];
    assert!(
        IxScriptRef::asset_ref(skin).is_some(),
        "an array of resources is asset references: {skin}"
    );
    let plan = p.lower(&doc);
    let path = format!("{DEST}/scenes/meta.scene.ron");
    use concordia_interchange::lower::PlannedContent;
    let text = match &plan.files.iter().find(|f| f.path == path).unwrap().content {
        PlannedContent::Text(t) => t.clone(),
        other => panic!("{other:?}"),
    };
    assert!(text.contains("NodeMeta"), "{text}");
    assert!(text.contains("\"hp\""), "{text}");
    assert!(
        text.contains("skin"),
        "the material reference is kept: {text}"
    );
    assert!(!text.contains("_edit_lock_"), "{text}");
}

const META_DICT: &str = r#"[gd_scene format=3]

[node name="Brute" type="Node3D"]
metadata/attack_strikes = {
"clip": 0.4,
"swing": 0.55
}
metadata/nested = {"a": [1, 2], &"b": {"c": true}}
metadata/numbers = [1, 2.5]
"#;

/// M21 21.68 (gap 98): a node's `Dictionary` metadata becomes a dictionary value (string keys,
/// values in the same form, nested ones too) and lowers to a `NodeMeta` object; a plain array
/// becomes an array.
#[test]
fn dictionary_metadata_becomes_a_node_meta_object() {
    let p = Project::new();
    p.write("scenes/brute.tscn", META_DICT);
    let doc = p.read();
    let brute = node(scene(&doc, "scenes/brute.tscn"), ".");
    let IxComponent::Meta(values) = component(brute, "Meta") else {
        unreachable!()
    };
    assert_eq!(
        values["attack_strikes"],
        json!({"map": {"clip": 0.4, "swing": 0.55}})
    );
    assert_eq!(
        values["nested"],
        json!({"map": {"a": [1, 2], "b": {"map": {"c": true}}}})
    );
    assert_eq!(values["numbers"], json!([1, 2.5]));
    let plan = p.lower(&doc);
    let path = format!("{DEST}/scenes/brute.scene.ron");
    use concordia_interchange::lower::PlannedContent;
    let text = match &plan.files.iter().find(|f| f.path == path).unwrap().content {
        PlannedContent::Text(t) => t.clone(),
        other => panic!("{other:?}"),
    };
    let squashed: String = text.split_whitespace().collect();
    assert!(
        squashed.contains(r#""attack_strikes":{"clip":0.4,"swing":0.55,}"#),
        "{text}"
    );
    assert!(squashed.contains(r#""b":{"c":true,}"#), "{text}");
    assert!(!squashed.contains(r#""map""#), "{text}");
}
