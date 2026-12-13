//! Decal materials from scripts (M21 21.45, ADR-0480): `builtin:material/decal_textured` is a
//! white Decal-domain slab, and every plain decal material takes Godot `Decal`'s texture names
//! (`texture_albedo`, `texture_normal`, `texture_orm`, `texture_emission`) and `albedo` as
//! named parameters, so a script instances it and sets textures (Unreal's decal material and
//! `CreateDynamicMaterialInstance`).

use std::collections::BTreeMap;

use concordia_assets::{
    AssetRef, Builtin, BuiltinAsset, DECAL_TEXTURES, Material, MaterialInstance, MaterialNode,
    Slab, TextureData, TextureFormat, TransientAssets,
};
use concordia_command::{Actor, PlayStamp};
use concordia_material_graph::ParamValue;
use serde_json::json;

fn stamp() -> PlayStamp {
    let actor: Actor = "agent:test".parse().unwrap();
    PlayStamp {
        seq: 0,
        tick: 0,
        actor,
    }
}

fn builtin(name: &str) -> Material {
    let r: AssetRef = format!("builtin:material/{name}").parse().unwrap();
    match Builtin::of(&r) {
        Some(BuiltinAsset::Material(m)) => m,
        other => panic!("{r}: {other:?}"),
    }
}

fn slab(m: &Material) -> Slab {
    match &m.nodes[&m.root] {
        MaterialNode::Slab(s) => s.clone(),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_textured_decal_builtin_is_white_and_takes_godots_texture_names() {
    let m = builtin("decal_textured");
    assert!(m.is_decal());
    let s = slab(&m);
    assert_eq!(s.base_color, [1.0; 4], "the texture shows as is");
    assert_eq!(s.emissive, [0.0; 3], "no emission without a texture");
    let names: Vec<String> = m.parameters().into_keys().collect();
    let mut want: Vec<String> = DECAL_TEXTURES.iter().map(|n| (*n).to_owned()).collect();
    want.push("albedo".into());
    want.sort();
    assert_eq!(names, want);
    assert_eq!(
        m.parameters()["texture_albedo"],
        ParamValue::Texture(String::new())
    );
    // The dark default decal takes them too.
    assert!(builtin("decal").parameters().contains_key("texture_orm"));
    // A surface material doesn't.
    assert!(
        !builtin("default")
            .parameters()
            .contains_key("texture_albedo")
    );
}

#[test]
fn decal_parameters_set_the_slabs_texture_slots() {
    let mut m = builtin("decal_textured");
    m.set_parameter("texture_albedo", &json!("builtin:texture/white"))
        .unwrap();
    m.set_parameter("texture_normal", &json!("builtin:texture/normal_flat"))
        .unwrap();
    m.set_parameter("texture_orm", &json!("builtin:texture/black"))
        .unwrap();
    m.set_parameter("texture_emission", &json!("builtin:texture/white"))
        .unwrap();
    m.set_parameter("albedo", &json!([0.5, 0.25, 1.0])).unwrap();
    let s = slab(&m);
    let r = |t: &str| Some(t.parse::<AssetRef>().unwrap());
    assert_eq!(s.base_color_texture, r("builtin:texture/white"));
    assert_eq!(s.normal_texture, r("builtin:texture/normal_flat"));
    assert_eq!(s.metallic_roughness_texture, r("builtin:texture/black"));
    assert_eq!(s.occlusion_texture, r("builtin:texture/black"));
    assert_eq!(s.emissive_texture, r("builtin:texture/white"));
    assert_eq!(
        s.emissive, [1.0; 3],
        "Godot's decal emission is the texture"
    );
    assert_eq!(s.base_color, [0.5, 0.25, 1.0, 1.0]);
    m.validate().unwrap();

    m.set_parameter("texture_albedo", &json!("")).unwrap();
    assert_eq!(
        slab(&m).base_color_texture,
        None,
        "an empty reference clears"
    );
    assert!(m.set_parameter("texture_albedo", &json!(1.0)).is_err());
    assert!(m.set_parameter("texture_normal", &json!("nope")).is_err());
    let unknown = m.set_parameter("texture_bump", &json!("")).unwrap_err();
    assert!(unknown.contains("texture_albedo"), "{unknown}");
}

#[test]
fn a_script_instances_the_decal_material_with_a_transient_texture() {
    let mut assets = TransientAssets::default();
    let texture = TextureData {
        width: 1,
        height: 1,
        format: TextureFormat::Rgba8Srgb,
        mips: vec![vec![255, 0, 0, 128]],
    };
    let texture = assets.create_texture(texture, &stamp()).unwrap();
    let instance = MaterialInstance {
        parent: "builtin:material/decal_textured".parse().unwrap(),
        parameters: BTreeMap::from([("texture_albedo".to_owned(), json!(texture.to_string()))]),
    };
    let id = assets
        .create_material(instance, &mut Builtin, &stamp())
        .unwrap();
    let m = assets.material_of(id).unwrap();
    assert!(m.is_decal(), "an instance keeps its parent's domain");
    assert_eq!(slab(m).base_color_texture, Some(texture.into()));

    let changes = BTreeMap::from([("texture_emission".to_owned(), json!(texture.to_string()))]);
    assets.update_material(id, &changes, &mut Builtin).unwrap();
    let s = slab(assets.material_of(id).unwrap());
    assert_eq!(s.emissive_texture, Some(texture.into()));
    assert_eq!(s.base_color_texture, Some(texture.into()), "kept");
}
