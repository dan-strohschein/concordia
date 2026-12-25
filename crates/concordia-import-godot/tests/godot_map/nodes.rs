//! The node table: every mapped type maps as listed, values convert, unmapped types and
//! properties are reported and kept (M2 2.1's mapping tests, renamed).

use std::collections::BTreeMap;

use concordia_import_godot::map::{MapStatus, MapTarget, NodeTable};
use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;
use serde_json::json;

use crate::support::*;

/// One node of every mapped table type (meshes through an instanced model).
pub const LEVEL: &str = r#"[gd_scene format=3]

[ext_resource type="PackedScene" path="res://models/crate.glb" id="1_crate"]
[ext_resource type="Material" path="res://materials/wood.tres" id="2_wood"]
[ext_resource type="PackedScene" path="res://models/body.glb" id="3_body"]
[ext_resource type="AudioStream" path="res://sounds/hum.wav" id="4_hum"]
[ext_resource type="Texture2D" path="res://art/icon.png" id="5_icon"]

[sub_resource type="BoxShape3D" id="Box"]
size = Vector3(2, 4, 6)

[sub_resource type="SphereShape3D" id="Ball"]
radius = 0.75

[sub_resource type="CapsuleShape3D" id="Pill"]
radius = 0.4
height = 1.8

[sub_resource type="AnimationNodeAnimation" id="Wave"]
animation = &"wave"

[sub_resource type="NavigationMesh" id="Walkable"]
vertices = PackedVector3Array(-2, 0, -2, 2, 0, -2, 2, 0, 2, -2, 0, 2)
polygons = [PackedInt32Array(3, 2, 1, 0)]

[sub_resource type="ParticleProcessMaterial" id="Drift"]
direction = Vector3(0, 1, 0)

[sub_resource type="Environment" id="Haze"]
fog_enabled = true
; Fog volumes draw only in the volumetric fog (M21 21.119).
volumetric_fog_enabled = true

[sub_resource type="BoxMesh" id="Pebble"]

[sub_resource type="MultiMesh" id="Pebbles"]
transform_format = 1
instance_count = 1
mesh = SubResource("Pebble")
buffer = PackedFloat32Array(1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0)

[node name="Level" type="Node3D"]

[node name="Holder" type="Node" parent="."]

[node name="Pivot" type="Node3D" parent="."]
transform = Transform3D(0, 0, 1, 0, 1, 0, -1, 0, 0, 1, 2, 3)
visible = false

[node name="Crate" parent="Pivot" instance=ExtResource("1_crate")]

[node name="mesh" parent="Pivot/Crate" index="0"]
surface_material_override/0 = ExtResource("2_wood")
cast_shadow = 0

[node name="Sun" type="DirectionalLight3D" parent="."]
light_energy = 2.0
shadow_enabled = true

[node name="Lamp" type="OmniLight3D" parent="."]
light_color = Color(1, 0.5, 0.25, 1)
omni_range = 7.0

[node name="Spot" type="SpotLight3D" parent="."]
spot_range = 9.0
spot_angle = 30.0

[node name="Eye" type="Camera3D" parent="."]
current = true
fov = 60.0
near = 0.1
far = 500.0

[node name="Splash" type="Decal" parent="."]
size = Vector3(1, 1, 1)

[node name="Scatter" type="MultiMeshInstance3D" parent="."]
multimesh = SubResource("Pebbles")

[node name="Mist" type="FogVolume" parent="."]
size = Vector3(2, 2, 2)

[node name="Map" type="Camera3D" parent="."]
projection = 1
size = 20.0

[node name="Ground" type="StaticBody3D" parent="."]

[node name="Shape" type="CollisionShape3D" parent="Ground"]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 0, -0.5, 0)
shape = SubResource("Box")

[node name="Lift" type="AnimatableBody3D" parent="."]

[node name="Shape" type="CollisionShape3D" parent="Lift"]
shape = SubResource("Box")

[node name="Rock" type="RigidBody3D" parent="."]
collision_layer = 4
collision_mask = 7
mass = 8.0
linear_damp = 0.5
angular_damp = 0.3
angular_damp_mode = 1
continuous_cd = true

[node name="Shape" type="CollisionShape3D" parent="Rock"]
shape = SubResource("Ball")

[node name="Hero" type="CharacterBody3D" parent="."]
collision_layer = 2
collision_mask = 5

