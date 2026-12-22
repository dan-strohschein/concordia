//! Materials lower to Substrate slabs (D2, ADR-0068); texture channel maps run through the
//! asset database's derived data (M5 5.1).

mod common;

use std::path::Path;

use common::*;
use concordia_assets::{AssetDb, AssetRef, ChannelMap, ChannelSource, Material, MaterialNode};
use concordia_interchange::lower::{PlannedContent, PlannedFile};
use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;
use proptest::prelude::*;

const DEST: &str = "imported";

fn with_texture(mut d: IxDocument) -> IxDocument {
    d.assets.push(IxAsset {
        id: id("img:normal"),
        path: "textures/normal_dx.png".into(),
        kind: IxAssetKind::Image,
        generate_lods: None,
        generate_uv1: None,
        sample_rate: None,
    });
    d.textures.push(IxTexture {
        id: id("tex:normal"),
        asset: id("img:normal"),
    });
    d
}

fn read_material(plan: &ImportPlan, path: &str) -> Material {
    concordia_assets::read_material(text(plan, path))
        .unwrap_or_else(|e| panic!("{path}: {e}\n{}", text(plan, path)))
}

fn planned<'p>(plan: &'p ImportPlan, path: &str) -> &'p PlannedFile {
    plan.files.iter().find(|f| f.path == path).unwrap()
}

#[test]
fn ix_material_lowers_to_substrate_slab() {
    let mut d = with_texture(doc());
    let mut model = pbr();
    model.normal_texture = Some(texture_ref("tex:normal"));
    model.emissive = [1.0, 0.5, 0.0];
    model.emissive_strength = 4.0;
    model.alpha_mode = IxAlphaMode::Mask { cutoff: 0.3 };
    model.double_sided = true;
    model.clearcoat = Some(IxClearcoat {
        factor: 0.5,
        roughness: 0.1,
    });
    d.materials.push(material("mat:steel", Some(model)));
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(&d, &plan);
    let m = read_material(&plan, "imported/materials/mat-steel.material.ron");
    m.validate().unwrap();
    assert_eq!(
        m.alpha_mode,
        concordia_assets::AlphaMode::Mask { cutoff: 0.3 }
    );
    assert_eq!(m.cull, concordia_assets::FaceCull::Disabled);
    let MaterialNode::Slab(base) = &m.nodes["base"] else {
        panic!("base is a slab: {m:?}")
    };
    assert_eq!(base.base_color, [0.5, 0.25, 0.125, 1.0]);
    assert_eq!(base.roughness, 0.75);
    assert_eq!(base.emissive, [1.0, 0.5, 0.0]);
    assert_eq!(base.emissive_strength, 4.0);
    let texture_id = planned(&plan, "imported/assets/textures/normal_dx.png")
        .asset
        .as_ref()
        .unwrap()
        .id;
    assert_eq!(
        base.normal_texture,
        Some(AssetRef::Asset {
            id: texture_id,
            sub: None
        })
    );
    // The clear coat is a coat slab layered over the base, covering half of it.
    let MaterialNode::Vertical { top, bottom } = &m.nodes[&m.root] else {
        panic!("the root layers a coat: {m:?}")
    };
    assert_eq!(bottom, "base");
    let MaterialNode::Coverage { coverage, .. } = &m.nodes[top] else {
        panic!("{m:?}")
    };
    assert_eq!(*coverage, 0.5);
    let material_id = planned(&plan, "imported/materials/mat-steel.material.ron")
        .asset
        .as_ref()
        .expect("materials are assets with sidecars")
        .id;
    let expected: concordia_core::id::AssetId = opts(DEST, Path::new("/src"))
        .namespace
        .derive("material", "mat:steel")
        .unwrap();
    assert_eq!(material_id, expected);
}

