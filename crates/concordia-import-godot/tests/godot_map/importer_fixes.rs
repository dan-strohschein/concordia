//! M21 21.73: importer fixes from the review of the reference port's report: a model's own
//! materials, `.obj` mesh resources, collider scale, emission added to black, gradient textures
//! and proximity fade on standard materials, a particle mesh's surface material, right-to-left
//! label alignment and the dielectric specular.

use std::sync::Arc;

use concordia_import_gltf::GltfImporter;
use concordia_import_godot::map::GodotFormat;
use concordia_import_obj::ObjImporter;
use concordia_interchange::{
    IxComponent, IxDocument, IxFormat, IxMaterial, IxNode, IxPbr, IxShape, IxUiTextAlign,
    IxUiWidget, Severity,
};

use crate::meshes::plain_surface;
use crate::support::{Project, component, node, scene};

/// The project read with the glTF and OBJ outline readers.
fn read(p: &Project) -> IxDocument {
    GodotFormat::new(vec![Arc::new(GltfImporter), Arc::new(ObjImporter)])
        .unwrap()
        .read(p.path())
        .unwrap()
}

/// A text glTF: node `body` draws mesh `body`, one triangle with material `Skin`.
fn skinned_body_gltf() -> String {
    use base64::Engine as _;
    let bytes: Vec<u8> = [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]
        .iter()
        .flatten()
        .flat_map(|c| c.to_le_bytes())
        .collect();
    let data = base64::engine::general_purpose::STANDARD.encode(&bytes);
    serde_json::json!({
        "asset": {"version": "2.0"},
        "scene": 0,
        "scenes": [{"nodes": [0]}],
        "nodes": [{"name": "body", "mesh": 0}],
        "materials": [{"name": "Skin", "pbrMetallicRoughness": {"baseColorFactor": [0.8, 0.5, 0.4, 1.0]}}],
        "meshes": [{"name": "body", "primitives": [{"attributes": {"POSITION": 0}, "material": 0}]}],
        "accessors": [{"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3",
            "min": [0.0, 0.0, 0.0], "max": [1.0, 1.0, 0.0]}],
        "bufferViews": [{"buffer": 0, "byteOffset": 0, "byteLength": 36}],
        "buffers": [{"byteLength": 36, "uri": format!("data:application/octet-stream;base64,{data}")}]
    })
    .to_string()
}

/// The material `id` of the document.
fn material<'d>(doc: &'d IxDocument, id: &str) -> &'d IxMaterial {
    doc.materials
        .iter()
        .find(|m| m.id.as_str() == id)
        .unwrap_or_else(|| {
            let ids: Vec<&str> = doc.materials.iter().map(|m| m.id.as_str()).collect();
            panic!("no material {id}: {ids:?}")
        })
}

/// The PBR inputs of material `id`.
fn pbr<'d>(doc: &'d IxDocument, id: &str) -> &'d IxPbr {
    material(doc, id).model.as_ref().expect("PBR inputs")
}

/// The first node of `scene` drawing a mesh, and its materials.
fn drawn(nodes: &[IxNode]) -> (&IxNode, Vec<&str>) {
    nodes
        .iter()
        .find_map(|n| {
            n.components.iter().find_map(|c| match c {
                IxComponent::MeshRenderer { materials, .. } => {
                    Some((n, materials.iter().map(|m| m.as_str()).collect()))
                }
                _ => None,
            })
        })
        .expect("a mesh renderer")
}

/// Review item 1: a model drawn with no override uses its own glTF material (the model's
/// `material/<name>` sub-asset), not the default; lowering finds it.
#[test]
fn an_instanced_model_draws_its_own_material() {
    let p = Project::new();
    p.write("models/body.gltf", &skinned_body_gltf());
    p.write(
        "scenes/level.tscn",
        r#"[gd_scene load_steps=2 format=3]

[ext_resource type="PackedScene" path="res://models/body.gltf" id="1_body"]

[node name="Level" type="Node3D"]

[node name="Hero" parent="." instance=ExtResource("1_body")]
"#,
    );
    let doc = read(&p);
    let (n, materials) = drawn(&scene(&doc, "scenes/level.tscn").nodes);
    let id = "godot:res://models/body.gltf::material/Skin";
    assert_eq!(materials, [id], "{}", n.id);
    let own = material(&doc, id);
    let from = own.from_model.as_ref().expect("a model material");
    assert_eq!(from.asset.as_str(), "godot:res://models/body.gltf");
    assert_eq!(from.sub_path, "material/Skin");
    let plan = p.lower(&doc);
    let unmatched: Vec<_> = plan
        .report
        .entries
        .iter()
        .filter(|e| e.feature == "material" || e.feature == "from_model")
        .collect();
    assert!(unmatched.is_empty(), "{unmatched:#?}");
}