[node name="Shape" type="CollisionShape3D" parent="Hero"]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0.9, 0)
shape = SubResource("Pill")

[node name="Zone" type="Area3D" parent="."]
collision_layer = 0
collision_mask = 2

[node name="Shape" type="CollisionShape3D" parent="Zone"]
shape = SubResource("Box")

[node name="Body" parent="." instance=ExtResource("3_body")]

[node name="Reach" type="SkeletonIK3D" parent="Body/Skeleton3D"]
root_bone = &"base"
tip_bone = &"tip"

[node name="Grip" type="BoneAttachment3D" parent="Body/Skeleton3D"]
bone_idx = 0

[node name="Look" type="LookAtModifier3D" parent="Body/Skeleton3D"]
bone_name = "tip"

[node name="Moves" type="AnimationTree" parent="."]
tree_root = SubResource("Wave")
anim_player = NodePath("../Body/AnimationPlayer")

[node name="Walkway" type="NavigationRegion3D" parent="."]
navigation_mesh = SubResource("Walkable")

[node name="Guide" type="NavigationAgent3D" parent="."]
max_speed = 4.0

[node name="Post" type="NavigationObstacle3D" parent="."]
vertices = PackedVector3Array(-1, 0, -1, 1, 0, -1, 1, 0, 1, -1, 0, 1)
affect_navigation_mesh = true
avoidance_enabled = false

[node name="Motes" type="GPUParticles3D" parent="."]
process_material = SubResource("Drift")

[node name="Embers" type="CPUParticles3D" parent="."]
amount = 4

[node name="Hum" type="AudioStreamPlayer" parent="."]
stream = ExtResource("4_hum")

[node name="Ping" type="AudioStreamPlayer3D" parent="."]
stream = ExtResource("4_hum")

[node name="Air" type="WorldEnvironment" parent="."]
environment = SubResource("Haze")

[node name="Hud" type="Control" parent="."]

[node name="Title" type="Label" parent="Hud"]
text = "Level"

[node name="Go" type="Button" parent="Hud"]
text = "Go"

[node name="Logo" type="TextureRect" parent="Hud"]

[node name="Tint" type="ColorRect" parent="Hud"]

[node name="Frame" type="Panel" parent="Hud"]

[node name="Bar" type="ProgressBar" parent="Hud"]
value = 50.0

[node name="Column" type="VBoxContainer" parent="Hud"]

[node name="Line" type="HBoxContainer" parent="Hud"]

[node name="Cells" type="GridContainer" parent="Hud"]
columns = 3

[node name="Inset" type="MarginContainer" parent="Hud"]

[node name="Card" type="PanelContainer" parent="Hud"]

[node name="Middle" type="CenterContainer" parent="Hud"]

[node name="Prose" type="RichTextLabel" parent="Hud"]
bbcode_enabled = true
text = "[b]Level[/b] one"

[node name="Meter" type="TextureProgressBar" parent="Hud"]
value = 40.0
texture_progress = ExtResource("5_icon")

[node name="Knob" type="TextureButton" parent="Hud"]
texture_normal = ExtResource("5_icon")

[node name="Plate" type="NinePatchRect" parent="Hud"]
texture = ExtResource("5_icon")
patch_margin_left = 4

[node name="Scroller" type="ScrollContainer" parent="Hud"]

[node name="Pages" type="TabContainer" parent="Hud"]

[node name="First" type="Control" parent="Hud/Pages"]

[node name="Choice" type="OptionButton" parent="Hud"]
item_count = 1
popup/item_0/text = "One"

[node name="Spin" type="SpinBox" parent="Hud"]
suffix = "%"

[node name="Badge" type="Sprite2D" parent="Hud"]
texture = ExtResource("5_icon")

[node name="Heights" type="GPUParticlesCollisionHeightField3D" parent="."]

[node name="Clock" type="Timer" parent="."]
wait_time = 0.5

[node name="Mark" type="Marker3D" parent="."]
gizmo_extents = 0.5

[node name="Icon" type="Sprite3D" parent="."]
texture = ExtResource("5_icon")
billboard = 1

[node name="Tag" type="Label3D" parent="."]
text = "Level one"
"#;