#[test]
fn pbr_channel_map_directx_normal_inverts_green() {
    let project = tempfile::tempdir().unwrap();
    let source = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(source.path().join("textures")).unwrap();
    std::fs::write(
        source.path().join("textures/normal_dx.png"),
        png([128, 200, 255, 255]),
    )
    .unwrap();
    let mut d = with_texture(doc());
    let mut model = pbr();
    let mut normal = texture_ref("tex:normal");
    normal.channels = ChannelMap {
        swizzle: ChannelMap::IDENTITY.swizzle,
        invert: [false, true, false, false],
    };
    model.normal_texture = Some(normal);
    d.materials.push(material("mat:dx", Some(model)));
    let plan = lower(&d, &opts(DEST, source.path())).unwrap();
    let file = planned(&plan, "imported/assets/textures/normal_dx.png");
    let PlannedContent::Copy(from) = &file.content else {
        panic!("{file:?}")
    };
    let settings = file.asset.as_ref().unwrap().settings.clone().unwrap();
    assert_eq!(settings["normal_map"], true);
    assert_eq!(
        settings["channels"]["invert"],
        serde_json::json!([false, true, false, false])
    );
    // The derived data: import the copy with those settings through the asset database.
    let dest = project
        .path()
        .join("imported/assets/textures/normal_dx.png");
    std::fs::create_dir_all(dest.parent().unwrap()).unwrap();
    std::fs::copy(from, &dest).unwrap();
    let mut sidecar = concordia_assets::Sidecar {
        id: file.asset.as_ref().unwrap().id,
        importer: "image".into(),
        importer_version: 1,
        settings,
        sub_assets: Default::default(),
        provenance: None,
    };
    sidecar
        .write(&concordia_assets::Sidecar::path_for(&dest))
        .unwrap();
    let mut db = AssetDb::new(project.path(), Box::new(concordia_core::id::SystemIdGen)).unwrap();
    let rel = Path::new("imported/assets/textures/normal_dx.png");
    let first = db.import(rel).unwrap();
    assert!(!first.cached);
    let texture = db
        .load_texture(&AssetRef::Asset {
            id: first.id,
            sub: None,
        })
        .unwrap();
    assert_eq!(
        &texture.mips[0][..4],
        &[128, 55, 255, 255],
        "green inverted"
    );
    // Cached by content hash: the same bytes and settings import from the DDC.
    let mut db = AssetDb::new(project.path(), Box::new(concordia_core::id::SystemIdGen)).unwrap();
    assert!(db.import(rel).unwrap().cached);
    sidecar.settings["channels"]["swizzle"][0] = serde_json::json!(ChannelSource::G);
    sidecar
        .write(&concordia_assets::Sidecar::path_for(&dest))
        .unwrap();
    assert!(
        !db.import(rel).unwrap().cached,
        "another channel map, another key"
    );
}

fn arb_pbr() -> impl Strategy<Value = IxPbr> {
    (
        proptest::array::uniform4(-1.0f32..2.0),
        -1.0f32..2.0,
        -1.0f32..2.0,
        -1.0f32..2.0,
        proptest::option::of((-1.0f32..2.0, -1.0f32..2.0)),
        prop_oneof![
            Just(IxAlphaMode::Opaque),
            Just(IxAlphaMode::Blend),
            (-1.0f32..2.0).prop_map(|cutoff| IxAlphaMode::Mask { cutoff })
        ],
        -1.0f32..2.0,
    )
        .prop_map(
            |(base_color, metallic, roughness, strength, coat, alpha_mode, transmission)| IxPbr {
                base_color,
                metallic,
                roughness,
                occlusion_strength: strength,
                normal_scale: strength * 20.0,
                emissive_strength: strength * -5.0,
                clearcoat: coat.map(|(factor, roughness)| IxClearcoat { factor, roughness }),
                alpha_mode,
                transmission,
                ..IxPbr::default()
            },
        )
}

