//! Defaults and edge cases of the mappers: what a node gets when a property is absent, and what
//! happens to values the engine can't hold.

use concordia_interchange::*;

use crate::support::*;

const EDGES: &str = r#"[gd_scene format=3]

[sub_resource type="BoxShape3D" id="Box"]

[node name="Edges" type="Node3D"]

[node name="Mirror" type="Node3D" parent="." groups=["mirrored", "props"]]
transform = Transform3D(-1, 0, 0, 0, 1, 0, 0, 0, 1, 1, 2, 3)

[node name="Plain" type="Node3D" parent="."]

[node name="Bulb" type="OmniLight3D" parent="."]

[node name="Wide" type="Camera3D" parent="."]
keep_aspect = 0

[node name="Tall" type="Camera3D" parent="."]

[node name="Gate" type="StaticBody3D" parent="."]

[node name="Shape" type="CollisionShape3D" parent="Gate"]
shape = SubResource("Box")
disabled = true

[node name="Far" type="StaticBody3D" parent="."]
collision_layer = 1048576
collision_mask = 1
"#;

fn edges() -> IxDocument {
    let p = Project::new();
    p.write("scenes/edges.tscn", EDGES);
    p.read()
}

fn has_entry(doc: &IxDocument, object: &str, feature: &str, severity: Severity) -> bool {
    entries(&doc.report.entries, object)
        .iter()
        .any(|e| e.feature == feature && e.severity == severity)
}

/// Absent properties take Godot's defaults: visible, no shadows, height-kept cameras.
#[test]
fn absent_properties_take_godot_defaults() {
    let doc = edges();
    let s = scene(&doc, "scenes/edges.tscn");
    assert!(node(s, "Plain").visible, "Node3D.visible defaults to true");
    assert!(
        node(s, "Plain").active,
        "Node.process_mode defaults to inherit"
    );
    let IxComponent::Light(bulb) = component(node(s, "Bulb"), "Light") else {
        unreachable!()
    };
    assert!(!bulb.shadows, "Light3D.shadow_enabled defaults to false");
    assert!(
        has_entry(&doc, "Wide", "keep_aspect", Severity::Approximated),
        "KEEP_WIDTH (0) is reported"
    );
    assert!(
        entries(&doc.report.entries, "Tall")
            .iter()
            .all(|e| e.feature != "keep_aspect"),
        "the default, KEEP_HEIGHT, is the engine's"
    );
}

/// A mirrored basis keeps its handedness in a negative x scale; groups become tags.
#[test]
fn mirrored_nodes_keep_negative_scale_and_groups_become_tags() {
    let doc = edges();
    let mirror = node(scene(&doc, "scenes/edges.tscn"), "Mirror");
    assert_eq!(mirror.transform.scale, [-1.0, 1.0, 1.0]);
    let r = mirror.transform.rotation;
    assert!(close(r[3].abs(), 1.0), "no rotation: {r:?}");
    assert_eq!(mirror.transform.translation, [1.0, 2.0, 3.0]);
    assert_eq!(mirror.tags, ["mirrored", "props"]);
}

/// A disabled shape adds no collider and says so; a layer beyond the engine's 16 makes no pair.
#[test]
fn disabled_shapes_and_far_layers_are_reported_not_kept() {
    let doc = edges();
    let s = scene(&doc, "scenes/edges.tscn");
    assert!(
        node(s, "Gate")
            .components
            .iter()
            .all(|c| c.kind() != "Collider"),
        "{:?}",
        kinds(node(s, "Gate"))
    );
    assert!(has_entry(&doc, "Gate/Shape", "shape", Severity::Dropped));
    assert!(
        doc.physics.layer_pairs.iter().flatten().all(|&l| l < 16),
        "{:?}",
        doc.physics.layer_pairs
    );
    assert!(has_entry(
        &doc,
        "Far",
        "collision_mask",
        Severity::Approximated
    ));
}