/// The node in `LEVEL` that shows each table type (for `Parent` targets, the shape node).
const FIXTURES: [(&str, &str); 58] = [
    ("Node", "Holder"),
    ("Node3D", "Pivot"),
    ("MeshInstance3D", "Pivot/Crate/mesh"),
    ("DirectionalLight3D", "Sun"),
    ("OmniLight3D", "Lamp"),
    ("SpotLight3D", "Spot"),
    ("Camera3D", "Eye"),
    ("Decal", "Splash"),
    ("MultiMeshInstance3D", "Scatter"),
    ("FogVolume", "Mist"),
    ("StaticBody3D", "Ground"),
    ("AnimatableBody3D", "Lift"),
    ("RigidBody3D", "Rock"),
    ("CharacterBody3D", "Hero"),
    ("Area3D", "Zone"),
    ("CollisionShape3D", "Ground/Shape"),
    ("CollisionShape3D", "Zone/Shape"),
    ("Skeleton3D", "Body/Skeleton3D"),
    ("SkeletonIK3D", "Body/Skeleton3D/Reach"),
    ("LookAtModifier3D", "Body/Skeleton3D/Look"),
    ("BoneAttachment3D", "Body/Skeleton3D/Grip"),
    ("AnimationPlayer", "Body/AnimationPlayer"),
    ("AnimationTree", "Moves"),
    ("NavigationRegion3D", "Walkway"),
    ("NavigationAgent3D", "Guide"),
    ("NavigationObstacle3D", "Post"),
    ("GPUParticles3D", "Motes"),
    ("CPUParticles3D", "Embers"),
    ("AudioStreamPlayer", "Hum"),
    ("AudioStreamPlayer3D", "Ping"),
    ("WorldEnvironment", "Air"),
    ("Control", "Hud"),
    ("Label", "Hud/Title"),
    ("Button", "Hud/Go"),
    ("TextureRect", "Hud/Logo"),
    ("ColorRect", "Hud/Tint"),
    ("Panel", "Hud/Frame"),
    ("ProgressBar", "Hud/Bar"),
    ("VBoxContainer", "Hud/Column"),
    ("HBoxContainer", "Hud/Line"),
    ("GridContainer", "Hud/Cells"),
    ("MarginContainer", "Hud/Inset"),
    ("PanelContainer", "Hud/Card"),
    ("CenterContainer", "Hud/Middle"),
    ("RichTextLabel", "Hud/Prose"),
    ("TextureProgressBar", "Hud/Meter"),
    ("TextureButton", "Hud/Knob"),
    ("NinePatchRect", "Hud/Plate"),
    ("ScrollContainer", "Hud/Scroller"),
    ("TabContainer", "Hud/Pages"),
    ("OptionButton", "Hud/Choice"),
    ("SpinBox", "Hud/Spin"),
    ("Sprite2D", "Hud/Badge"),
    ("Timer", "Clock"),
    ("GPUParticlesCollisionHeightField3D", "Heights"),
    ("Marker3D", "Mark"),
    ("Sprite3D", "Icon"),
    ("Label3D", "Tag"),
];

