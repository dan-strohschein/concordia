//! M21 21.78 (ADR-0509): light strengths and attenuation, rim lighting, body locks and inertia,
//! and turned collision shapes, from Godot's nodes and materials.

use concordia_interchange::{IxComponent, IxMaterial, IxNode, Severity};

use crate::support::{Project, close, node, scene};

const SCENE: &str = r#"[gd_scene load_steps=4 format=3]

[sub_resource type="StandardMaterial3D" id="Velvet"]
albedo_color = Color(1, 0, 0, 1)
roughness = 0.6
rim_enabled = true
rim = 0.8
rim_tint = 0.25

[sub_resource type="BoxMesh" id="Box"]
material = SubResource("Velvet")

[sub_resource type="BoxShape3D" id="Hull"]
size = Vector3(1, 2, 1)

[node name="Root" type="Node3D"]

[node name="Glow" type="OmniLight3D" parent="."]
light_indirect_energy = 0.6
light_specular = 0.0
light_volumetric_fog_energy = 0.0
omni_attenuation = 4.5

[node name="Plain" type="OmniLight3D" parent="."]

[node name="Ball" type="RigidBody3D" parent="."]
lock_rotation = true
axis_lock_linear_y = true
inertia = Vector3(4, 0, 4)

[node name="Hull" type="CollisionShape3D" parent="Ball"]
transform = Transform3D(0, -1, 0, 1, 0, 0, 0, 0, 1, 0, 0.5, 0)
shape = SubResource("Hull")

[node name="Mesh" type="MeshInstance3D" parent="."]
mesh = SubResource("Box")
"#;

fn light(n: &IxNode) -> &concordia_interchange::IxLight {
    n.components
        .iter()
        .find_map(|c| match c {
            IxComponent::Light(l) => Some(l),
            _ => None,
        })
        .unwrap()
}

#[test]
fn lights_bodies_shapes_and_rim_carry_over() {
    let p = Project::new();
    p.write("scenes/things.tscn", SCENE);
    let doc = p.read();
    let s = scene(&doc, "scenes/things.tscn");

    let glow = light(node(s, "Glow"));
    assert_eq!(glow.falloff_exponent, Some(4.5));
    assert!(close(glow.indirect_scale, 0.6));
    assert!(
        close(glow.specular_scale, 0.0),
        "light_specular 0: no highlight"
    );
    assert!(close(glow.volumetric_scale, 0.0));
    let plain = light(node(s, "Plain"));
    assert_eq!(
        plain.falloff_exponent, None,
        "unwritten: inverse square stays"
    );
    assert!(
        close(plain.specular_scale, 1.0),
        "Godot's default 0.5 is the unscaled highlight"
    );

    let ball = node(s, "Ball");
    let body = ball
        .components
        .iter()
        .find_map(|c| match c {
            IxComponent::RigidBody(b) => Some(b),
            _ => None,
        })
        .unwrap();
    assert_eq!(body.lock_rotation, [true; 3]);
    assert_eq!(body.lock_translation, [false, true, false]);
    assert_eq!(body.inertia, Some([4.0, 0.0, 4.0]));
    let hull = ball
        .components
        .iter()
        .find_map(|c| match c {
            IxComponent::Collider(c) => Some(c),
            _ => None,
        })
        .unwrap();
    // A quarter turn about Z.
    let h = std::f64::consts::FRAC_1_SQRT_2;
    for (got, want) in hull.rotation.iter().zip([0.0, 0.0, h, h]) {
        assert!((got.abs() - want).abs() < 1e-6, "{:?}", hull.rotation);
    }
    assert!(close(hull.offset[1], 0.5));

    let velvet: &IxMaterial = doc
        .materials
        .iter()
        .find(|m| m.name.contains("Velvet"))
        .unwrap();
    let sheen = velvet.model.as_ref().unwrap().sheen.as_ref().unwrap();
    // rim × mix(white, albedo, tint): red keeps 0.8, green and blue 0.8 × 0.75.
    assert!((sheen.color[0] - 0.8).abs() < 1e-6, "{sheen:?}");
    assert!((sheen.color[1] - 0.6).abs() < 1e-6, "{sheen:?}");
    assert!((sheen.roughness - 0.6).abs() < 1e-6, "{sheen:?}");

    let entries = &doc.report.entries;
    let dropped = |what: &str| {
        entries
            .iter()
            .any(|e| e.severity == Severity::Dropped && e.message.contains(what))
    };
    for gone in [
        "light_indirect_energy",
        "omni_attenuation",
        "lock_rotation",
        "inertia",
        "rim_tint",
    ] {
        assert!(!dropped(gone), "{gone} is carried: {entries:#?}");
    }
    assert!(
        !entries.iter().any(|e| e.feature == "shape_transform"),
        "the shape's rotation is carried"
    );
    assert!(
        entries
            .iter()
            .any(|e| e.feature == "rim" && e.severity == Severity::Approximated),
        "rim as sheen is reported"
    );
}