/// Review item 3: a node's `Mesh` that is an `.obj` file draws the OBJ (Godot imports it as a
/// mesh), with its `usemtl` material.
#[test]
fn an_obj_mesh_resource_is_drawn() {
    let p = Project::new();
    p.write(
        "models/ball.obj",
        "mtllib ball.mtl\no Ball\nv 0 0 0\nv 1 0 0\nv 0 1 0\nusemtl Glow\nf 1 2 3\n",
    );
    p.write("models/ball.mtl", "newmtl Glow\nKd 1 0.5 0\n");
    p.write(
        "scenes/shot.tscn",
        r#"[gd_scene load_steps=2 format=3]

[ext_resource type="ArrayMesh" path="res://models/ball.obj" id="1_ball"]

[node name="Shot" type="Node3D"]

[node name="Ball" type="MeshInstance3D" parent="."]
mesh = ExtResource("1_ball")
"#,
    );
    let doc = read(&p);
    let shot = scene(&doc, "scenes/shot.tscn");
    let IxComponent::MeshRenderer {
        mesh, materials, ..
    } = component(node(shot, "Ball"), "MeshRenderer")
    else {
        unreachable!()
    };
    assert_eq!(mesh.asset.as_str(), "godot:res://models/ball.obj");
    assert!(mesh.sub_path.starts_with("mesh/"), "{}", mesh.sub_path);
    let glow = "godot:res://models/ball.obj::material/Glow";
    assert_eq!(
        materials.iter().map(|m| m.as_str()).collect::<Vec<_>>(),
        [glow]
    );
    assert!(material(&doc, glow).from_model.is_some());
    assert!(
        !doc.report
            .entries
            .iter()
            .any(|e| e.source_ref.object == "Ball" && e.source_ref.property_path == "mesh"),
        "{:#?}",
        doc.report.entries
    );
}

/// The colliders on `body` in `scene`.
fn colliders<'s>(nodes: &'s [IxNode], body: &str) -> Vec<&'s IxShape> {
    nodes
        .iter()
        .find(|n| n.id.as_str() == body)
        .unwrap()
        .components
        .iter()
        .filter_map(|c| match c {
            IxComponent::Collider(c) => Some(&c.shape),
            _ => None,
        })
        .collect()
}

/// Review item 4: a shape node's scale is baked into its shape; a sphere scaled unevenly takes
/// its largest scale (reported); rotation stays reported.
#[test]
fn collider_scale_is_baked_into_the_shape() {
    let p = Project::new();
    p.write(
        "scenes/bodies.tscn",
        r#"[gd_scene load_steps=4 format=3]

[sub_resource type="CapsuleShape3D" id="Capsule"]
radius = 0.5
height = 2.0

[sub_resource type="BoxShape3D" id="Box"]
size = Vector3(1, 2, 3)

[sub_resource type="SphereShape3D" id="Sphere"]
radius = 1.0

[node name="Bodies" type="Node3D"]

[node name="Player" type="CharacterBody3D" parent="."]

[node name="Shape" type="CollisionShape3D" parent="Player"]
transform = Transform3D(1.5, 0, 0, 0, 1.5, 0, 0, 0, 1.5, 0, 1, 0)
shape = SubResource("Capsule")

[node name="Crate" type="StaticBody3D" parent="."]

[node name="Shape" type="CollisionShape3D" parent="Crate"]
transform = Transform3D(2, 0, 0, 0, 1, 0, 0, 0, 0.5, 0, 0, 0)
shape = SubResource("Box")

[node name="Pickup" type="Area3D" parent="."]

[node name="Shape" type="CollisionShape3D" parent="Pickup"]
transform = Transform3D(1, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0)
shape = SubResource("Sphere")
"#,
    );
    let doc = read(&p);
    let nodes = &scene(&doc, "scenes/bodies.tscn").nodes;
    let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
    match colliders(nodes, "Player")[..] {
        [
            IxShape::Capsule {
                radius,
                half_height,
                ..
            },
        ] => assert!(close(*radius, 0.75) && close(*half_height, 0.75)),
        ref other => panic!("{other:?}"),
    }
    match colliders(nodes, "Crate")[..] {
        [IxShape::Box { half_extents }] => {
            assert!(close(half_extents[0], 1.0) && close(half_extents[1], 1.0));
            assert!(close(half_extents[2], 0.75), "{half_extents:?}");
        }
        ref other => panic!("{other:?}"),
    }
    match colliders(nodes, "Pickup")[..] {
        [IxShape::Sphere { radius }] => assert!(close(*radius, 2.0)),
        ref other => panic!("{other:?}"),
    }
    let notes: Vec<_> = doc
        .report
        .entries
        .iter()
        .filter(|e| e.feature == "shape_scale" || e.feature == "shape_transform")
        .map(|e| (e.source_ref.object.as_str(), e.feature.as_str()))
        .collect();
    assert_eq!(notes, [("Pickup/Shape", "shape_scale")], "{notes:?}");
}