/// A 16 × 16 picture for the sprite.
fn icon_png() -> Vec<u8> {
    let mut out = Vec::new();
    image::RgbaImage::from_pixel(16, 16, image::Rgba([255, 255, 255, 255]))
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

pub fn level_project() -> Project {
    let p = Project::new();
    p.cube_glb("models/crate.glb");
    p.skinned_glb("models/body.glb");
    p.bytes("sounds/hum.wav", b"RIFF fixture");
    p.bytes("art/icon.png", &icon_png());
    p.write("scenes/level.tscn", LEVEL);
    p
}

/// Every type the table maps (or maps in part) has a fixture node, and that node (or its
/// parent, for `Parent` targets) gets the table's components.
#[test]
fn standard_nodes_map_per_table() {
    let table = NodeTable::standard().unwrap();
    let doc = level_project().read();
    let level = scene(&doc, "scenes/level.tscn");
    let fixtures: BTreeMap<&str, Vec<&str>> =
        FIXTURES.iter().fold(BTreeMap::new(), |mut m, (t, p)| {
            m.entry(*t).or_default().push(*p);
            m
        });
    for e in table
        .nodes
        .iter()
        .filter(|e| !e.abstract_class && e.status != MapStatus::Unmapped)
        // Addon nodes keyed by their script (`script:<file>`, M21 21.22) have their own fixtures.
        .filter(|e| !e.godot_type.starts_with("script:"))
    {
        let paths = fixtures
            .get(e.godot_type.as_str())
            .unwrap_or_else(|| panic!("{} is mapped but has no fixture node", e.godot_type));
        for path in paths {
            let target = match e.target {
                MapTarget::Node => *path,
                MapTarget::Parent => path.rsplit_once('/').map_or(".", |(p, _)| p),
            };
            let got = kinds(node(level, target));
            for want in &e.components {
                assert!(
                    got.contains(&want.as_str()),
                    "{} at {path}: {want} missing from {got:?}",
                    e.godot_type
                );
            }
            assert!(
                !got.contains(&"Unknown"),
                "{path} mapped everything it carries: {got:?}"
            );
        }
    }
    check_values(&doc, level);
}

fn check_values(doc: &IxDocument, level: &IxScene) {
    // Node3D: rows of a quarter turn about +Y, the origin, and visibility.
    let pivot = node(level, "Pivot");
    let half = std::f64::consts::FRAC_1_SQRT_2;
    let r = pivot.transform.rotation;
    assert!(
        close(r[0], 0.0) && close(r[1].abs(), half) && close(r[2], 0.0) && close(r[3].abs(), half),
        "{r:?}"
    );
    assert!(r[1] * r[3] > 0.0, "+90° about +Y: {r:?}");
    assert_eq!(pivot.transform.translation, [1.0, 2.0, 3.0]);
    assert!(!pivot.visible, "visible = false hides the node (M21 21.6)");
    assert!(pivot.active, "a hidden node still runs");
    assert_eq!(node(level, "Pivot/Crate").parent, Some(IxId::new("Pivot")));
    // A mesh of an instanced model, with its override material and shadow setting.
    let IxComponent::MeshRenderer {
        mesh,
        materials,
        cast_shadows,
    } = component(node(level, "Pivot/Crate/mesh"), "MeshRenderer")
    else {
        unreachable!()
    };
    assert_eq!(mesh.asset, IxId::new("godot:res://models/crate.glb"));
    assert!(mesh.sub_path.starts_with("mesh/"), "{}", mesh.sub_path);
    assert_eq!(materials, &[IxId::new("godot:res://materials/wood.tres")]);
    assert!(!cast_shadows);
    assert!(
        doc.assets
            .iter()
            .any(|a| a.path == "models/crate.glb" && a.kind == IxAssetKind::Model),
        "{:?}",
        doc.assets
    );
    // Lights: unitless energy, linear colour, ranges and cones.
    let IxComponent::Light(sun) = component(node(level, "Sun"), "Light") else {
        unreachable!()
    };
    assert_eq!(sun.kind, IxLightKind::Directional);
    assert_eq!(
        sun.intensity,
        IxLightIntensity {
            value: 2.0,
            unit: IxLightUnit::Unitless {
                source_pipeline: "godot-energy".into()
            }
        }
    );
    assert!(sun.shadows);
    let IxComponent::Light(lamp) = component(node(level, "Lamp"), "Light") else {
        unreachable!()
    };
    assert_eq!(lamp.kind, IxLightKind::Point { range: 7.0 });
    assert!((lamp.color[1] - 0.214_041).abs() < 1e-5, "{:?}", lamp.color);
    assert!((lamp.color[2] - 0.050_876).abs() < 1e-5, "{:?}", lamp.color);
    let IxComponent::Light(spot) = component(node(level, "Spot"), "Light") else {
        unreachable!()
    };
    assert_eq!(
        spot.kind,
        IxLightKind::Spot {
            range: 9.0,
            inner_angle: 0.0,
            outer_angle: 30f64.to_radians()
        }
    );
    // Godot's eased cone (M21 21.99): its default exponent, and no approximation left.
    assert_eq!(spot.angle_attenuation, Some(1.0));
    assert!(
        !entries(&doc.report.entries, "Spot")
            .iter()
            .any(|e| e.feature == "spot_cone")
    );
    // Cameras.
    assert_eq!(
        component(node(level, "Eye"), "Camera"),
        &IxComponent::Camera(IxCamera {
            projection: IxProjection::Perspective {
                fov_y: 60f64.to_radians(),
                near: 0.1,
                far: 500.0
            },
            priority: 1,
            post: None
        })
    );
    assert_eq!(
        component(node(level, "Map"), "Camera"),
        &IxComponent::Camera(IxCamera {
            projection: IxProjection::Orthographic {
                height: 20.0,
                near: 0.05,
                far: 4000.0
            },
            priority: 0,
            post: None
        })
    );
    check_physics(level);
}

fn body(n: &IxNode) -> &IxBody {
    match component(n, "RigidBody") {
        IxComponent::RigidBody(b) => b,
        _ => unreachable!(),
    }
}

fn collider(n: &IxNode) -> &IxCollider {
    match component(n, "Collider") {
        IxComponent::Collider(c) => c,
        _ => unreachable!(),
    }
}

fn check_physics(level: &IxScene) {
    let ground = node(level, "Ground");
    assert_eq!(body(ground).kind, IxBodyKind::Static);
    assert_eq!(
        collider(ground),
        &IxCollider {
            shape: IxShape::Box {
                half_extents: [1.0, 2.0, 3.0]
            },
            offset: [0.0, -0.5, 0.0],
            is_sensor: false,
            material: None,
            rotation: concordia_interchange::IDENTITY_ROTATION,
        }
    );
    assert_eq!(ground.layer, Some(0), "Godot layer 1 is engine layer 0");
    assert_eq!(body(node(level, "Lift")).kind, IxBodyKind::Kinematic);
    let rock = node(level, "Rock");
    assert_eq!(
        body(rock),
        &IxBody {
            kind: IxBodyKind::Dynamic,
            mass: Some(8.0),
            linear_damping: 0.6,
            angular_damping: 0.3,
            gravity_scale: 1.0,
            ccd: true,
            lock_translation: [false; 3],
            lock_rotation: [false; 3],
            inertia: None,
        },
        "combined linear damping adds the project default 0.1; replaced angular doesn't"
    );
    assert_eq!(rock.layer, Some(2));
    assert_eq!(collider(rock).shape, IxShape::Sphere { radius: 0.75 });
    let hero = node(level, "Hero");
    assert_eq!(body(hero).kind, IxBodyKind::Character);
    assert_eq!(
        collider(hero).shape,
        IxShape::Capsule {
            radius: 0.4,
            half_height: 0.5,
            axis: IxShapeAxis::Y
        }
    );
    assert_eq!(collider(hero).offset, [0.0, 0.9, 0.0]);
    assert_eq!(hero.layer, Some(1));
    let zone = node(level, "Zone");
    assert_eq!(body(zone).kind, IxBodyKind::Kinematic);
    assert!(collider(zone).is_sensor, "area shapes are sensors");
    assert_eq!(zone.layer, None);
}

/// M21 21.95: every object keeps its own layer and mask bits (the collider's collision groups,
/// Godot's either-mask rule), so no layer pairs are written and nothing is reported.
#[test]
fn collision_layers_and_masks_map_to_per_object_groups() {
    let doc = level_project().read();
    assert!(doc.physics.layer_pairs.is_empty());
    let level = scene(&doc, "scenes/level.tscn");
    let bits = |name: &str| node(level, name).collision.map(|b| (b.layers, b.mask));
    assert_eq!(bits("Rock"), Some((4, 7)));
    assert_eq!(bits("Hero"), Some((2, 5)));
    assert_eq!(bits("Zone"), Some((0, 2)));
    assert_eq!(bits("Ground"), Some((1, 1)));
    assert!(
        !doc.report
            .entries
            .iter()
            .any(|e| e.feature == "collision_mask" || e.feature == "collision_layer"),
        "{:?}",
        doc.report.entries
    );
}

const ODDITIES: &str = r#"[gd_scene format=3]

[sub_resource type="TextMesh" id="TextMesh_1"]

[node name="Root" type="Node3D"]

[node name="Ladder" type="NavigationLink3D" parent="."]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 3, 0)
bidirectional = false