proptest! {
    #[test]
    fn material_fallback_always_yields_valid_engine_material(
        nearest in arb_pbr(),
        missing_texture in any::<bool>(),
    ) {
        let mut d = doc();
        let mut nearest = nearest;
        if missing_texture {
            nearest.base_color_texture = Some(texture_ref("tex:nowhere"));
        }
        d.materials.push(IxMaterial {
            id: id("mat:toon"),
            name: "toon".into(),
            model: None,
            fallback: Some(IxFallback {
                reason: "custom shader toon.gdshader".into(),
                nearest,
                instance_parameters: Vec::new(),
            }),
            source_shader: "ShaderMaterial:toon.gdshader".into(),
            parent: None,
            from_model: None,
            slang: None,
            instance_parameters: Vec::new(),
        });
        d.materials.push(material("mat:empty", None));
        let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
        assert_no_silent_drop(&d, &plan);
        for path in ["imported/materials/toon.material.ron", "imported/materials/mat-empty.material.ron"] {
            let m = read_material(&plan, path);
            prop_assert!(m.validate().is_ok(), "{path}: {:?}", m.validate());
            // The engine's material importer loads it.
            let out = concordia_assets::Importer::import(
                &concordia_assets::MaterialImporter::new(),
                concordia_assets::ImportInput {
                    path: Path::new(path),
                    bytes: text(&plan, path).as_bytes(),
                    settings: &serde_json::Value::Null,
                    read_relative: &|_| Err(concordia_assets::AssetError::Io("none".into())),
                    sub_ids: &mut concordia_assets::SubIds::new(
                        planned(&plan, path).asset.as_ref().unwrap().id,
                        Default::default(),
                    ),
                    derived: &concordia_assets::NoDerivedCache,
                    jobs: concordia_assets::import_jobs().unwrap(),
                    dependencies: &Default::default(),
                },
            );
            prop_assert!(out.is_ok(), "{path}: {:?}", out.err());
        }
        let toon = plan.report.entries.iter().find(|e| e.source_ref.object == "mat:toon").unwrap();
        prop_assert_eq!(toon.severity, Severity::NeedsAgent);
        prop_assert!(toon.fallback_applied.is_some());
    }
}

#[test]
fn texture_usage_picks_color_space_and_one_image_used_twice_gets_two_copies() {
    let mut d = with_texture(doc());
    let mut model = pbr();
    model.base_color_texture = Some(texture_ref("tex:normal"));
    model.metallic_roughness_texture = Some(texture_ref("tex:normal"));
    d.materials.push(material("mat:both", Some(model)));
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    let copies: Vec<&PlannedFile> = plan
        .files
        .iter()
        .filter(|f| f.path.starts_with("imported/assets/textures/normal_dx"))
        .collect();
    assert_eq!(copies.len(), 2, "color and data decodes differ: {copies:?}");
    let settings = |f: &PlannedFile| f.asset.as_ref().unwrap().settings.clone().unwrap();
    // The first use (base color) keeps the plain path and decodes as sRGB color.
    let color = settings(planned(&plan, "imported/assets/textures/normal_dx.png"));
    assert_eq!(color["color_space"], "Srgb", "{color}");
    assert_eq!(color["normal_map"], false);
    let data = copies
        .iter()
        .find(|f| f.path != "imported/assets/textures/normal_dx.png")
        .unwrap();
    assert_eq!(settings(data)["color_space"], "Linear", "{:?}", data.path);
    let m = read_material(&plan, "imported/materials/mat-both.material.ron");
    let MaterialNode::Slab(base) = &m.nodes["base"] else {
        panic!("{m:?}")
    };
    assert_ne!(base.base_color_texture, base.metallic_roughness_texture);
}

#[test]
fn fallback_material_uses_its_nearest_inputs() {
    let mut nearest = pbr();
    nearest.base_color = [0.1, 0.2, 0.3, 1.0];
    nearest.roughness = 0.4;
    let mut d = doc();
    d.materials.push(IxMaterial {
        id: id("mat:toon"),
        name: "toon".into(),
        model: None,
        fallback: Some(IxFallback {
            reason: "custom shader".into(),
            nearest,
            instance_parameters: Vec::new(),
        }),
        source_shader: "ShaderMaterial".into(),
        parent: None,
        from_model: None,
        slang: None,
        instance_parameters: Vec::new(),
    });
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    let m = read_material(&plan, "imported/materials/toon.material.ron");
    let MaterialNode::Slab(base) = &m.nodes["base"] else {
        panic!("{m:?}")
    };
    assert_eq!(base.base_color, [0.1, 0.2, 0.3, 1.0]);
    assert_eq!(base.roughness, 0.4);
}