/// Review items 6, 7 and 8 (specular): standard materials' emission over black, a gradient
/// albedo texture, metallic specular and the disabled specular mode.
#[test]
fn standard_material_fixes() {
    let p = Project::new();
    p.bytes("textures/glow.png", b"\x89PNG fixture bytes");
    p.write(
        "scenes/mats.tscn",
        r#"[gd_scene load_steps=6 format=3]

[ext_resource type="Texture2D" path="res://textures/glow.png" id="1_glow"]

[sub_resource type="StandardMaterial3D" id="Armour"]
emission_enabled = true
emission_texture = ExtResource("1_glow")
metallic_specular = 0.7

[sub_resource type="Gradient" id="Dot"]
colors = PackedColorArray(1, 1, 1, 1, 1, 1, 1, 0)

[sub_resource type="GradientTexture2D" id="DotTex"]
gradient = SubResource("Dot")
width = 8
height = 8
fill = 1
fill_from = Vector2(0.5, 0.5)
fill_to = Vector2(1, 0.5)

[sub_resource type="StandardMaterial3D" id="Mist"]
albedo_texture = SubResource("DotTex")
specular_mode = 2

[sub_resource type="BoxMesh" id="Box"]

[node name="Mats" type="Node3D"]

[node name="Brute" type="MeshInstance3D" parent="."]
mesh = SubResource("Box")
material_override = SubResource("Armour")

[node name="Puff" type="MeshInstance3D" parent="."]
mesh = SubResource("Box")
material_override = SubResource("Mist")
"#,
    );
    let doc = read(&p);
    let armour = pbr(&doc, "godot:res://scenes/mats.tscn::Armour");
    assert_eq!(armour.emissive, [1.0; 3], "black + texture is the texture");
    assert!(armour.emissive_texture.is_some());
    assert!((armour.specular - 0.7).abs() < 1e-6);
    let mist = pbr(&doc, "godot:res://scenes/mats.tscn::Mist");
    assert_eq!(mist.specular, 0.0);
    let albedo = mist.base_color_texture.as_ref().expect("a baked albedo");
    let baked = &doc.baked_textures;
    assert!(
        baked
            .iter()
            .any(|b| albedo.texture.as_str() == format!("{}#texture", b.id)),
        "{albedo:?} {baked:?}"
    );
    let flagged: Vec<_> = doc
        .report
        .entries
        .iter()
        .filter(|e| {
            [
                "emission_operator",
                "specular_mode",
                "metallic_specular",
                "albedo_texture",
            ]
            .contains(&e.source_ref.property_path.as_str())
        })
        .collect();
    assert!(flagged.is_empty(), "{flagged:#?}");
}

/// Review items 7 (proximity fade) and 8 (particle mesh material): particles drawing a
/// proximity-faded material fade softly; an `ArrayMesh` draw pass's surface material draws them.
/// Only particles draw it, so the fade entry is Info (M21 21.76; it was Approximated).
#[test]
fn particle_fade_and_mesh_surface_material() {
    let p = Project::new();
    p.write(
        "scenes/fx.tscn",
        &format!(
            r#"[gd_scene load_steps=6 format=3]

[sub_resource type="ParticleProcessMaterial" id="Process"]

[sub_resource type="StandardMaterial3D" id="Spray"]
transparency = 1
proximity_fade_enabled = true
proximity_fade_distance = 0.6

[sub_resource type="QuadMesh" id="Quad"]

[sub_resource type="StandardMaterial3D" id="Shard"]

[sub_resource type="ArrayMesh" id="Shards"]
_surfaces = [{}]

[node name="Fx" type="Node3D"]

[node name="Spray" type="GPUParticles3D" parent="."]
process_material = SubResource("Process")
draw_pass_1 = SubResource("Quad")
material_override = SubResource("Spray")

[node name="Impact" type="CPUParticles3D" parent="."]
mesh = SubResource("Shards")
"#,
            plain_surface(Some("Shard"))
        ),
    );
    let doc = read(&p);
    let fx = scene(&doc, "scenes/fx.tscn");
    let particles = |name: &str| match component(node(fx, name), "Particles") {
        IxComponent::Particles(p) => p.clone(),
        _ => unreachable!(),
    };
    assert!((particles("Spray").soft_fade - 0.6).abs() < 1e-9);
    assert_eq!(
        particles("Impact").material.as_ref().map(|m| m.as_str()),
        Some("godot:res://scenes/fx.tscn::Shard")
    );
    let spray = doc
        .report
        .entries
        .iter()
        .find(|e| e.feature == "proximity_fade")
        .expect("the fade is reported");
    assert_eq!(spray.severity, Severity::Info, "{spray:#?}");
    assert!(
        spray.message.contains("only particles draw it"),
        "{spray:#?}"
    );
}