[node name="Gizmo" type="FancyGizmo3D" parent="."]
transform = Transform3D(1, 0, 0, 0, 1, 0, 0, 0, 1, 5, 0, 0)
wobble = 3

[node name="Settings" type="FancyThing" parent="."]
level = 2

[node name="Lamp" type="OmniLight3D" parent="."]
light_bake_mode = 1
editor_description = "the lamp"

[node name="Box" type="MeshInstance3D" parent="."]
mesh = SubResource("TextMesh_1")
"#;

fn oddities() -> Project {
    let p = Project::new();
    p.write("scenes/odd.tscn", ODDITIES);
    p
}

/// A type the table leaves unmapped, or doesn't list, still becomes an entity (with its
/// transform when it has one); its data is an `Unknown` component the report names.
#[test]
fn unmapped_node_type_is_reported_not_dropped() {
    let p = oddities();
    let doc = p.read();
    let odd = scene(&doc, "scenes/odd.tscn");
    let sparks = node(odd, "Ladder");
    assert_eq!(sparks.transform.translation, [0.0, 3.0, 0.0]);
    assert_eq!(
        sparks.components,
        [IxComponent::Unknown {
            source_type: "NavigationLink3D".into(),
            raw: json!({"bidirectional": false}),
        }]
    );
    let gizmo = node(odd, "Gizmo");
    assert_eq!(
        gizmo.transform.translation,
        [5.0, 0.0, 0.0],
        "a Transform3D is kept"
    );
    assert_eq!(
        gizmo.components,
        [IxComponent::Unknown {
            source_type: "FancyGizmo3D".into(),
            raw: json!({"wobble": 3}),
        }]
    );
    assert!(
        entries(&doc.report.entries, "Gizmo")
            .iter()
            .any(|e| e.feature == "type:FancyGizmo3D"),
        "types missing from the table are named"
    );
    assert_eq!(
        node(odd, "Settings").components,
        [IxComponent::Unknown {
            source_type: "FancyThing".into(),
            raw: json!({"level": 2}),
        }]
    );
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let sparks_entry = plan
        .report
        .entries
        .iter()
        .find(|e| e.source_ref.object == "Ladder" && e.feature == "Unknown:NavigationLink3D")
        .expect("the report names the unmapped node");
    assert_eq!(sparks_entry.severity, Severity::Dropped);
    assert_eq!(sparks_entry.source_ref.file, "godot:res://scenes/odd.tscn");
    let text = plan
        .files
        .iter()
        .find(|f| f.path == format!("{DEST}/scenes/odd.scene.ron"))
        .map(|f| format!("{:?}", f.content))
        .unwrap();
    assert!(text.contains("Ladder"), "the entity exists: {text}");
}