#[test]
fn transmission_is_reported_approximated() {
    let mut model = pbr();
    model.transmission = 0.5;
    let mut d = doc();
    d.materials.push(material("mat:glass", Some(model)));
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    let entry = plan
        .report
        .entries
        .iter()
        .find(|e| e.feature == "transmission")
        .expect("transmission is reported");
    assert_eq!(entry.severity, Severity::Approximated);
    assert_eq!(entry.source_ref.object, "mat:glass");
    let opaque = lower(
        &{
            let mut d = doc();
            d.materials.push(material("mat:steel", Some(pbr())));
            d
        },
        &opts(DEST, Path::new("/src")),
    )
    .unwrap();
    assert!(
        !opaque
            .report
            .entries
            .iter()
            .any(|e| e.feature == "transmission")
    );
}

/// A texture slot's UV set and transform reach the material's slot (M5 5.0): no report for sets
/// 0 and 1; a set past 1 falls back to set 0, reported approximated.
#[test]
fn texture_slot_uv_sets_and_transforms_are_written_to_the_slab() {
    use concordia_assets::{TextureUv, UvSet};
    let mut d = with_texture(doc());
    let mut model = pbr();
    let mut normal = texture_ref("tex:normal");
    normal.uv_set = 1;
    normal.transform = IxUvTransform {
        offset: [0.25, 0.5],
        rotation: 0.3,
        scale: [2.0, 4.0],
    };
    model.normal_texture = Some(normal);
    let mut occlusion = texture_ref("tex:normal");
    occlusion.uv_set = 2;
    occlusion.transform = IxUvTransform {
        offset: [0.5, 0.0],
        rotation: 0.0,
        scale: [3.0, 3.0],
    };
    model.occlusion_texture = Some(occlusion);
    let mut emissive = texture_ref("tex:normal");
    emissive.transform = IxUvTransform {
        offset: [f32::NAN, 0.0],
        rotation: 0.2,
        scale: [2.0, 2.0],
    };
    model.emissive_texture = Some(emissive);
    model.base_color_texture = Some(texture_ref("tex:normal"));
    d.materials.push(material("mat:uv", Some(model)));
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(&d, &plan);
    let m = read_material(&plan, "imported/materials/mat-uv.material.ron");
    m.validate().unwrap();
    let MaterialNode::Slab(base) = &m.nodes["base"] else {
        panic!("base is a slab: {m:?}")
    };
    assert_eq!(
        base.normal_uv,
        TextureUv {
            set: UvSet::Uv1,
            offset: [0.25, 0.5],
            rotation: 0.3,
            scale: [2.0, 4.0],
            filter: Default::default(),
        }
    );
    assert_eq!(base.base_color_uv, TextureUv::default());
    assert_eq!(
        base.occlusion_uv,
        TextureUv {
            set: UvSet::Uv0,
            offset: [0.5, 0.0],
            scale: [3.0, 3.0],
            ..TextureUv::default()
        },
        "set 2 falls back to set 0 and keeps its transform"
    );
    assert_eq!(
        base.emissive_uv,
        TextureUv::default(),
        "a non-finite transform falls back to the identity"
    );
    let transform_entries: Vec<_> = plan
        .report
        .entries
        .iter()
        .filter(|e| e.feature == "uv_transform")
        .collect();
    assert_eq!(transform_entries.len(), 1, "{:?}", plan.report.entries);
    assert_eq!(transform_entries[0].severity, Severity::Approximated);
    assert_eq!(transform_entries[0].source_ref.object, "mat:uv");
    let uv_entries: Vec<_> = plan
        .report
        .entries
        .iter()
        .filter(|e| e.feature == "uv_set")
        .collect();
    assert_eq!(uv_entries.len(), 1, "{:?}", plan.report.entries);
    assert_eq!(uv_entries[0].severity, Severity::Approximated);
    assert_eq!(uv_entries[0].source_ref.object, "mat:uv");
    assert!(
        !plan
            .report
            .entries
            .iter()
            .any(|e| e.feature == "uv_set_transform"),
        "transforms are applied, not reported"
    );
}

