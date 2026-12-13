//! M21 21.39: `BoneAttachment3D` follows a bone of the skinned mesh on its skeleton,
//! `material_overlay` becomes a `MaterialOverlay`, and an `AnimationPlayer`'s clips become a
//! `ClipLibrary` on the skinned mesh. Every fixture is written here (the skinned glTF by
//! `concordia-gen`).

use concordia_interchange::lower::PlannedContent;
use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::{ImportPlan, IxComponent, IxId, Severity};
use serde_json::{Value, json};

use crate::support::{DEST, Project, component, node, registry, scene};

const MAIN: &str = "godot:res://scenes/main.tscn";

/// The hero instanced, a hand attachment on its skeleton holding a sword with an overlay.
const SCENE: &str = r#"[gd_scene format=3]

[ext_resource type="PackedScene" path="res://models/hero.glb" id="1_hero"]
[ext_resource type="Material" path="res://materials/flash.tres" id="2_flash"]

[sub_resource type="BoxMesh" id="BoxMesh_1"]

[node name="Root" type="Node3D"]

[node name="Hero" parent="." instance=ExtResource("1_hero")]

[node name="AnimationPlayer" parent="Hero"]

[node name="Hand" type="BoneAttachment3D" parent="Hero/Skeleton3D"]
bone_name = "tip"

[node name="Sword" type="MeshInstance3D" parent="Hero/Skeleton3D/Hand"]
mesh = SubResource("BoxMesh_1")
material_overlay = ExtResource("2_flash")

[node name="Pin" type="BoneAttachment3D" parent="Hero/Skeleton3D"]
bone_idx = 0
"#;

const FLASH: &str = r#"[gd_resource type="StandardMaterial3D" format=3]

[resource]
albedo_color = Color(1, 1, 1, 0.5)
transparency = 1
"#;

fn project() -> Project {
    let p = Project::new();
    p.skinned_glb("models/hero.glb");
    p.write("materials/flash.tres", FLASH);
    p.write("scenes/main.tscn", SCENE);
    p
}

/// The lowered entities of scene `file`, as JSON by component, by name.
fn entities(plan: &ImportPlan, file: &str) -> Vec<Value> {
    let mut reg = registry();
    concordia_anim::register_types(&mut reg).unwrap();
    let path = format!("{DEST}/scenes/{file}.scene.ron");
    let text = match &plan.files.iter().find(|f| f.path == path).unwrap().content {
        PlannedContent::Text(t) => t,
        other => panic!("{other:?}"),
    };
    let scene = concordia_scene::read_scene(text, &reg).unwrap();
    scene
        .entities
        .iter()
        .map(|e| {
            let mut all: serde_json::Map<String, Value> = e
                .components
                .iter()
                .map(|(k, v)| (k.clone(), v.to_json().unwrap()))
                .collect();
            all.insert("id".into(), json!(e.id.to_string()));
            Value::Object(all)
        })
        .collect()
}

fn named<'v>(all: &'v [Value], name: &str) -> &'v Value {
    all.iter()
        .find(|c| c["Name"] == json!(name))
        .unwrap_or_else(|| panic!("no {name} in {all:?}"))
}

/// A `BoneAttachment3D` under the skeleton names its bone (by name or index) and follows the
/// pose of the skinned mesh on that skeleton; the sword's overlay and the player's clips lower.
#[test]
fn bone_attachments_overlays_and_clip_libraries_import() {
    let p = project();
    let doc = p.read();
    let main = scene(&doc, "scenes/main.tscn");
    let skeleton = IxId::new(format!("{MAIN}#Hero/Skeleton3D"));
    let IxComponent::BoneAttachment(hand) =
        component(node(main, "Hero/Skeleton3D/Hand"), "BoneAttachment")
    else {
        unreachable!()
    };
    assert_eq!(
        (hand.bone.as_str(), hand.skeleton.as_ref()),
        ("tip", Some(&skeleton))
    );
    let IxComponent::BoneAttachment(pin) =
        component(node(main, "Hero/Skeleton3D/Pin"), "BoneAttachment")
    else {
        unreachable!()
    };
    assert_eq!(pin.bone, "base", "bone_idx 0 is the skeleton's first bone");
    assert!(matches!(
        component(node(main, "Hero/Skeleton3D/Hand/Sword"), "MaterialOverlay"),
        IxComponent::MaterialOverlay { .. }
    ));
    let IxComponent::Animator(player) = component(node(main, "Hero/AnimationPlayer"), "Animator")
    else {
        unreachable!()
    };
    assert!(player.clips.contains_key("wave"), "{player:?}");

    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let needs: Vec<_> = plan
        .report
        .entries
        .iter()
        .filter(|e| e.severity == Severity::NeedsAgent && e.source_ref.object.contains("Hand"))
        .collect();
    assert!(needs.is_empty(), "{needs:?}");
    let all = entities(&plan, "main");
    let mesh = named(&all, "mesh");
    let hand = named(&all, "Hand");
    assert_eq!(hand["BoneAttachment"]["bone"], json!("tip"), "{hand}");
    assert_eq!(hand["BoneAttachment"]["target"], mesh["id"], "{hand}");
    assert_eq!(named(&all, "Pin")["BoneAttachment"]["bone"], json!("base"));
    let sword = named(&all, "Sword");
    let overlay = sword["MaterialOverlay"]["material"]
        .as_str()
        .unwrap_or_default();
    assert!(overlay.starts_with("asset:"), "{sword}");
    assert!(
        mesh["ClipLibrary"]["clips"]["wave"]
            .as_str()
            .is_some_and(|c| c.ends_with("#clip/wave")),
        "{mesh}"
    );
    assert!(
        mesh.get("AnimPlayer").is_none(),
        "nothing autoplays: {mesh}"
    );
}
