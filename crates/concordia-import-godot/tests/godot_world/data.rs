//! Data resources (D7): a resource whose script has a `class_name` becomes a `.data.ron` with
//! its type and every field, nested sub-resources included; byte grids stay base64.

use concordia_assets::{DataValue, read_data_doc};
use concordia_interchange::*;

use crate::engine::*;
use crate::support::*;

const LOOT_TABLE: &str = r#"class_name LootTable
extends Resource

@export var items: PackedStringArray = PackedStringArray()
@export var weights: PackedInt32Array = PackedInt32Array()
@export var best: ItemData
@export var walkable: PackedByteArray
@export var rolls: int = 1
"#;

const LOOT: &str = r#"[gd_resource type="Resource" script_class="LootTable" format=3]

[ext_resource type="Script" path="res://scripts/loot_table.gd" id="1_loot"]
[ext_resource type="Script" path="res://scripts/item_data.gd" id="2_item"]
[ext_resource type="Texture2D" path="res://textures/gem.png" id="3_gem"]

[sub_resource type="Resource" id="Resource_best"]
script = ExtResource("2_item")
name = "gem"
weight = 1.5
icon = ExtResource("3_gem")
tags = {
"rare": true
}

[resource]
script = ExtResource("1_loot")
items = PackedStringArray("gem", "coin", "feather")
weights = PackedInt32Array(1, 5, 2)
best = SubResource("Resource_best")
walkable = PackedByteArray("AAEBAA==")
spawn = Vector3(1, 0, -2)
rolls = 3
"#;

#[test]
fn script_class_resource_becomes_typed_data_doc() {
    let p = Project::new();
    p.write("scripts/loot_table.gd", LOOT_TABLE);
    p.write(
        "scripts/item_data.gd",
        "class_name ItemData\nextends Resource\n\n@export var name: String\n",
    );
    p.write("data/loot.tres", LOOT);
    p.write(
        "materials/plain.tres",
        "[gd_resource type=\"StandardMaterial3D\" format=3]\n\n[resource]\nalbedo_color = Color(1, 0, 0, 1)\n",
    );
    let doc = p.read();
    assert_eq!(
        doc.data.len(),
        1,
        "only script-class resources are data documents"
    );
    let loot = &doc.data[0];
    assert_eq!(loot.id.as_str(), "godot:res://data/loot.tres");
    assert_eq!(loot.type_name, "LootTable");
    assert_eq!(
        loot.fields["weights"],
        IxDataValue::List(vec![
            IxDataValue::Int(1),
            IxDataValue::Int(5),
            IxDataValue::Int(2)
        ])
    );
    assert_eq!(
        loot.fields["walkable"],
        IxDataValue::Bytes("AAEBAA==".into())
    );
    assert!(
        !loot.fields.contains_key("script"),
        "the script is the type"
    );

    let plan = p.lower(&doc);
    let data = read_data_doc(text(&plan, &format!("{DEST}/data/loot.data.ron")))
        .expect("the engine reads the data document");
    assert_eq!(data.r#type, "LootTable");
    assert_eq!(
        data.source.as_deref(),
        Some("godot:res://data/loot.tres"),
        "the source path scripts load it by (M21 21.34)"
    );
    let file = plan
        .files
        .iter()
        .find(|f| f.path.ends_with("/data/loot.data.ron"))
        .unwrap();
    assert!(
        file.asset.is_none(),
        "a plain project file, read with read_data_doc (no importer, like the bus layout)"
    );
    assert_eq!(
        data.fields["items"],
        DataValue::List(vec![
            DataValue::Text("gem".into()),
            DataValue::Text("coin".into()),
            DataValue::Text("feather".into())
        ])
    );
    assert_eq!(data.fields["walkable"], DataValue::Bytes("AAEBAA==".into()));
    assert_eq!(data.fields["rolls"], DataValue::Int(3));
    assert_eq!(
        data.fields["spawn"],
        DataValue::List(vec![
            DataValue::Float(1.0),
            DataValue::Float(0.0),
            DataValue::Float(-2.0)
        ])
    );
    let DataValue::Object(best) = &data.fields["best"] else {
        panic!("{:?}", data.fields["best"])
    };
    assert_eq!(
        best.r#type, "ItemData",
        "a nested resource keeps its script's class"
    );
    assert_eq!(best.fields["name"], DataValue::Text("gem".into()));
    assert_eq!(best.fields["weight"], DataValue::Float(1.5));
    assert_eq!(
        best.fields["icon"],
        DataValue::File("textures/gem.png".into())
    );
    let DataValue::Map(tags) = &best.fields["tags"] else {
        panic!()
    };
    assert_eq!(tags["rare"], DataValue::Bool(true));
    assert!(paths_ending(&plan, ".data.ron").len() == 1);
}

#[test]
fn data_docs_with_the_same_name_get_distinct_files() {
    let p = Project::new();
    p.write("scripts/loot_table.gd", LOOT_TABLE);
    p.write(
        "scripts/item_data.gd",
        "class_name ItemData\nextends Resource\n\n@export var name: String\n",
    );
    p.write("data/loot.tres", LOOT);
    p.write("old/loot.tres", LOOT);
    let doc = p.read();
    assert_eq!(doc.data.len(), 2);
    let plan = p.lower(&doc);
    let mut files = paths_ending(&plan, ".data.ron");
    files.sort();
    files.dedup();
    assert_eq!(files.len(), 2, "one file each: {files:?}");
}