/// M21 21.76: a proximity-faded material a mesh draws as well keeps its Approximated entry.
#[test]
fn a_faded_material_a_mesh_draws_stays_approximated() {
    let p = Project::new();
    p.write(
        "scenes/fx.tscn",
        r#"[gd_scene load_steps=4 format=3]

[sub_resource type="ParticleProcessMaterial" id="Process"]

[sub_resource type="StandardMaterial3D" id="Mist"]
transparency = 1
proximity_fade_enabled = true

[sub_resource type="QuadMesh" id="Quad"]

[node name="Fx" type="Node3D"]

[node name="Mist" type="GPUParticles3D" parent="."]
process_material = SubResource("Process")
draw_pass_1 = SubResource("Quad")
material_override = SubResource("Mist")

[node name="Pane" type="MeshInstance3D" parent="."]
mesh = SubResource("Quad")
material_override = SubResource("Mist")
"#,
    );
    let doc = read(&p);
    let fade = doc
        .report
        .entries
        .iter()
        .find(|e| e.feature == "proximity_fade")
        .expect("the fade is reported");
    assert_eq!(fade.severity, Severity::Approximated, "{fade:#?}");
    assert!(
        fade.message.contains("a mesh draws it without the fade"),
        "{fade:#?}"
    );
}

/// Review item 8 (XP label): right-to-left text mirrors the default left alignment to the end.
#[test]
fn a_right_to_left_label_aligns_to_the_end() {
    let p = Project::new();
    p.write(
        "scenes/hud.tscn",
        r#"[gd_scene format=3]

[node name="Hud" type="Control"]

[node name="Xp" type="Label" parent="."]
layout_direction = 3
text = "0"

[node name="Name" type="Label" parent="."]
layout_direction = 3
horizontal_alignment = 2
text = "Hero"
"#,
    );
    let doc = read(&p);
    let hud = scene(&doc, "scenes/hud.tscn");
    let align = |name: &str| match component(node(hud, name), "Ui") {
        IxComponent::Ui(u) => match &u.widget {
            IxUiWidget::Text(t) => t.align,
            other => panic!("{other:?}"),
        },
        _ => unreachable!(),
    };
    assert_eq!(align("Xp"), IxUiTextAlign::End);
    assert_eq!(align("Name"), IxUiTextAlign::Start);
    assert!(
        !doc.report
            .entries
            .iter()
            .any(|e| e.message.contains("layout_direction")),
        "{:#?}",
        doc.report.entries
    );
}

/// M21 21.111 (the reference port's mist, spray and spark materials): `billboard_mode = 3`
/// (`BILLBOARD_PARTICLES`) with `billboard_keep_scale` is the particles' own facing, which the
/// Sparx sprites draw (camera-facing, turned by angle, at the particle's scale): reported Info,
/// not Dropped; a billboarded mesh material (mode 1) stays Dropped.
#[test]
fn particle_billboarding_is_the_sprites_facing() {
    let p = Project::new();
    p.write(
        "scenes/fx.tscn",
        r#"[gd_scene load_steps=5 format=3]

[sub_resource type="ParticleProcessMaterial" id="Process"]

[sub_resource type="StandardMaterial3D" id="Mist"]
transparency = 1
billboard_mode = 3
billboard_keep_scale = true

[sub_resource type="StandardMaterial3D" id="Sign"]
billboard_mode = 1

[sub_resource type="QuadMesh" id="Quad"]

[node name="Fx" type="Node3D"]

[node name="Mist" type="GPUParticles3D" parent="."]
process_material = SubResource("Process")
draw_pass_1 = SubResource("Quad")
material_override = SubResource("Mist")

[node name="Sign" type="MeshInstance3D" parent="."]
mesh = SubResource("Quad")
material_override = SubResource("Sign")
"#,
    );
    let doc = read(&p);
    let billboards: Vec<_> = doc
        .report
        .entries
        .iter()
        .filter(|e| e.message.contains("billboard"))
        .collect();
    let mist: Vec<_> = billboards
        .iter()
        .filter(|e| e.source_ref.object.ends_with("Mist"))
        .collect();
    assert_eq!(mist.len(), 1, "{billboards:#?}");
    assert_eq!(mist[0].severity, Severity::Info);
    assert!(mist[0].message.contains("at its scale"), "{mist:#?}");
    let sign = billboards
        .iter()
        .find(|e| e.source_ref.object.ends_with("Sign"))
        .expect("the mesh billboard is reported");
    assert_eq!(sign.severity, Severity::Dropped, "{sign:#?}");
}
