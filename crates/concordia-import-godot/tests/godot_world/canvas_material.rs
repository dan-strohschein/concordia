//! M21 21.59: a `ColorRect` or `TextureRect` whose `material` is a `ShaderMaterial` with a
//! `canvas_item` shader is filled by the translated `Ui`-domain material (Unreal's widget
//! material brush): its colour is the tint (Godot's `COLOR` on entry), its picture the
//! material's `TEXTURE`.

use concordia_assets::{AssetRef, MaterialDomain, read_material};
use concordia_interchange::*;
use concordia_ui::{Background, UiStyle};

use crate::engine::*;
use crate::support::*;

const SHADER: &str = "shader_type canvas_item;
render_mode unshaded, blend_disabled;
uniform float strength = 0.5;
void fragment() {
    COLOR = vec4(UV, strength, 1.0) * texture(TEXTURE, UV) * COLOR;
}
";

const SCENE: &str = r#"[gd_scene format=3]

[ext_resource type="Shader" path="res://ui/glow.gdshader" id="1_s"]
[ext_resource type="Texture2D" path="res://ui/map.png" id="2_t"]

[sub_resource type="ShaderMaterial" id="M_a"]
shader = ExtResource("1_s")
shader_parameter/strength = 0.25

[node name="Hud" type="Control"]

[node name="Bar" type="ColorRect" parent="."]
material = SubResource("M_a")
offset_right = 100.0
offset_bottom = 20.0
color = Color(1, 0, 0, 1)

[node name="Map" type="TextureRect" parent="."]
material = SubResource("M_a")
offset_right = 64.0
offset_bottom = 64.0
texture = ExtResource("2_t")
"#;

#[test]
fn a_canvas_item_shader_material_fills_its_widget() {
    let p = Project::new();
    p.write("ui/glow.gdshader", SHADER);
    p.bytes("ui/map.png", b"\x89PNG fixture bytes");
    p.write("ui/hud.tscn", SCENE);
    let doc = p.read();
    let level = scene(&doc, "ui/hud.tscn");
    let IxComponent::Ui(bar) = component(node(level, "Bar"), "Ui") else {
        unreachable!()
    };
    let material = bar.material.clone().expect("the box names its material");
    let Some(m) = doc.materials.iter().find(|m| m.id == material) else {
        let ids: Vec<_> = doc.materials.iter().map(|m| &m.id).collect();
        panic!(
            "no material {material:?} in {ids:?}; report {:#?}",
            doc.report.entries
        );
    };
    assert!(m.slang.as_ref().is_some_and(|s| s.ui), "{m:?}");
    assert!(
        !doc.report
            .entries
            .iter()
            .any(|e| e.feature == "render_mode"),
        "a canvas item's render modes are the translator's to note: {:#?}",
        doc.report.entries
    );

    let plan = p.lower(&doc);
    let s = read_scene(&plan, "hud");
    let style: UiStyle = get(entity(&s, "Bar"), "UiStyle");
    let Some(Background::Material {
        material: r,
        texture,
        tint,
    }) = style.background
    else {
        panic!("{:?}", style.background);
    };
    assert_eq!(
        tint,
        [1.0, 0.0, 0.0, 1.0],
        "the ColorRect's colour tints it"
    );
    assert_eq!(texture, None);
    let file = path_of(&plan, &r);
    let lowered = read_material(text(&plan, &file)).unwrap();
    assert_eq!(lowered.domain, MaterialDomain::Ui);

    let map: UiStyle = get(entity(&s, "Map"), "UiStyle");
    let Some(Background::Material { texture, .. }) = map.background else {
        panic!("{:?}", map.background);
    };
    assert!(
        matches!(texture, Some(AssetRef::Asset { .. })),
        "the TextureRect's picture is the material's TEXTURE"
    );
    assert!(
        !has(entity(&s, "Map"), "UiImage"),
        "the material draws the picture"
    );
}