/// Since 1.9 (M21 21.12): the new alpha modes and render state lower onto the material; `cull`
/// overrides `double_sided` when given.
#[test]
fn render_state_lowers_onto_the_material() {
    let mut d = doc();
    let mut glow = pbr();
    glow.alpha_mode = IxAlphaMode::Additive;
    glow.double_sided = true;
    glow.cull = Some(concordia_assets::FaceCull::Front);
    glow.depth_test = false;
    glow.depth_write = concordia_assets::DepthWrite::On;
    d.materials.push(material("mat:glow", Some(glow)));
    let mut veil = pbr();
    veil.alpha_mode = IxAlphaMode::Premultiplied;
    d.materials.push(material("mat:veil", Some(veil)));
    let mut shade = pbr();
    shade.alpha_mode = IxAlphaMode::Modulate;
    d.materials.push(material("mat:shade", Some(shade)));
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(&d, &plan);
    let m = read_material(&plan, "imported/materials/mat-glow.material.ron");
    assert_eq!(m.alpha_mode, concordia_assets::AlphaMode::Additive);
    assert_eq!(m.cull, concordia_assets::FaceCull::Front);
    assert!(!m.depth_test);
    assert_eq!(m.depth_write, concordia_assets::DepthWrite::On);
    let v = read_material(&plan, "imported/materials/mat-veil.material.ron");
    assert_eq!(v.alpha_mode, concordia_assets::AlphaMode::Premultiplied);
    let s = read_material(&plan, "imported/materials/mat-shade.material.ron");
    assert_eq!(s.alpha_mode, concordia_assets::AlphaMode::Modulate);
    assert_eq!(v.cull, concordia_assets::FaceCull::Back);
    assert!(v.depth_test);
}

/// M21 21.85 (1.58): ambient off lowers onto the material; Lambert diffuse makes the base slab
/// custom-lit by Lambert and its own GGX; with a sheen it keeps the standard diffuse, reported.
/// The defaults stay out of documents.
#[test]
fn ambient_and_lambert_diffuse_lower_onto_the_material() {
    let mut d = doc();
    let mut flat = pbr();
    flat.ambient = false;
    flat.diffuse = IxDiffuse::Lambert;
    d.materials.push(material("mat:flat", Some(flat)));
    let mut fuzzy = pbr();
    fuzzy.diffuse = IxDiffuse::Lambert;
    fuzzy.sheen = Some(IxSheen {
        color: [0.5; 3],
        roughness: 0.5,
        texture: None,
    });
    d.materials.push(material("mat:fuzzy", Some(fuzzy)));
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(&d, &plan);
    let m = read_material(&plan, "imported/materials/mat-flat.material.ron");
    assert!(!m.ambient);
    let MaterialNode::Slab(base) = &m.nodes["base"] else {
        panic!("base is a slab: {m:?}")
    };
    assert_eq!(base.light, Some(concordia_assets::LightModel::default()));
    let f = read_material(&plan, "imported/materials/mat-fuzzy.material.ron");
    assert!(f.ambient);
    let MaterialNode::Slab(base) = &f.nodes["base"] else {
        panic!("base is a slab: {f:?}")
    };
    assert!(base.light.is_none() && base.fuzz.is_some());
    let entry = plan
        .report
        .entries
        .iter()
        .find(|e| e.feature == "diffuse")
        .expect("Lambert under a sheen is reported");
    assert_eq!(entry.severity, Severity::Approximated);
    assert_eq!(entry.source_ref.object, "mat:fuzzy");
    let json = serde_json::to_string(&pbr()).unwrap();
    assert!(
        !json.contains("ambient") && !json.contains("diffuse"),
        "{json}"
    );
}

/// Documents written before 1.9 read with the default render state, and a default one writes
/// none of the new fields.
#[test]
fn render_state_defaults_stay_out_of_documents() {
    let json = serde_json::to_string(&pbr()).unwrap();
    for field in ["\"cull\"", "depth_test", "depth_write"] {
        assert!(!json.contains(field), "{field} in {json}");
    }
    let read: IxPbr = serde_json::from_str(&json).unwrap();
    assert!(read.depth_test && read.cull.is_none());
}

