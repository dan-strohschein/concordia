//! Per-instance shader parameters (M21 21.10): a shader's `instance uniform`s become the
//! stand-in's per-instance parameters (driving the PBR input their name stands for), and a
//! node's `instance_shader_parameters/*` its `MaterialParams`; what can't land is reported.

use concordia_assets::{MaterialParams, ParamValue};
use concordia_interchange::lower::PlannedContent;
use concordia_interchange::*;

use crate::support::*;

const SHADER: &str = "shader_type spatial;
instance uniform vec4 tint : source_color = vec4(0.5, 0.5, 0.5, 1.0);
// instance uniform float commented = 1.0;
instance uniform float roughness_amount = 0.25;
instance uniform float wobble = 0.0;
instance uniform sampler2D skin;
void fragment() { ALBEDO = tint.rgb; ROUGHNESS = roughness_amount; }
";

const MATERIAL: &str = r#"[gd_resource type="ShaderMaterial" format=3]

[ext_resource type="Shader" path="res://shaders/tint.gdshader" id="1_tint"]

[resource]
shader = ExtResource("1_tint")
"#;

const SCENE: &str = r#"[gd_scene format=3]

[ext_resource type="Material" path="res://materials/tint.tres" id="1_tint"]

[sub_resource type="BoxMesh" id="Box"]

[node name="Root" type="Node3D"]

[node name="Red" type="MeshInstance3D" parent="."]
mesh = SubResource("Box")
material_override = ExtResource("1_tint")
instance_shader_parameters/tint = Color(1, 0, 0, 1)
instance_shader_parameters/roughness_amount = 0.75

[node name="Half" type="MeshInstance3D" parent="."]
mesh = SubResource("Box")
material_override = ExtResource("1_tint")
instance_shader_parameters/tint = Color(0.5, 0.5, 0.5, 1)
instance_shader_parameters/ghost = 2.0
instance_shader_parameters/label = "text"

[node name="Plain" type="MeshInstance3D" parent="."]
mesh = SubResource("Box")
material_override = ExtResource("1_tint")
"#;

fn project() -> Project {
    let p = Project::new();
    p.write("shaders/tint.gdshader", SHADER);
    p.write("materials/tint.tres", MATERIAL);
    p.write("scenes/level.tscn", SCENE);
    p
}

fn params(n: &IxNode) -> Option<&MaterialParams> {
    n.components.iter().find_map(|c| match c {
        IxComponent::MaterialParams(p) => Some(p),
        _ => None,
    })
}

fn planned<'p>(plan: &'p ImportPlan, suffix: &str) -> &'p str {
    let file = plan.files.iter().find(|f| f.path.ends_with(suffix));
    match &file.unwrap_or_else(|| panic!("no {suffix}")).content {
        PlannedContent::Text(t) | PlannedContent::TextIfAbsent(t) => t,
        _ => panic!("{suffix} is text"),
    }
}

#[test]
fn instance_uniforms_become_the_stand_ins_parameters() {
    let doc = project().read();
    let m = doc
        .materials
        .iter()
        .find(|m| m.id.as_str() == "godot:res://materials/tint.tres")
        .unwrap();
    let declared = &m.fallback.as_ref().expect("a stand-in").instance_parameters;
    let names: Vec<&str> = declared.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(
        names,
        ["tint", "roughness_amount", "wobble"],
        "samplers and comments left out"
    );
    assert_eq!(declared[0].drives, Some(IxPbrInput::BaseColor));
    let ParamValue::Color(c) = declared[0].default else {
        panic!("a colour: {:?}", declared[0].default)
    };
    assert!(
        (c[0] - 0.214).abs() < 1e-3,
        "source_color defaults are linearised: {c:?}"
    );
    assert_eq!(declared[1].drives, Some(IxPbrInput::Roughness));
    assert_eq!(declared[1].default, ParamValue::Float(0.25));
    assert_eq!(declared[2].drives, None);
}

#[test]
fn node_values_become_material_params() {
    let doc = project().read();
    let level = scene(&doc, "scenes/level.tscn");
    let red = params(node(level, "Red")).expect("Red's values");
    assert_eq!(red.values["tint"], ParamValue::Color([1.0, 0.0, 0.0, 1.0]));
    assert_eq!(red.values["roughness_amount"], ParamValue::Float(0.75));
    let half = params(node(level, "Half")).expect("Half's values");
    let ParamValue::Color(c) = half.values["tint"] else {
        panic!("a colour")
    };
    assert!(
        (c[0] - 0.214).abs() < 1e-3,
        "a source_color value is linearised: {c:?}"
    );
    assert_eq!(
        half.values["ghost"],
        ParamValue::Float(2.0),
        "kept, reported on lowering"
    );
    assert!(!half.values.contains_key("label"));
    assert!(
        doc.report
            .entries
            .iter()
            .any(|e| e.source_ref.property_path == "instance_shader_parameters/label"),
        "a value without numbers is reported"
    );
    assert!(params(node(level, "Plain")).is_none());
}

#[test]
fn lowering_declares_instance_nodes_and_writes_the_component() {
    let p = project();
    let doc = p.read();
    let plan = p.lower(&doc);
    let material = planned(&plan, "tint.material.ron");
    let read =
        concordia_assets::read_material(material).unwrap_or_else(|e| panic!("{e}\n{material}"));
    let shader = read.shader.as_ref().expect("a shader graph");
    assert_eq!(shader.nodes["tint"].op, "instance.color");
    assert_eq!(shader.nodes["roughness_amount"].op, "instance.float");
    assert!(!shader.nodes.contains_key("wobble"));
    assert_eq!(shader.drives.len(), 2, "{material}");
    let level = planned(&plan, "level.scene.ron");
    assert_eq!(level.matches("MaterialParams").count(), 2, "{level}");
    let report = &plan.report.entries;
    assert!(
        report
            .iter()
            .any(|e| e.message.contains("\"wobble\"") && e.severity == Severity::Approximated),
        "a parameter standing for nothing is reported"
    );
    assert!(
        report
            .iter()
            .any(|e| e.message.contains("\"ghost\"") && e.severity == Severity::Dropped),
        "a value the material doesn't declare is reported"
    );
}
