//! M21 21.78 (ADR-0509): light strengths and attenuation, rim lighting, body locks and inertia,
//! and turned collision shapes, from Godot's nodes and materials.

use concordia_interchange::{IxComponent, IxMaterial, IxNode, IxTextureFilter, Severity};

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

[node name="Culled" type="MeshInstance3D" parent="."]
mesh = SubResource("Box")
extra_cull_margin = 2.0
custom_aabb = AABB(-1, 0, -1, 2, 3, 2)
"#;

/// M21 21.100: a node's `extra_cull_margin` and `custom_aabb` are its own culling bounds (as
/// Godot culls a mesh whose shader moves its vertices); a node with neither has none.
#[test]
fn cull_margin_and_custom_aabb_carry_over() {
    let p = Project::new();
    p.write("scenes/things.tscn", SCENE);
    let doc = p.read();
    let level = scene(&doc, "scenes/things.tscn");
    let cull = |name: &str| {
        node(level, name).components.iter().find_map(|c| match c {
            IxComponent::CullBounds(b) => Some(*b),
            _ => None,
        })
    };
    assert_eq!(cull("Mesh"), None);
    let b = cull("Culled").expect("its culling bounds");
    assert_eq!(b.margin, 2.0);
    assert_eq!(b.custom, Some([[-1.0, 0.0, -1.0], [1.0, 3.0, 1.0]]));
    let plan = p.lower(&doc);
    let text: String = plan
        .files
        .iter()
        .filter_map(|f| match &f.content {
            concordia_interchange::lower::PlannedContent::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect();
    assert!(
        text.contains("CullBounds"),
        "lowered as the engine's CullBounds"
    );
}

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
        plain.falloff_exponent,
        Some(1.0),
        "unwritten: Godot's default attenuation 1 (d^-1), as measured on Godot 4.6.3"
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
    // M21 21.103: a rim term per light on Godot's fitted curve, at roughness 0.6 a power of
    // 14 × 0.4 and a strength of rim × 1.72 × power^1.1.
    let rim = velvet.model.as_ref().unwrap().rim.as_ref().unwrap();
    let power = 14.0 * 0.4f32;
    assert!(
        (rim.strength - 0.8 * 1.72 * power.powf(1.1)).abs() < 1e-4,
        "{rim:?}"
    );
    assert!((rim.tint - 0.25).abs() < 1e-6, "{rim:?}");
    assert!((rim.power - power).abs() < 1e-5, "{rim:?}");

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
            .any(|e| e.feature == "rim" && e.severity == Severity::Info),
        "rim's fitted curve is noted, not Approximated (M21 21.103)"
    );
}

const RIM_SCENE: &str = r#"[gd_scene load_steps=3 format=3]

[ext_resource type="Texture2D" path="res://art/rim.png" id="1_rim"]

[sub_resource type="StandardMaterial3D" id="Pixel"]
albedo_texture = ExtResource("1_rim")
texture_filter = 2
rim_enabled = true
rim_texture = ExtResource("1_rim")

[sub_resource type="BoxMesh" id="Box"]
material = SubResource("Pixel")

[node name="Root" type="Node3D"]

[node name="Mesh" type="MeshInstance3D" parent="."]
mesh = SubResource("Box")
"#;

/// M21 21.81, 21.85: `rim_texture` masks the rim by its red channel and `texture_filter` reaches
/// every slot, the sheen's too (nearest with mipmaps: exact, so unreported).
#[test]
fn rim_texture_masks_the_rim_and_the_filter_reaches_every_slot() {
    let p = Project::new();
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(4, 4, image::Rgba([200, 100, 0, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    p.bytes("art/rim.png", &png);
    p.write("scenes/rim.tscn", RIM_SCENE);
    let doc = p.read();
    let pixel = doc
        .materials
        .iter()
        .find(|m| m.name.contains("Pixel"))
        .unwrap();
    let pbr = pixel.model.as_ref().unwrap();
    let mask = pbr
        .rim
        .as_ref()
        .unwrap()
        .texture
        .as_ref()
        .expect("the mask");
    assert!(mask.texture.as_str().contains("art/rim.png"), "{mask:?}");
    assert_eq!(mask.filter, IxTextureFilter::Nearest);
    let base = pbr.base_color_texture.as_ref().unwrap();
    assert_eq!(base.filter, IxTextureFilter::Nearest);
    let entries = &doc.report.entries;
    assert!(
        !entries
            .iter()
            .any(|e| e.message.contains("(texture_filter") || e.feature == "texture_filter"),
        "{entries:#?}"
    );
    let rim = entries.iter().find(|e| e.feature == "rim").unwrap();
    assert!(rim.message.contains("red channel masks"), "{rim:#?}");
}

/// M21 21.81, 21.85: the masked rim lowers to the base mixed with its rimmed copy by the mask.
#[test]
fn a_masked_rim_lowers_to_a_mix_by_its_mask() {
    let p = Project::new();
    let mut png = Vec::new();
    image::RgbaImage::from_pixel(4, 4, image::Rgba([200, 100, 0, 255]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    p.bytes("art/rim.png", &png);
    p.write("scenes/rim.tscn", RIM_SCENE);
    let doc = p.read();
    let plan = p.lower(&doc);
    let file = plan
        .files
        .iter()
        .find(|f| f.path.contains("Pixel") && f.path.ends_with(".material.ron"))
        .unwrap_or_else(|| {
            let paths: Vec<&str> = plan.files.iter().map(|f| f.path.as_str()).collect();
            panic!("no material: {paths:?}")
        });
    let concordia_interchange::lower::PlannedContent::Text(text) = &file.content else {
        panic!("text")
    };
    let material = concordia_assets::read_material(text).expect("a material");
    assert_eq!(material.root, "rim_masked");
    let Some(concordia_assets::MaterialNode::Horizontal {
        a,
        b,
        mix_texture,
        mix_uv,
        ..
    }) = material.nodes.get("rim_masked")
    else {
        panic!("{text}")
    };
    assert_eq!((a.as_str(), b.as_str()), ("base", "rim"));
    assert!(mix_texture.is_some());
    assert_eq!(mix_uv.filter, concordia_assets::TextureFilter::Nearest);
    let slab = |n: &str| match &material.nodes[n] {
        concordia_assets::MaterialNode::Slab(s) => s.clone(),
        _ => panic!("{n}"),
    };
    let rim = |n: &str| slab(n).light.and_then(|l| l.rim);
    assert!(rim("base").is_none() && rim("rim").is_some());
    assert!(slab("base").light.is_some(), "the base stays custom-lit");
    // M21 21.100: the rim adds to the surface's own diffuse, not plain Lambert.
    for n in ["base", "rim"] {
        let light = slab(n).light.expect("custom-lit");
        assert_eq!(
            light.diffuse,
            concordia_assets::LightDiffuse::Standard,
            "{n}"
        );
    }
    assert_eq!(
        slab("base").base_color_uv.filter,
        concordia_assets::TextureFilter::Nearest
    );
}
