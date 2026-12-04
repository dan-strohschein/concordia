//! Instanced scenes and models: overrides merged by 5.2's flatten, the result flattened into
//! one scene with each node's instance origins in provenance (D3); ids stay stable.

use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;
use serde_json::json;

use crate::nodes::{LEVEL, level_project};
use crate::support::*;

const PICKUP: &str = r#"[gd_scene format=3]

[ext_resource type="Script" path="res://scripts/pickup.gd" id="1_script"]
[ext_resource type="PackedScene" path="res://models/gem.glb" id="2_gem"]

[sub_resource type="SphereShape3D" id="Ball"]
radius = 0.6

[node name="Pickup" type="Area3D"]
collision_layer = 8
collision_mask = 2
script = ExtResource("1_script")
bob = 0.2

[node name="Shape" type="CollisionShape3D" parent="."]
shape = SubResource("Ball")

[node name="Gem" parent="." instance=ExtResource("2_gem")]
"#;

const GROVE: &str = r#"[gd_scene format=3]

[ext_resource type="PackedScene" path="res://scenes/pickup.tscn" id="1_pickup"]
[ext_resource type="PackedScene" path="res://models/hero.glb" id="2_hero"]

[node name="Grove" type="Node3D"]

[node name="Gem1" parent="." instance=ExtResource("1_pickup")]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 4, 1, 0)
bob = 0.5

[node name="Shape" parent="Gem1"]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0.25, 0)

[node name="Ghost" parent="Gem1"]
visible = false

[node name="Hero" parent="." instance=ExtResource("2_hero")]
"#;

fn grove_project() -> Project {
    let p = Project::new();
    add_grove(&p);
    p
}

/// Writes the grove, its pickup and their models and script into `p`.
pub fn add_grove(p: &Project) {
    p.cube_glb("models/gem.glb");
    p.skinned_glb("models/hero.glb");
    p.write(
        "scripts/pickup.gd",
        "extends Area3D\n@export var bob := 0.2\n",
    );
    p.write("scenes/pickup.tscn", PICKUP);
    p.write("scenes/grove.tscn", GROVE);
}

/// An instance's overrides win over its scene's values, its nodes nest under it, origins are
/// kept outermost first, and an override of a missing node is reported.
#[test]
fn instanced_scenes_flatten_with_overrides_and_origins() {
    let p = grove_project();
    let doc = p.read();
    let grove = scene(&doc, "scenes/grove.tscn");
    let gem1 = node(grove, "Gem1");
    assert_eq!(gem1.transform.translation, [4.0, 1.0, 0.0]);
    assert_eq!(
        gem1.layer,
        Some(3),
        "Godot layer 4 from the instanced scene"
    );
    let IxComponent::Script(script) = component(gem1, "Script") else {
        unreachable!()
    };
    assert_eq!(
        script.field_values["bob"],
        json!(0.5),
        "the instance's override wins"
    );
    let IxComponent::Collider(shape) = component(gem1, "Collider") else {
        unreachable!()
    };
    assert_eq!(
        shape.offset,
        [0.0, 0.25, 0.0],
        "the child override moved the shape"
    );
    assert!(shape.is_sensor);
    let pickup = "godot:res://scenes/pickup.tscn";
    let gem = "godot:res://models/gem.glb";
    assert_eq!(gem1.instance_of, [pickup]);
    assert_eq!(node(grove, "Gem1/Shape").instance_of, [pickup]);
    assert_eq!(node(grove, "Gem1/Gem").instance_of, [pickup, gem]);
    assert_eq!(node(grove, "Gem1/Gem/mesh").instance_of, [pickup, gem]);
    assert!(
        node(grove, "Gem1/Gem/mesh")
            .components
            .iter()
            .any(|c| c.kind() == "MeshRenderer")
    );
    assert!(
        entries(&doc.report.entries, "Gem1/Ghost")
            .iter()
            .any(|e| e.feature == "override" && e.severity == Severity::Dropped),
        "{:?}",
        doc.report.entries
    );
    assert!(grove.nodes.iter().all(|n| n.id.as_str() != "Gem1/Ghost"));
    // The pickup scene imports on its own as well.
    assert!(
        node(scene(&doc, "scenes/pickup.tscn"), ".")
            .instance_of
            .is_empty()
    );
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let record = plan
        .provenance
        .records
        .iter()
        .find(|r| r.source == "godot:res://scenes/grove.tscn/Gem1/Gem/mesh")
        .unwrap();
    assert_eq!(record.instance_of, [pickup, gem]);
}

/// A model instance looks like Godot's imported scene: joints become a `Skeleton3D` (not
/// nodes), skinned meshes sit under it, and clips give an `AnimationPlayer`.
#[test]
fn model_instances_place_nodes_like_godot() {
    let doc = grove_project().read();
    let grove = scene(&doc, "scenes/grove.tscn");
    let paths: Vec<&str> = grove
        .nodes
        .iter()
        .map(|n| n.id.as_str())
        .filter(|p| p.starts_with("Hero"))
        .collect();
    assert_eq!(
        paths,
        [
            "Hero",
            "Hero/Skeleton3D",
            "Hero/Skeleton3D/mesh",
            "Hero/AnimationPlayer"
        ]
    );
    let mesh = node(grove, "Hero/Skeleton3D/mesh");
    assert_eq!(kinds(mesh), ["SkinnedMesh"]);
    assert_eq!(
        kinds(node(grove, "Hero/Skeleton3D")),
        ["Unknown"],
        "skeletons map in 5.5"
    );
    assert_eq!(kinds(node(grove, "Hero/AnimationPlayer")), ["Unknown"]);
}

/// Reading and lowering twice gives identical documents and files; entity ids derive from
/// the scene and node path, so unrelated edits keep them.
#[test]
fn reimport_is_idempotent_and_ids_are_stable() {
    let p = level_project();
    let (a, b) = (p.read(), p.read());
    assert_eq!(a, b);
    let (plan_a, plan_b) = (p.lower(&a), p.lower(&b));
    assert_eq!(plan_a.files, plan_b.files);
    let id = |plan: &ImportPlan| {
        plan.provenance
            .records
            .iter()
            .find(|r| r.source == "godot:res://scenes/level.tscn/Pivot/Crate/mesh")
            .and_then(|r| r.entity)
            .unwrap()
    };
    let expected: concordia_core::id::EntityId = opts(p.path())
        .namespace
        .derive("entity", "godot:res://scenes/level.tscn/Pivot/Crate/mesh")
        .unwrap();
    assert_eq!(id(&plan_a), expected);
    // A node added before it doesn't move its id.
    let edited = LEVEL.replace(
        "[node name=\"Holder\" type=\"Node\" parent=\".\"]",
        "[node name=\"Extra\" type=\"Node3D\" parent=\".\"]\n\n[node name=\"Holder\" type=\"Node\" parent=\".\"]",
    );
    p.write("scenes/level.tscn", &edited);
    let c = p.read();
    assert_eq!(id(&p.lower(&c)), expected);
}
