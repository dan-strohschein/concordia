//! Material graphs and instances → PBR inputs (ordered rules), baked fallbacks and the DirectX
//! normal map's green.

use concordia_assets::ChannelSource;
use concordia_interchange::{IxComponent, IxDocument, IxMaterial, Severity};
use serde_json::{Value, json};

use crate::common::*;

const MI_CRATE: &str = "unreal:/Game/Materials/MI_Crate.MI_Crate";
const M_GROUND: &str = "unreal:/Game/Materials/M_Ground.M_Ground";
const GROUND_JSON: &str = "materials/Materials/M_Ground.json";

fn mesh_material<'d>(doc: &'d IxDocument, mesh_node: &str) -> &'d IxMaterial {
    let id = find(node(doc, mesh_node), |c| match c {
        IxComponent::MeshRenderer { materials, .. } => materials.first(),
        _ => None,
    });
    material(doc, id.as_str())
}

#[test]
fn material_instance_parameters_map_to_pbr() {
    let doc = sample();
    insta::assert_json_snapshot!("mi_crate", material(&doc, MI_CRATE));
    // MI_Door's own tint wins over its parent's default, and its engine textures are defaults.
    let door = material(&doc, "unreal:/Game/Materials/MI_Door.MI_Door");
    let pbr = door.model.as_ref().unwrap();
    assert_eq!(pbr.base_color, [0.35, 0.2, 0.1, 1.0]);
    assert!(pbr.base_color_texture.is_none() && pbr.normal_texture.is_none());
    assert!((pbr.roughness - 0.6).abs() < 1e-6);
}

#[test]
fn material_graph_constant_and_texture_inputs_traced() {
    let doc = sample();
    insta::assert_json_snapshot!("m_ground", material(&doc, M_GROUND));
    let pbr = material(&doc, M_GROUND).model.as_ref().unwrap();
    let base = pbr.base_color_texture.as_ref().unwrap();
    assert_eq!(base.transform.scale, [8.0, 8.0], "TextureCoordinate tiling");
    assert_eq!(pbr.metallic, 0.0);
}

fn roughness_channel(doc: &IxDocument) -> (ChannelSource, bool) {
    let pbr = material(doc, M_GROUND).model.as_ref().unwrap();
    let mr = pbr.metallic_roughness_texture.as_ref().unwrap();
    (mr.channels.swizzle[1], mr.channels.invert[1])
}

#[test]
fn material_graph_component_mask_selects_channel() {
    let doc = sample();
    assert_eq!(
        roughness_channel(&doc),
        (ChannelSource::G, true),
        "OneMinus of the green mask"
    );
    let dir = edited(|root| {
        edit_json(root, GROUND_JSON, |m| {
            let mask = &mut m["graph"]["expressions"][2]["properties"];
            mask["g"] = Value::from(false);
            mask["r"] = Value::from(true);
        })
    });
    assert_eq!(
        roughness_channel(&read(dir.path())),
        (ChannelSource::R, true)
    );
}

#[test]
fn material_graph_multiply_constant_becomes_factor() {
    let dir = edited(|root| {
        edit_json(root, GROUND_JSON, |m| {
            let exprs = m["graph"]["expressions"].as_array_mut().unwrap();
            exprs.push(json!({"class": "MaterialExpressionConstant", "id": "Half",
                "inputs": {}, "outputs": ["Output"], "properties": {"r": 0.5}}));
            exprs.push(json!({"class": "MaterialExpressionMultiply", "id": "Mul",
                "inputs": {"A": {"expression": "MaterialExpressionTextureSample_0", "output": 0},
                           "B": {"expression": "Half", "output": 0}},
                "outputs": ["Output"], "properties": {}}));
            m["graph"]["root"]["BaseColor"] = json!({"expression": "Mul", "output": 0});
        })
    });
    let doc = read(dir.path());
    let pbr = material(&doc, M_GROUND).model.as_ref().unwrap();
    assert_eq!(pbr.base_color, [0.5, 0.5, 0.5, 1.0]);
    assert!(pbr.base_color_texture.is_some());
    // A vector parameter multiplies the same way (M_Master's tint, through MI_Door).
    let door = material(&doc, "unreal:/Game/Materials/MI_Door.MI_Door");
    assert_eq!(
        door.model.as_ref().unwrap().base_color,
        [0.35, 0.2, 0.1, 1.0]
    );
}

#[test]
fn complex_material_uses_baked_textures_and_reports_approximated() {
    let doc = sample();
    let m = mesh_material(&doc, "Orb_1#glb");
    let baked = m.from_model.as_ref().expect("the GLB's baked material");
    assert_eq!(baked.asset.as_str(), "unreal:/Game/Meshes/SM_Orb.SM_Orb");
    assert_eq!(baked.sub_path, "material/M_Noise");
    assert!(
        entries(&doc, "baked")
            .iter()
            .any(|e| e.severity == Severity::Approximated && e.message.contains("M_Noise")),
        "{:#?}",
        doc.report.entries
    );
}

#[test]
fn unmappable_material_falls_back_needs_agent() {
    // The pillar's GLB has no baked material, so M_Noise there can only fall back.
    let dir = edited(|root| {
        edit_json(root, LEVEL_FILE, |level| {
            let p =
                &mut level_node(level, "Pillar_1")["components"][1]["Unknown"]["raw"]["properties"];
            p["override_materials"] = json!(["/Game/Materials/M_Noise.M_Noise"]);
            p["materials"] = json!(["/Game/Materials/M_Noise.M_Noise"]);
        })
    });
    let doc = read(dir.path());
    let m = mesh_material(&doc, "Pillar_1#glb");
    assert!(m.model.is_none() && m.from_model.is_none());
    let fallback = m.fallback.as_ref().expect("a fallback");
    assert!(
        fallback.reason.contains("MaterialExpressionNoise"),
        "{fallback:?}"
    );
    assert!(
        entries(&doc, "material_graph")
            .iter()
            .any(|e| e.severity == Severity::NeedsAgent),
        "{:#?}",
        doc.report.entries
    );
}

#[test]
fn ue_normal_map_green_inverted() {
    let doc = sample();
    let pbr = material(&doc, MI_CRATE).model.as_ref().unwrap();
    let normal = pbr.normal_texture.as_ref().unwrap();
    assert!(normal.texture.as_str().contains("T_Crate_N"));
    assert_eq!(normal.channels.invert, [false, true, false, false]);
    assert_eq!(
        normal.channels.swizzle,
        [
            ChannelSource::R,
            ChannelSource::G,
            ChannelSource::B,
            ChannelSource::A
        ]
    );
    // Colour textures are untouched.
    assert!(
        pbr.base_color_texture
            .as_ref()
            .unwrap()
            .channels
            .is_identity()
    );
}
