//! MultiMeshes (M21 21.11): a `MultiMeshInstance3D` maps to an interchange `InstancedMesh` read
//! from its MultiMesh's saved buffer (transforms, colours and custom data), which lowers to the
//! engine's `InstancedMesh` component; a buffer that doesn't match its layout is reported.

use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;

use crate::support::*;

/// Two instances with colours and custom data: (1, 2, 3) scaled 2, and (−4, 0, 0) turned a
/// quarter about +Y (basis x = −Z, z = +X); one drawn.
const SCENE: &str = r#"[gd_scene format=3]

[sub_resource type="BoxMesh" id="Box"]

[sub_resource type="MultiMesh" id="Rocks"]
transform_format = 1
use_colors = true
use_custom_data = true
instance_count = 2
visible_instance_count = 1
mesh = SubResource("Box")
buffer = PackedFloat32Array(2, 0, 0, 1, 0, 2, 0, 2, 0, 0, 2, 3, 1, 0, 0, 1, 0.5, 0, 0, 0, 0, 0, 1, -4, 0, 1, 0, 0, -1, 0, 0, 0, 0, 1, 0, 0.5, 0, 0.25, 0, 0)

[sub_resource type="MultiMesh" id="Short"]
transform_format = 1
instance_count = 3
mesh = SubResource("Box")
buffer = PackedFloat32Array(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0)

[sub_resource type="MultiMesh" id="Flat"]
transform_format = 0
instance_count = 0
mesh = SubResource("Box")

[node name="Level" type="Node3D"]

[node name="Rocks" type="MultiMeshInstance3D" parent="."]
multimesh = SubResource("Rocks")
cast_shadow = 0

[node name="Short" type="MultiMeshInstance3D" parent="."]
multimesh = SubResource("Short")

[node name="Flat" type="MultiMeshInstance3D" parent="."]
multimesh = SubResource("Flat")
"#;

fn project() -> Project {
    let p = Project::new();
    p.write("scenes/level.tscn", SCENE);
    p
}

#[test]
fn multimesh_instance_maps_its_buffer_to_an_instanced_mesh() {
    let p = project();
    let doc = p.read();
    let level = scene(&doc, "scenes/level.tscn");
    let rocks = node(level, "Rocks");
    let IxComponent::InstancedMesh {
        mesh,
        instances,
        colors,
        custom,
        cast_shadows,
        visible,
        ..
    } = component(rocks, "InstancedMesh")
    else {
        unreachable!()
    };
    assert!(
        !mesh.asset.as_str().is_empty(),
        "the BoxMesh made as a mesh asset"
    );
    assert_eq!(instances.len(), 2);
    assert_eq!(instances[0].translation, [1.0, 2.0, 3.0]);
    assert!(
        instances[0].scale.iter().all(|s| close(*s, 2.0)),
        "{instances:?}"
    );
    assert!(
        instances[0]
            .rotation
            .iter()
            .zip([0.0, 0.0, 0.0, 1.0])
            .all(|(a, b)| close(*a, b))
    );
    assert_eq!(instances[1].translation, [-4.0, 0.0, 0.0]);
    let h = std::f64::consts::FRAC_1_SQRT_2;
    let q = instances[1].rotation;
    let sign = q[1].signum();
    assert!(
        q.iter()
            .zip([0.0, h, 0.0, h])
            .all(|(a, b)| close(*a * sign, b)),
        "a quarter turn about +Y: {q:?}"
    );
    assert_eq!(colors, &vec![[1.0, 0.0, 0.0, 1.0], [0.0, 1.0, 0.0, 0.5]]);
    assert_eq!(custom, &vec![[0.5, 0.0, 0.0, 0.0], [0.0, 0.25, 0.0, 0.0]]);
    assert!(!cast_shadows);
    assert_eq!(*visible, Some(1));
    assert!(
        !kinds(rocks).contains(&"Unknown"),
        "everything it carries maps: {:?}",
        kinds(rocks)
    );
    for bad in ["Short", "Flat"] {
        assert!(
            !kinds(node(level, bad)).contains(&"InstancedMesh"),
            "{bad} draws nothing"
        );
    }
    let report = &doc.report.entries;
    assert!(
        report
            .iter()
            .any(|e| e.message.contains("holds 12 floats, not 3 instances of 12")),
        "{report:#?}"
    );
    assert!(
        report.iter().any(|e| e.message.contains("TRANSFORM_2D")),
        "{report:#?}"
    );

    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let file = plan
        .files
        .iter()
        .find(|f| f.path.ends_with("level.scene.ron"))
        .expect("the scene");
    let lower::PlannedContent::Text(text) = &file.content else {
        panic!("text")
    };
    let scene = concordia_scene::read_scene(text, &registry()).unwrap();
    let lowered: Vec<_> = scene
        .entities
        .iter()
        .filter_map(|e| e.components.get("InstancedMesh"))
        .map(|c| c.to_json().unwrap())
        .collect();
    assert_eq!(lowered.len(), 1, "{text}");
    let c = &lowered[0];
    assert_eq!(c["instances"].as_array().unwrap().len(), 2, "{c}");
    assert_eq!(c["visible"], serde_json::json!(1));
    assert_eq!(
        c["instances"][1]["custom"],
        serde_json::json!([0.0, 0.25, 0.0, 0.0])
    );
    // M21 21.122: the box has no material, so it draws Godot's grey default, not the engine's.
    assert_ne!(
        c["material"],
        serde_json::json!("builtin:material/default"),
        "{c}"
    );
}