/// Properties no mapper reads stay verbatim (as JSON, or Godot text) in provenance, beside
/// the components that did map.
#[test]
fn import_preserves_unknown_properties_in_provenance() {
    let p = oddities();
    let doc = p.read();
    let odd = scene(&doc, "scenes/odd.tscn");
    let lamp = node(odd, "Lamp");
    assert_eq!(kinds(lamp), ["Light", "Unknown"]);
    assert_eq!(
        component(lamp, "Unknown"),
        &IxComponent::Unknown {
            source_type: "OmniLight3D:properties".into(),
            raw: json!({"light_bake_mode": 1, "editor_description": "the lamp"}),
        }
    );
    // A property the table names but whose value can't map is kept too, with its own entry.
    let IxComponent::Unknown { raw, .. } = component(node(odd, "Box"), "Unknown") else {
        unreachable!()
    };
    assert_eq!(
        raw,
        &json!({"mesh": {"godot": "SubResource(\"TextMesh_1\")"}})
    );
    assert!(
        entries(&doc.report.entries, "Box")
            .iter()
            .any(|e| e.feature == "mesh" && e.severity == Severity::Dropped)
    );
    let plan = p.lower(&doc);
    let record = plan
        .provenance
        .records
        .iter()
        .find(|r| r.source == "godot:res://scenes/odd.tscn/Lamp")
        .expect("the lamp has a provenance record");
    let kept = record
        .unmapped
        .iter()
        .find(|u| u.feature == "Unknown:OmniLight3D:properties")
        .expect("its unmapped properties are in provenance");
    assert_eq!(kept.value["Unknown"]["raw"]["light_bake_mode"], 1);
}

/// Every node, instance, model and oddity of the fixtures together: lowering maps or reports
/// every component, and keeps every dropped one in provenance.
#[test]
fn godot_import_report_has_no_silent_drops() {
    let p = level_project();
    p.write("scenes/odd.tscn", ODDITIES);
    crate::instances::add_grove(&p);
    let doc = p.read();
    assert_eq!(doc.scenes.len(), 4);
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
}