/// Translated Slang on `material_id` for `shader`, tinted `tint`, its `albedo` the texture.
fn slang_material(material_id: &str, shader: &str, tint: [f32; 4]) -> IxMaterial {
    use concordia_material_graph::{ParamValue, ShaderGraph, StandIn};
    let graph: ShaderGraph = serde_json::from_value(serde_json::json!({
        "nodes": {"tint": {"op": "param.color"}},
        "drives": {"base.base_color": {"Link": ["tint", "out"]}},
    }))
    .unwrap();
    IxMaterial {
        slang: Some(IxSlang {
            shader: id(shader),
            name: "glow".into(),
            code: "/* concordia:material */\n// code\n".into(),
            graph,
            stand_in: StandIn::Matches { tolerance: 0.02 },
            parameters: [("tint".to_owned(), ParamValue::Color(tint))].into(),
            textures: [(
                "albedo".to_owned(),
                IxParamTexture {
                    texture: texture_ref("tex:normal"),
                    usage: IxTextureUsage::Normal,
                },
            )]
            .into(),
            ui: false,
            post_process: false,
            after_tonemapping: false,
            max_world_position_offset: None,
        }),
        ..material(material_id, Some(pbr()))
    }
}

#[test]
fn slang_materials_share_one_file_per_shader_and_keep_their_values() {
    let mut d = with_texture(doc());
    d.materials
        .push(slang_material("mat:a", "shader:glow", [1.0, 0.0, 0.0, 1.0]));
    d.materials
        .push(slang_material("mat:b", "shader:glow", [0.0, 1.0, 0.0, 1.0]));
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(&d, &plan);
    let slang: Vec<&PlannedFile> = plan
        .files
        .iter()
        .filter(|f| f.path.ends_with(".slang"))
        .collect();
    assert_eq!(slang.len(), 1, "one file per shader: {slang:?}");
    assert_eq!(slang[0].path, "imported/materials/glow.slang");
    assert!(slang[0].asset.is_none(), "the material importer reads it");
    assert_eq!(
        slang[0].content,
        PlannedContent::Text("/* concordia:material */\n// code\n".into())
    );
    for (name, tint) in [
        ("mat-a", [1.0, 0.0, 0.0, 1.0]),
        ("mat-b", [0.0, 1.0, 0.0, 1.0]),
    ] {
        let m = read_material(&plan, &format!("imported/materials/{name}.material.ron"));
        let s = m.slang.as_ref().expect("a Slang material");
        assert_eq!(s.file, "glow.slang");
        assert_eq!(
            s.parameters["tint"],
            concordia_material_graph::ParamValue::Color(tint)
        );
        let concordia_material_graph::ParamValue::Texture(t) = &s.parameters["albedo"] else {
            panic!("{s:?}")
        };
        assert!(t.starts_with("asset:"), "{t}");
        assert!(
            m.shader
                .as_ref()
                .unwrap()
                .drives
                .contains_key("base.base_color")
        );
        assert!(matches!(m.nodes[BASE_SLAB], MaterialNode::Slab(_)));
    }
    // The normal-map usage decodes the image linearly as a normal map.
    let normal = plan
        .files
        .iter()
        .filter(|f| f.path.starts_with("imported/assets/textures/normal_dx"))
        .map(|f| f.asset.as_ref().unwrap().settings.clone().unwrap())
        .find(|s| s["normal_map"] == true);
    assert!(normal.is_some(), "the texture is decoded as a normal map");
}

/// A translated `light()` (M21 21.16): Slang driving `light.diffuse` makes the base slab lit by
/// the light function, its undriven specular dark; Slang without one leaves the slab as it was.
#[test]
fn a_slang_light_function_makes_the_slab_custom_lit() {
    use concordia_assets::{LightDiffuse, LightSpecular};
    let mut lit = slang_material("mat:lit", "shader:toon", [1.0; 4]);
    let slang = lit.slang.as_mut().unwrap();
    slang.name = "toon".into();
    slang.graph = serde_json::from_value(serde_json::json!({
        "nodes": {"c": {"op": "light.color"}},
        "drives": {"light.diffuse": {"Link": ["c", "out"]}},
    }))
    .unwrap();
    let mut d = with_texture(doc());
    d.materials.push(lit);
    d.materials
        .push(slang_material("mat:plain", "shader:glow", [1.0; 4]));
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(&d, &plan);
    let slab = |name: &str| {
        let m = read_material(&plan, &format!("imported/materials/{name}.material.ron"));
        let MaterialNode::Slab(s) = &m.nodes[BASE_SLAB] else {
            panic!("{m:?}")
        };
        s.clone()
    };
    let model = slab("mat-lit").light.expect("custom-lit");
    assert_eq!(model.diffuse, LightDiffuse::Function);
    assert_eq!(model.specular, LightSpecular::None);
    assert!(slab("mat-plain").light.is_none());
}

/// 1.59 (M21 21.86): a screen-reading UI shader marked `after_tonemapping` lowers to a
/// post-process material running after tone mapping (Unreal's After Tonemapping); unmarked, it
/// keeps the default, before tone mapping.
#[test]
fn an_after_tonemapping_post_process_shader_keeps_its_location() {
    use concordia_assets::{BlendableLocation, MaterialDomain};
    let mut d = with_texture(doc());
    for (name, after) in [("mat:after", true), ("mat:before", false)] {
        let mut m = slang_material(name, "shader:glow", [1.0; 4]);
        let slang = m.slang.as_mut().unwrap();
        (slang.ui, slang.post_process, slang.after_tonemapping) = (true, true, after);
        d.materials.push(m);
    }
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    for (name, want) in [
        ("mat-after", BlendableLocation::AfterTonemapping),
        ("mat-before", BlendableLocation::BeforeTonemapping),
    ] {
        let m = read_material(&plan, &format!("imported/materials/{name}.material.ron"));
        assert_eq!(m.domain, MaterialDomain::PostProcess, "{name}");
        assert_eq!(m.blendable_location, want, "{name}");
    }
}

/// A per-instance base colour `albedo_color` defaulting to `default`.
fn albedo(default: [f32; 4]) -> IxInstanceParameter {
    IxInstanceParameter {
        name: "albedo_color".into(),
        default: concordia_assets::ParamValue::Color(default),
        drives: Some(IxPbrInput::BaseColor),
    }
}

/// 1.20: a PBR material's own per-instance parameters drive its slab like a fallback's do; on
/// translated Slang (which declares its own) they are reported and left out.
#[test]
fn materials_declare_their_own_per_instance_parameters() {
    let mut d = with_texture(doc());
    let mut plain = material("mat:plain", Some(pbr()));
    plain.instance_parameters.push(albedo([0.0, 1.0, 0.0, 1.0]));
    d.materials.push(plain);
    let mut slang = slang_material("mat:glow", "shader:glow", [1.0; 4]);
    slang.instance_parameters.push(albedo([1.0; 4]));
    d.materials.push(slang);
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(&d, &plan);
    let m = read_material(&plan, "imported/materials/mat-plain.material.ron");
    let program = m.shader_program().unwrap().expect("a shader graph");
    let declared = program.instance_param("albedo_color").expect("declared");
    assert_eq!(
        (declared.width, declared.default),
        (4, [0.0, 1.0, 0.0, 1.0])
    );
    assert!(
        m.shader
            .as_ref()
            .unwrap()
            .drives
            .contains_key("base.base_color")
    );
    let glow = read_material(&plan, "imported/materials/mat-glow.material.ron");
    assert!(
        glow.shader_program()
            .unwrap()
            .is_none_or(|p| p.instance_param("albedo_color").is_none()),
        "Slang keeps its own declarations"
    );
    let dropped = plan
        .report
        .entries
        .iter()
        .find(|e| e.feature == "instance_parameter" && e.severity == Severity::Dropped)
        .expect("the Slang material's parameter is reported");
    assert!(dropped.message.contains("translated Slang"), "{dropped:?}");
}
