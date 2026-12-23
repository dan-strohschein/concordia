//! Materials (M5 5.4b): `StandardMaterial3D` and `ORMMaterial3D` become Substrate slabs,
//! `ShaderMaterial` a stand-in naming its shader, and model `.import` params become settings.

use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;

use crate::support::*;

const SCENE: &str = r#"[gd_scene format=3]

[ext_resource type="PackedScene" path="res://models/crate.glb" id="1_crate"]
[ext_resource type="Material" path="res://materials/painted.tres" id="2_painted"]
[ext_resource type="Material" path="res://materials/toon.tres" id="3_toon"]
[ext_resource type="Texture2D" path="res://textures/grain.png" id="4_grain"]

[sub_resource type="ORMMaterial3D" id="ORM_moss"]
resource_name = "moss"
albedo_color = Color(0.5, 0.5, 0.5, 1)
orm_texture = ExtResource("4_grain")
uv1_scale = Vector3(0.5, 0.5, 0.5)
uv1_offset = Vector3(0.25, 0, 0)
uv1_triplanar = true
uv1_world_triplanar = true
uv2_triplanar = true

[node name="Level" type="Node3D"]

[node name="Painted" parent="." instance=ExtResource("1_crate")]

[node name="mesh" parent="Painted" index="0"]
surface_material_override/0 = ExtResource("2_painted")

[node name="Toon" parent="." instance=ExtResource("1_crate")]

[node name="mesh" parent="Toon" index="0"]
surface_material_override/0 = ExtResource("3_toon")

[node name="Moss" parent="." instance=ExtResource("1_crate")]

[node name="mesh" parent="Moss" index="0"]
material_override = SubResource("ORM_moss")
"#;

const PAINTED: &str = r#"[gd_resource type="StandardMaterial3D" format=3]

[ext_resource type="Texture2D" path="res://textures/grain.png" id="1_grain"]
[ext_resource type="Texture2D" path="res://textures/bumps.png" id="2_bumps"]
[ext_resource type="Texture2D" path="res://textures/glow.png" id="3_glow"]

[resource]
resource_name = "painted"
transparency = 2
alpha_scissor_threshold = 0.3
cull_mode = 2
albedo_color = Color(1, 0.5, 0.25, 0.8)
albedo_texture = ExtResource("1_grain")
metallic = 0.4
metallic_texture = ExtResource("1_grain")
metallic_texture_channel = 2
roughness = 0.6
roughness_texture = ExtResource("1_grain")
roughness_texture_channel = 1
normal_enabled = true
normal_scale = 0.5
normal_texture = ExtResource("2_bumps")
emission_enabled = true
emission = Color(1, 1, 1, 1)
emission_energy_multiplier = 2.0
emission_texture = ExtResource("3_glow")
emission_on_uv2 = true
ao_enabled = true
ao_texture = ExtResource("1_grain")
ao_texture_channel = 0
uv1_scale = Vector3(2, 3, 1)
uv1_offset = Vector3(0.5, 0.25, 0)
uv2_scale = Vector3(4, 4, 1)
rim_enabled = true
"#;

const TOON: &str = r#"[gd_resource type="ShaderMaterial" format=3]

[ext_resource type="Shader" path="res://shaders/toon.gdshader" id="1_toon"]
[ext_resource type="Texture2D" path="res://textures/grain.png" id="2_grain"]

[resource]
shader = ExtResource("1_toon")
shader_parameter/base_color = Color(1, 0, 0, 1)
shader_parameter/albedo_texture = ExtResource("2_grain")
shader_parameter/roughness = 0.3
shader_parameter/bands = 3
"#;

/// A 1×1 PNG.
fn png() -> Vec<u8> {
    let mut out = Vec::new();
    image::RgbaImage::from_pixel(1, 1, image::Rgba([200, 100, 50, 255]))
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

fn project() -> Project {
    let p = Project::new();
    p.cube_glb("models/crate.glb");
    for t in ["grain", "bumps", "glow"] {
        p.bytes(&format!("textures/{t}.png"), &png());
    }
    p.write("materials/painted.tres", PAINTED);
    p.write("materials/toon.tres", TOON);
    p.write(
        "shaders/toon.gdshader",
        "shader_type spatial;\nuniform vec4 base_color : source_color;\n\
         void fragment() {\n  ALBEDO = no_such_function(base_color.rgb);\n}\n",
    );
    p.write("scenes/level.tscn", SCENE);
    p
}

fn material<'d>(doc: &'d IxDocument, id: &str) -> &'d IxMaterial {
    doc.materials
        .iter()
        .find(|m| m.id.as_str() == id)
        .unwrap_or_else(|| {
            let ids: Vec<&str> = doc.materials.iter().map(|m| m.id.as_str()).collect();
            panic!("no material {id}: {ids:?}")
        })
}

fn texture_path<'d>(doc: &'d IxDocument, r: &Option<IxTextureRef>) -> &'d str {
    let r = r.as_ref().expect("a texture");
    let t = doc.textures.iter().find(|t| t.id == r.texture).unwrap();
    &doc.assets.iter().find(|a| a.id == t.asset).unwrap().path
}

#[test]
fn standard_material_maps_to_substrate() {
    let p = project();
    let doc = p.read();
    let m = material(&doc, "godot:res://materials/painted.tres");
    assert_eq!(m.name, "painted");
    assert_eq!(m.source_shader, "StandardMaterial3D");
    let pbr = m.model.as_ref().expect("PBR inputs");
    let linear_half = srgb(0.5);
    assert!(
        (pbr.base_color[1] - linear_half).abs() < 1e-4,
        "{:?}",
        pbr.base_color
    );
    assert!((pbr.base_color[3] - 0.8).abs() < 1e-6, "alpha stays linear");
    assert_eq!(pbr.alpha_mode, IxAlphaMode::Mask { cutoff: 0.3 });
    assert!(pbr.double_sided);
    assert_eq!((pbr.metallic, pbr.roughness), (0.4, 0.6));
    assert_eq!(
        texture_path(&doc, &pbr.base_color_texture),
        "textures/grain.png"
    );
    let mr = pbr.metallic_roughness_texture.as_ref().unwrap();
    use concordia_assets::ChannelSource as C;
    assert_eq!(mr.channels.swizzle[2], C::B, "metal from blue");
    assert_eq!(mr.channels.swizzle[1], C::G, "roughness from green");
    assert_eq!(pbr.normal_scale, 0.5);
    assert_eq!(
        texture_path(&doc, &pbr.normal_texture),
        "textures/bumps.png"
    );
    assert_eq!(pbr.emissive, [1.0; 3]);
    assert_eq!(pbr.emissive_strength, 2.0);
    assert_eq!(pbr.emissive_texture.as_ref().unwrap().uv_set, 1);
    assert_eq!(
        pbr.emissive_texture.as_ref().unwrap().transform.scale,
        [4.0, 4.0]
    );
    assert_eq!(
        texture_path(&doc, &pbr.occlusion_texture),
        "textures/grain.png"
    );
    let uv1 = pbr.base_color_texture.as_ref().unwrap().transform;
    assert_eq!((uv1.offset, uv1.scale), ([0.5, 0.25], [2.0, 3.0]));
    assert!(pbr.triplanar.is_none());
    assert!(
        entries(&doc.report.entries, m.id.as_str())
            .iter()
            .any(|e| e.source_ref.property_path == "rim" && e.severity == Severity::Info),
        "rim fitted to Godot's measured curve (M21 21.103)"
    );
    assert!(pbr.rim.is_some(), "rim lighting is a rim term (M21 21.85)");

    let moss = material(&doc, "godot:res://scenes/level.tscn::ORM_moss");
    assert_eq!(moss.source_shader, "ORMMaterial3D");
    let orm = moss.model.as_ref().unwrap();
    assert_eq!(
        texture_path(&doc, &orm.metallic_roughness_texture),
        "textures/grain.png"
    );
    assert_eq!(
        texture_path(&doc, &orm.occlusion_texture),
        "textures/grain.png"
    );
    let tri = orm.triplanar.expect("triplanar");
    assert_eq!(
        (tri.world_space, tri.scale, tri.sharpness),
        (true, [0.5; 3], 1.0),
        "BaseMaterial3D's uv1_triplanar_sharpness defaults to 1"
    );
    let projected = orm.metallic_roughness_texture.as_ref().unwrap().transform;
    assert_eq!(
        (projected.offset, projected.scale),
        ([0.25, 0.0], [1.0, 1.0]),
        "the scale is the projection's; the offset still shifts it"
    );
    assert!(
        entries(&doc.report.entries, moss.id.as_str())
            .iter()
            .any(|e| e.source_ref.property_path == "uv2_triplanar"
                && e.severity == Severity::Approximated)
    );

    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let slab = plan
        .files
        .iter()
        .find(|f| f.path.ends_with("painted.material.ron"))
        .unwrap_or_else(|| {
            let paths: Vec<&str> = plan.files.iter().map(|f| f.path.as_str()).collect();
            panic!("no slab: {paths:?}")
        });
    let concordia_interchange::lower::PlannedContent::Text(text) = &slab.content else {
        panic!("text")
    };
    insta::assert_snapshot!("painted_slab", text);
    let uv = |name: &str| {
        plan.report
            .entries
            .iter()
            .any(|e| e.feature == name && e.source_ref.object.contains("painted"))
    };
    assert!(
        !uv("triplanar") && !uv("uv_set") && !uv("uv_transform"),
        "5.0 carries them"
    );
    let moss = plan
        .files
        .iter()
        .find(|f| f.path.ends_with("moss.material.ron"))
        .expect("the moss slab");
    let concordia_interchange::lower::PlannedContent::Text(moss) = &moss.content else {
        panic!("text")
    };
    let moss = concordia_assets::read_material(moss).unwrap();
    let concordia_assets::MaterialNode::Slab(slab) = &moss.nodes["base"] else {
        panic!("a slab")
    };
    let projection = slab.triplanar.expect("projected");
    assert_eq!(projection.space, concordia_assets::ProjectionSpace::World);
    assert_eq!((projection.scale, projection.sharpness), (0.5, 1.0));
}

#[test]
fn shader_material_becomes_stand_in_needs_agent() {
    let p = project();
    let doc = p.read();
    let m = material(&doc, "godot:res://materials/toon.tres");
    assert!(m.model.is_none());
    assert_eq!(
        m.source_shader,
        "ShaderMaterial:res://shaders/toon.gdshader"
    );
    let fallback = m.fallback.as_ref().expect("a stand-in");
    assert!(
        fallback.reason.contains("res://shaders/toon.gdshader"),
        "{}",
        fallback.reason
    );
    assert!(
        fallback.reason.contains("bands"),
        "unguessed uniforms are named: {}",
        fallback.reason
    );
    assert!(
        fallback.reason.contains("not translated: line 4"),
        "the translation's refusal is named: {}",
        fallback.reason
    );
    assert_eq!(fallback.nearest.base_color, [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(fallback.nearest.roughness, 0.3);
    assert_eq!(
        texture_path(&doc, &fallback.nearest.base_color_texture),
        "textures/grain.png"
    );
    let plan = p.lower(&doc);
    let needs = plan
        .report
        .entries
        .iter()
        .find(|e| e.source_ref.object == m.id.as_str() && e.severity == Severity::NeedsAgent)
        .expect("NeedsAgent");
    assert!(needs.message.contains("toon.gdshader"), "{}", needs.message);
    let refusal = doc
        .report
        .entries
        .iter()
        .find(|e| e.feature == "shader_translation")
        .expect("the refusal is reported once per shader");
    assert_eq!(refusal.source_ref.property_path, "line 4");
    assert!(refusal.agent_hint.is_some());
}

const GLOW_SHADER: &str = r#"[gd_resource type="ShaderMaterial" format=3]

[ext_resource type="Shader" path="res://shaders/glow.gdshader" id="1_glow"]
[ext_resource type="Texture2D" path="res://textures/grain.png" id="2_grain"]

[resource]
shader = ExtResource("1_glow")
shader_parameter/tint = Color(1, 0, 0, 1)
shader_parameter/mask = ExtResource("2_grain")
shader_parameter/strength = 2
"#;

/// A `ShaderMaterial` whose shader translates (M21 21.14b): a Slang material on the PBR slab,
/// its render modes applied, its values and textures carried, its shader translated once.
#[test]
fn shader_material_becomes_a_slang_material() {
    let p = project();
    p.write("materials/glow_shader.tres", GLOW_SHADER);
    p.write("materials/glow_again.tres", GLOW_SHADER);
    p.write(
        "shaders/glow.gdshader",
        "shader_type spatial;\nrender_mode unshaded, blend_add, cull_disabled, specular_toon;\n\
         uniform vec3 tint : source_color = vec3(1.0);\nuniform sampler2D mask : hint_default_white;\n\
         uniform float strength = 1.0;\ninstance uniform float glow = 1.0;\n\
         void fragment() {\n  ALBEDO = tint * texture(mask, UV).r * strength * glow;\n}\n",
    );
    let doc = p.read();
    let m = material(&doc, "godot:res://materials/glow_shader.tres");
    assert!(m.fallback.is_none());
    let pbr = m.model.as_ref().expect("the slab the Slang drives");
    assert_eq!(pbr.alpha_mode, IxAlphaMode::Additive);
    assert!(pbr.unlit && pbr.double_sided);
    let slang = m.slang.as_ref().expect("translated");
    assert_eq!(slang.name, "glow");
    assert!(slang.code.contains("void material_pixel"), "{}", slang.code);
    assert_eq!(
        slang.parameters["tint"],
        concordia_material_graph::ParamValue::Color([1.0, 0.0, 0.0, 1.0])
    );
    assert_eq!(
        slang.parameters["strength"],
        concordia_material_graph::ParamValue::Float(2.0)
    );
    assert_eq!(
        texture_path(&doc, &Some(slang.textures["mask"].texture.clone())),
        "textures/grain.png"
    );
    // The instance uniform is a per-instance parameter of the stand-in, not a material's.
    assert_eq!(slang.graph.nodes["glow"].op, "instance.float");
    assert!(!slang.parameters.contains_key("glow"));
    assert!(
        !doc.report
            .entries
            .iter()
            .any(|e| e.feature == "instance_uniform"),
        "{:#?}",
        doc.report.entries
    );
    // A lighting render mode the slab can't keep is approximated.
    assert!(
        entries(&doc.report.entries, m.id.as_str())
            .iter()
            .any(|e| e.feature == "render_mode"
                && e.message.contains("specular_toon")
                && e.severity == Severity::Approximated),
        "specular_toon is reported"
    );
    // Lowered: one .slang for both materials.
    let plan = p.lower(&doc);
    let files: Vec<&str> = plan
        .files
        .iter()
        .map(|f| f.path.as_str())
        .filter(|p| p.ends_with(".slang"))
        .collect();
    assert_eq!(files.len(), 1, "{files:?}");
}

/// M21 21.90, 21.102: Godot bakes a model's clips at `animation/fps`, and so does the engine (the
/// asset's `sample_rate`); the import measures what the bake changes on the model's keys. Keys on
/// the frame grid bake unchanged; 48 fps keys baked at 24 lose every other key, as in Godot. A
/// model with clips at Godot's default bakes at 30; Godot's key optimiser is noted, not copied.
#[test]
fn animation_fps_is_measured_against_the_model_keys() {
    use concordia_assets::{ChannelPath, Interpolation};
    use concordia_gen::glb::{GlbChannel, GlbClip};
    let p = project();
    let import =
        |fps: u32| format!("[remap]\n\nimporter=\"scene\"\n\n[params]\n\nanimation/fps={fps}\n");
    p.skinned_glb("models/rig.glb");
    p.write("models/rig.glb.import", &import(24));
    let zigzag: Vec<f32> = (0..=12)
        .flat_map(|k| [0.0, 1.0 + 0.1 * (k % 2) as f32, 0.0])
        .collect();
    p.skinned_glb_with(
        "models/jitter.glb",
        GlbClip {
            name: "shake".to_owned(),
            channels: vec![GlbChannel {
                joint: 1,
                path: ChannelPath::Translation,
                interpolation: Interpolation::Linear,
                times: (0..=12).map(|k| k as f32 / 48.0).collect(),
                values: zigzag,
            }],
        },
    );
    p.write("models/jitter.glb.import", &import(24));
    // The measured shape: 60 fps keys from 1/60 to 1.51667 s, default animation/fps.
    p.skinned_glb_with(
        "models/attack.glb",
        GlbClip {
            name: "attack".to_owned(),
            channels: vec![GlbChannel {
                joint: 1,
                path: ChannelPath::Translation,
                interpolation: Interpolation::Linear,
                times: (1..=91).map(|k| k as f32 / 60.0).collect(),
                values: (1..=91).flat_map(|k| [0.0, k as f32 / 60.0, 0.0]).collect(),
            }],
        },
    );
    p.write(
        "scenes/level.tscn",
        "[gd_scene format=3]\n\n\
         [ext_resource type=\"PackedScene\" path=\"res://models/rig.glb\" id=\"1\"]\n\
         [ext_resource type=\"PackedScene\" path=\"res://models/jitter.glb\" id=\"2\"]\n\
         [ext_resource type=\"PackedScene\" path=\"res://models/attack.glb\" id=\"3\"]\n\n\
         [node name=\"Level\" type=\"Node3D\"]\n\n\
         [node name=\"Rig\" parent=\".\" instance=ExtResource(\"1\")]\n\n\
         [node name=\"Jitter\" parent=\".\" instance=ExtResource(\"2\")]\n\n\
         [node name=\"Attack\" parent=\".\" instance=ExtResource(\"3\")]\n",
    );
    let doc = p.read();
    let rate = |model: &str| {
        doc.assets
            .iter()
            .find(|a| a.path == format!("models/{model}.glb"))
            .unwrap_or_else(|| panic!("no asset {model}"))
            .sample_rate
    };
    assert_eq!(rate("rig"), Some(24.0));
    assert_eq!(rate("jitter"), Some(24.0));
    assert_eq!(rate("attack"), Some(30.0), "Godot's default rate");
    let fps = |model: &str| {
        let about = entries(
            &doc.report.entries,
            &format!("res://models/{model}.glb.import"),
        );
        about
            .into_iter()
            .find(|e| e.source_ref.property_path == "animation/fps")
            .unwrap_or_else(|| panic!("no animation/fps entry for {model}"))
            .clone()
    };
    let rig = fps("rig");
    assert_eq!(rig.severity, Severity::Info, "{rig:#?}");
    assert!(
        rig.message.contains("below anything a render shows"),
        "{}",
        rig.message
    );
    let jitter = fps("jitter");
    assert_eq!(jitter.severity, Severity::Info, "{jitter:#?}");
    assert!(
        jitter.message.contains("at most 1.0e-1 m") && jitter.message.contains("as in Godot"),
        "{}",
        jitter.message
    );
    let attack = fps("attack");
    assert_eq!(attack.severity, Severity::Info, "{attack:#?}");
    assert!(
        attack.message.contains("animation/fps 30") && attack.message.contains("optimiser"),
        "{}",
        attack.message
    );
}

#[test]
fn model_import_params_become_model_settings() {
    let p = project();
    p.write(
        "models/crate.glb.import",
        "[remap]\n\nimporter=\"scene\"\n\n[params]\n\nnodes/root_scale=2.0\nmeshes/generate_lods=false\nmeshes/light_baking=2\nanimation/fps=30\n_subresources={\n\"materials\": {}\n}\n",
    );
    let doc = p.read();
    let crate_asset = doc
        .assets
        .iter()
        .find(|a| a.path == "models/crate.glb")
        .unwrap();
    assert_eq!(crate_asset.generate_lods, Some(false));
    let mesh = node(scene(&doc, "scenes/level.tscn"), "Painted/mesh");
    assert_eq!(
        mesh.transform.scale, [2.0; 3],
        "root_scale is baked under the root"
    );
    let about = entries(&doc.report.entries, "res://models/crate.glb.import");
    let sev = |prop: &str| {
        about
            .iter()
            .find(|e| e.source_ref.property_path == prop)
            .unwrap_or_else(|| panic!("no {prop}: {about:#?}"))
            .severity
    };
    // M15 15.2c: Static Lightmaps (2) now maps to `uv1: generate`; it was Approximated.
    assert_eq!(sev("meshes/light_baking"), Severity::Info);
    // M21 21.72: an empty kind overrides nothing, so it isn't reported (it was NeedsAgent).
    assert!(
        about
            .iter()
            .all(|e| e.source_ref.property_path != "_subresources"),
        "{about:#?}"
    );
    assert!(
        about
            .iter()
            .all(|e| e.source_ref.property_path != "animation/fps"),
        "defaults are quiet"
    );
    // Godot's root_scale must be positive: 0 is reported and the model keeps its size.
    p.write(
        "models/crate.glb.import",
        "[remap]\n\nimporter=\"scene\"\n\n[params]\n\nnodes/root_scale=0.0\n",
    );
    let doc = p.read();
    let mesh = node(scene(&doc, "scenes/level.tscn"), "Painted/mesh");
    assert_eq!(mesh.transform.scale, [1.0; 3]);
    let about = entries(&doc.report.entries, "res://models/crate.glb.import");
    assert!(
        about
            .iter()
            .any(|e| e.source_ref.property_path == "nodes/root_scale"
                && e.severity == Severity::Dropped),
        "{about:#?}"
    );
}

/// M21 21.74: `root_type` "Node3D" is what the empty default makes, so it is quiet; another
/// `gltf/naming_version` changes nothing the engine imports, so it is Info.
#[test]
fn import_params_report_only_real_differences() {
    let p = with_import_params("nodes/root_type=\"Node3D\"\ngltf/naming_version=1\n");
    let (_, _, about) = crate_uv1(&p);
    assert!(entry_at(&about, "nodes/root_type").is_none(), "{about:#?}");
    let naming = entry_at(&about, "gltf/naming_version").expect("reported");
    assert_eq!(naming.severity, Severity::Info, "{naming:#?}");
    assert!(
        naming
            .message
            .contains("names the model's nodes from the file")
    );
    let p = with_import_params("nodes/root_type=\"Node2D\"\n");
    let (_, _, about) = crate_uv1(&p);
    let root = entry_at(&about, "nodes/root_type").expect("a real change is reported");
    assert_eq!(root.severity, Severity::Approximated);
}

/// A mesh override as Godot's import dock writes it, saved to `uid://cratemesh1`.
const SAVED_MESH: &str = "_subresources={\n\"meshes\": {\n\"Cube\": {\n\
    \"generate/lightmap_uv\": 0,\n\"generate/lods\": 0,\n\"generate/shadow_meshes\": 0,\n\
    \"lods/normal_merge_angle\": 60.0,\n\"lods/normal_split_angle\": 25.0,\n\
    \"save_to_file/enabled\": true,\n\"save_to_file/fallback_path\": \"res://models/gone.res\",\n\
    \"save_to_file/make_streamable\": \"\",\n\"save_to_file/path\": \"uid://cratemesh1\"\n}\n}\n}\n";

/// The `_subresources` entry of `severity`, if any.
fn overrides(about: &[ReportEntry], severity: Severity) -> Option<&ReportEntry> {
    about
        .iter()
        .find(|e| e.source_ref.property_path == "_subresources" && e.severity == severity)
}

/// M21 21.72: mesh overrides the import follows or that change nothing (generate/* on the file's
/// setting, default LOD angles, a mesh saved to a file the import reads) are one Info entry
/// naming them; ones that change the result and aren't followed stay NeedsAgent, by name.
#[test]
fn followed_mesh_overrides_are_info() {
    let p = with_import_params(SAVED_MESH);
    p.write(
        "models/crate_mesh.tres",
        "[gd_resource type=\"ArrayMesh\" format=3 uid=\"uid://cratemesh1\"]\n\n[resource]\n",
    );
    let (_, _, about) = crate_uv1(&p);
    let info = overrides(&about, Severity::Info).expect("followed overrides are listed");
    for key in [
        "generate/lods",
        "lods/normal_merge_angle",
        "save_to_file/path",
    ] {
        assert!(
            info.message.contains(&format!("meshes/Cube: {key}")),
            "{}",
            info.message
        );
    }
    assert!(
        overrides(&about, Severity::NeedsAgent).is_none(),
        "{about:#?}"
    );
    // The saved file missing (its uid unknown, its fallback absent), lightmap UVs asked for
    // without Static Lightmaps, a node generating physics and a custom LOD angle: not followed.
    let p = with_import_params(&format!(
        "{}\n",
        SAVED_MESH
            .replace("\"generate/lightmap_uv\": 0", "\"generate/lightmap_uv\": 1")
            .replace(
                "\"lods/normal_merge_angle\": 60.0",
                "\"lods/normal_merge_angle\": 20.0"
            )
            .replace(
                "\"meshes\": {",
                "\"nodes\": {\n\"PATH:Cube\": {\n\"generate/physics\": true,\n\
                 \"physics/body_type\": 1,\n\"import/skip_import\": false\n}\n},\n\"meshes\": {"
            )
    ));
    let (_, _, about) = crate_uv1(&p);
    let needs = overrides(&about, Severity::NeedsAgent).expect("unfollowed overrides");
    for key in [
        "meshes/Cube: generate/lightmap_uv",
        "meshes/Cube: save_to_file/path",
        "nodes/PATH:Cube: generate/physics",
        "nodes/PATH:Cube: physics/body_type",
    ] {
        assert!(needs.message.contains(key), "{key}: {}", needs.message);
    }
    let approx = overrides(&about, Severity::Approximated).expect("a custom LOD angle");
    assert!(
        approx.message.contains("lods/normal_merge_angle"),
        "{}",
        approx.message
    );
    let info = overrides(&about, Severity::Info).expect("the rest are followed");
    assert!(
        info.message.contains("nodes/PATH:Cube: import/skip_import")
            && !info.message.contains("generate/physics"),
        "{}",
        info.message
    );
}

/// The sRGB transfer function, inverted.
fn srgb(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// `models/crate.glb.import` with `params` in its `[params]` section.
fn with_import_params(params: &str) -> Project {
    let p = project();
    p.write(
        "models/crate.glb.import",
        &format!("[remap]\n\nimporter=\"scene\"\n\n[params]\n\n{params}"),
    );
    p
}

/// The crate model's asset and the settings its lowered copy's sidecar gets.
fn crate_uv1(p: &Project) -> (Option<bool>, Option<serde_json::Value>, Vec<ReportEntry>) {
    let doc = p.read();
    let asset = doc
        .assets
        .iter()
        .find(|a| a.path == "models/crate.glb")
        .unwrap();
    let plan = p.lower(&doc);
    let settings = plan
        .files
        .iter()
        .find(|f| f.path.ends_with("assets/models/crate.glb"))
        .expect("the model is copied")
        .asset
        .as_ref()
        .unwrap()
        .settings
        .clone();
    let about = entries(&doc.report.entries, "res://models/crate.glb.import")
        .into_iter()
        .cloned()
        .collect();
    (asset.generate_uv1, settings, about)
}

fn entry_at<'e>(about: &'e [ReportEntry], property: &str) -> Option<&'e ReportEntry> {
    about
        .iter()
        .find(|e| e.source_ref.property_path == property)
}

#[test]
fn godot_static_lightmaps_maps_to_uv1_generate() {
    let p = with_import_params("meshes/light_baking=2\n");
    let (uv1, settings, about) = crate_uv1(&p);
    assert_eq!(uv1, Some(true));
    assert_eq!(settings, Some(serde_json::json!({"uv1": "generate"})));
    let mapped = entry_at(&about, "meshes/light_baking").expect("reported");
    assert_eq!(mapped.severity, Severity::Info, "Mapped: {mapped:?}");
    assert!(
        mapped.message.contains("uv1: generate"),
        "{}",
        mapped.message
    );
    // Godot's texel size is world units per texel; the engine pads in atlas texels.
    let p = with_import_params("meshes/light_baking=2\nmeshes/lightmap_texel_size=0.05\n");
    let (uv1, _, about) = crate_uv1(&p);
    assert_eq!(uv1, Some(true));
    let texel = entry_at(&about, "meshes/lightmap_texel_size").expect("reported");
    assert_eq!(texel.severity, Severity::Approximated);
    assert!(texel.message.contains("uv_resolution"), "{}", texel.message);
    // Values past Static Lightmaps aren't mapped: approximated, with the reason.
    let p = with_import_params("meshes/light_baking=3\n");
    let (uv1, settings, about) = crate_uv1(&p);
    assert_eq!((uv1, settings), (None, None));
    let other = entry_at(&about, "meshes/light_baking").expect("reported");
    assert_eq!(other.severity, Severity::Approximated);
    assert!(other.message.contains('3'), "{}", other.message);
}

/// M21 21.89: a model only a script names joins the document after the scenes, and still gets
/// its `.import` settings (LODs and UV1).
#[test]
fn a_model_added_late_still_gets_its_import_settings() {
    let p = project();
    p.cube_glb("models/spare.glb");
    p.write(
        "models/spare.glb.import",
        "[remap]\n\nimporter=\"scene\"\n\n[params]\n\nmeshes/generate_lods=true\nmeshes/light_baking=2\n",
    );
    p.write(
        "scripts/spawner.gd",
        "extends Node\n\nconst SPARE := preload(\"res://models/spare.glb\")\n",
    );
    let doc = p.read();
    let asset = doc
        .assets
        .iter()
        .find(|a| a.path == "models/spare.glb")
        .expect("the script's model is imported");
    assert_eq!(
        (asset.generate_lods, asset.generate_uv1),
        (Some(true), Some(true))
    );
    let plan = p.lower(&doc);
    let settings = plan
        .files
        .iter()
        .find(|f| f.path.ends_with("assets/models/spare.glb"))
        .expect("the model is copied")
        .asset
        .as_ref()
        .unwrap()
        .settings
        .clone();
    assert_eq!(
        settings,
        Some(serde_json::json!({"lods": true, "uv1": "generate"}))
    );
}

#[test]
fn static_lightmaps_with_the_default_texel_size_reports_no_texel_size() {
    for params in [
        "meshes/light_baking=2\n",
        "meshes/light_baking=2\nmeshes/lightmap_texel_size=0.2\n",
    ] {
        let p = with_import_params(params);
        let (uv1, _, about) = crate_uv1(&p);
        assert_eq!(uv1, Some(true));
        assert!(
            entry_at(&about, "meshes/lightmap_texel_size").is_none(),
            "{params}: {about:#?}"
        );
    }
}

#[test]
fn godot_light_baking_off_keeps_uvs() {
    // Static (1) is Godot's default: nothing to report, UVs kept.
    let p = with_import_params("meshes/light_baking=1\n");
    let (uv1, settings, about) = crate_uv1(&p);
    assert_eq!((uv1, settings), (None, None));
    assert!(
        entry_at(&about, "meshes/light_baking").is_none(),
        "{about:#?}"
    );
    // Disabled (0): UVs kept, and Godot's exclusion from baked GI is dropped.
    let p = with_import_params("meshes/light_baking=0\n");
    let (uv1, settings, about) = crate_uv1(&p);
    assert_eq!((uv1, settings), (None, None));
    let dropped = entry_at(&about, "meshes/light_baking").expect("reported");
    assert_eq!(dropped.severity, Severity::Dropped);
    // A texel size without Static Lightmaps has nothing to size.
    let p = with_import_params("meshes/light_baking=1\nmeshes/lightmap_texel_size=0.05\n");
    let (_, settings, about) = crate_uv1(&p);
    assert_eq!(settings, None);
    let texel = entry_at(&about, "meshes/lightmap_texel_size").expect("reported");
    assert_eq!(texel.severity, Severity::Dropped);
}

const GLOW: &str = r#"[gd_resource type="StandardMaterial3D" format=3]

[resource]
blend_mode = 1
cull_mode = 1
depth_draw_mode = 2
no_depth_test = true
"#;

const MUL: &str = r#"[gd_resource type="StandardMaterial3D" format=3]

[resource]
transparency = 1
blend_mode = 3
"#;

const SUB: &str = r#"[gd_resource type="StandardMaterial3D" format=3]

[resource]
transparency = 1
blend_mode = 2
"#;

const VEIL: &str = r#"[gd_resource type="ShaderMaterial" format=3]

[sub_resource type="Shader" id="Shader_veil"]
code = "shader_type spatial;
// render_mode blend_add;
render_mode blend_premul_alpha, cull_disabled, depth_draw_always;
void fragment() { ALPHA = 0.5; }
"

[resource]
shader = SubResource("Shader_veil")
"#;

const SPARK: &str = r#"[gd_resource type="ShaderMaterial" format=3]

[ext_resource type="Shader" path="res://shaders/spark.gdshader" id="1_spark"]

[resource]
shader = ExtResource("1_spark")
"#;

/// Blend, cull and depth (M21 21.12): `BaseMaterial3D`'s properties and a shader's render modes
/// (embedded or in a `.gdshader`) set the material's state; multiply is Modulate, subtract is reported.
#[test]
fn blend_cull_and_depth_map_from_properties_and_render_modes() {
    let p = project();
    p.write("materials/glow.tres", GLOW);
    p.write("materials/mul.tres", MUL);
    p.write("materials/sub.tres", SUB);
    p.write("materials/veil.tres", VEIL);
    p.write("materials/spark.tres", SPARK);
    p.write(
        "shaders/spark.gdshader",
        "shader_type spatial;\nrender_mode unshaded, blend_add, depth_test_disabled;\n",
    );
    let doc = p.read();
    let glow = material(&doc, "godot:res://materials/glow.tres")
        .model
        .as_ref()
        .unwrap();
    assert_eq!(glow.alpha_mode, IxAlphaMode::Additive);
    assert_eq!(glow.cull, Some(concordia_assets::FaceCull::Front));
    assert_eq!(glow.depth_write, concordia_assets::DepthWrite::Off);
    assert!(!glow.depth_test);
    let glow_id = material(&doc, "godot:res://materials/glow.tres").id.clone();
    assert!(
        !entries(&doc.report.entries, glow_id.as_str())
            .iter()
            .any(|e| [
                "blend_mode",
                "cull_mode",
                "depth_draw_mode",
                "no_depth_test"
            ]
            .contains(&e.source_ref.property_path.as_str())),
        "mapped properties aren't reported"
    );
    let mul = material(&doc, "godot:res://materials/mul.tres");
    assert_eq!(
        mul.model.as_ref().unwrap().alpha_mode,
        IxAlphaMode::Modulate
    );
    assert!(
        !entries(&doc.report.entries, mul.id.as_str())
            .iter()
            .any(|e| e.source_ref.property_path == "blend_mode"),
        "multiply maps onto Modulate"
    );
    let subtract = material(&doc, "godot:res://materials/sub.tres");
    assert_eq!(
        subtract.model.as_ref().unwrap().alpha_mode,
        IxAlphaMode::Blend
    );
    assert!(
        entries(&doc.report.entries, subtract.id.as_str())
            .iter()
            .any(|e| e.source_ref.property_path == "blend_mode"
                && e.severity == Severity::Approximated),
        "subtract is approximated"
    );
    let veil = material(&doc, "godot:res://materials/veil.tres")
        .model
        .as_ref()
        .expect("the veil's shader translates (21.14b)");
    assert_eq!(veil.alpha_mode, IxAlphaMode::Premultiplied);
    assert!(veil.double_sided);
    assert_eq!(veil.depth_write, concordia_assets::DepthWrite::On);
    let spark = material(&doc, "godot:res://materials/spark.tres")
        .model
        .as_ref()
        .expect("a shader that writes nothing is a plain surface (21.14b)");
    assert_eq!(spark.alpha_mode, IxAlphaMode::Additive);
    assert!(spark.unlit && !spark.depth_test);
}

/// M21 21.50: depth pre-pass transparency (`transparency = 4`) and a shader's
/// `depth_prepass_alpha` are a blended material with `DepthWrite::Prepass`, not approximated.
#[test]
fn depth_prepass_transparency_maps_to_a_prepass() {
    let p = project();
    p.write(
        "materials/leaf.tres",
        "[gd_resource type=\"StandardMaterial3D\" format=3]\n\n[resource]\ntransparency = 4\n",
    );
    p.write("materials/fern.tres", SPARK);
    p.write(
        "shaders/spark.gdshader",
        "shader_type spatial;\nrender_mode depth_prepass_alpha;\nvoid fragment() { ALPHA = 0.5; }\n",
    );
    let doc = p.read();
    for id in [
        "godot:res://materials/leaf.tres",
        "godot:res://materials/fern.tres",
    ] {
        let m = material(&doc, id);
        let pbr = m.model.as_ref().unwrap();
        assert_eq!(pbr.alpha_mode, IxAlphaMode::Blend, "{id}");
        assert_eq!(
            pbr.depth_write,
            concordia_assets::DepthWrite::Prepass,
            "{id}"
        );
        assert!(
            !entries(&doc.report.entries, m.id.as_str())
                .iter()
                .any(|e| e.source_ref.property_path == "transparency"),
            "{id}: mapped, not reported"
        );
    }
}

/// M21 21.61 (gap 81): a `ShaderMaterial` names the shader it instances as its parent
/// (Godot's `shader.resource_path`, Unreal's `UMaterialInstance::Parent`); a standard one has none.
#[test]
fn a_shader_material_s_parent_is_its_shader() {
    let doc = project().read();
    let toon = material(&doc, "godot:res://materials/toon.tres");
    assert_eq!(toon.parent.as_deref(), Some("res://shaders/toon.gdshader"));
    let painted = material(&doc, "godot:res://materials/painted.tres");
    assert_eq!(painted.parent, None);
}

/// M21 21.64 (gap 94): a `.glb.import`'s external material (`use_external`) replaces its glTF
/// material on every surface drawing it; a name the model doesn't have is reported.
#[test]
fn external_materials_replace_their_gltf_material_on_the_surfaces() {
    let p = Project::new();
    let mesh = concordia_assets::shapes::cube([1.0, 1.0, 1.0]);
    let hide = concordia_gen::glb::GlbTexture {
        name: "Hide".into(),
        width: 1,
        height: 1,
        rgba: vec![200, 100, 50, 255],
    };
    let model = concordia_gen::glb::GlbModel {
        base_color: Some(&hide),
        ..concordia_gen::glb::GlbModel::mesh(&mesh)
    };
    p.bytes(
        "models/brute.glb",
        &concordia_gen::glb::write_glb_model(&model).unwrap(),
    );
    p.write(
        "models/brute.glb.import",
        "[remap]\n\nimporter=\"scene\"\n\n[params]\n\n_subresources={\n\"materials\": {\n\
         \"Hide\": {\n\"use_external/enabled\": true,\n\"use_external/path\": \"res://materials/hide.tres\"\n},\n\
         \"Missing\": {\n\"use_external/enabled\": true,\n\"use_external/path\": \"res://materials/hide.tres\"\n}\n}\n}\n",
    );
    p.write(
        "materials/hide.tres",
        "[gd_resource type=\"StandardMaterial3D\" format=3]\n\n[resource]\nalbedo_color = Color(0, 1, 0, 1)\n",
    );
    p.write(
        "scenes/level.tscn",
        "[gd_scene format=3]\n\n[ext_resource type=\"PackedScene\" path=\"res://models/brute.glb\" id=\"1_brute\"]\n\n\
         [node name=\"Level\" type=\"Node3D\"]\n\n[node name=\"Brute\" parent=\".\" instance=ExtResource(\"1_brute\")]\n",
    );
    let doc = p.read();
    let level = scene(&doc, "scenes/level.tscn");
    let drawn: Vec<&IxId> = level
        .nodes
        .iter()
        .flat_map(|n| &n.components)
        .filter_map(|c| match c {
            IxComponent::MeshRenderer { materials, .. } => Some(materials),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(
        drawn.iter().map(|m| m.as_str()).collect::<Vec<_>>(),
        ["godot:res://materials/hide.tres"],
        "{:#?}",
        level.nodes
    );
    let _ = material(&doc, "godot:res://materials/hide.tres");
    let about = entries(&doc.report.entries, "res://models/brute.glb.import");
    let missing = about
        .iter()
        .find(|e| e.source_ref.property_path == "_subresources/materials/Missing")
        .unwrap_or_else(|| panic!("{about:#?}"));
    assert_eq!(missing.severity, Severity::Dropped);
    assert!(
        about
            .iter()
            .all(|e| e.source_ref.property_path != "_subresources"),
        "external materials are mapped, not left to review: {about:#?}"
    );
}

const TRAIL: &str = r#"[gd_resource type="ShaderMaterial" format=3]

[ext_resource type="Shader" path="res://shaders/trail.tres" id="1_trail"]
[ext_resource type="Texture2D" path="res://textures/glow.png" id="2_glow"]

[resource]
shader = ExtResource("1_trail")
shader_parameter/Trail_Texture = ExtResource("2_glow")
shader_parameter/Trail_Color = Color(0, 1, 0, 1)
"#;

const TRAIL_GRAPH: &str = r#"[gd_resource type="VisualShader" format=3]

[ext_resource type="Texture2D" path="res://textures/bumps.png" id="1_bumps"]

[sub_resource type="VisualShaderNodeColorParameter" id="Color"]
expanded_output_ports = [0]
parameter_name = "Trail_Color"

[sub_resource type="VisualShaderNodeTexture2DParameter" id="TexParam"]
parameter_name = "Trail_Texture"

[sub_resource type="VisualShaderNodeTexture" id="Sample"]
expanded_output_ports = [0]
source = 5

[sub_resource type="VisualShaderNodeFloatOp" id="Mul"]
operator = 2

[sub_resource type="VisualShaderNodeTexture" id="Own"]
texture = ExtResource("1_bumps")

[sub_resource type="VisualShaderNodeParticleAccelerator" id="Odd"]

[resource]
flags/unshaded = true
nodes/fragment/2/node = SubResource("Color")
nodes/fragment/3/node = SubResource("TexParam")
nodes/fragment/4/node = SubResource("Sample")
nodes/fragment/5/node = SubResource("Mul")
nodes/fragment/6/node = SubResource("Own")
nodes/fragment/7/node = SubResource("Odd")
nodes/fragment/connections = PackedInt32Array(2, 0, 0, 0, 3, 0, 4, 2, 4, 1, 5, 1, 2, 4, 5, 0, 5, 0, 0, 1, 6, 0, 0, 5, 7, 0, 0, 3)
"#;

/// M21 21.65: a `ShaderMaterial` drawing with a VisualShader graph becomes a Slang material: the
/// graph's parameters take the material's values and textures, a node's own texture is imported,
/// and an unknown node is a NeedsAgent entry naming its class while the rest translates.
#[test]
fn a_visual_shader_material_becomes_a_slang_material() {
    let p = project();
    p.write("materials/trail.tres", TRAIL);
    p.write("shaders/trail.tres", TRAIL_GRAPH);
    let doc = p.read();
    let m = material(&doc, "godot:res://materials/trail.tres");
    assert!(m.fallback.is_none(), "{:#?}", m.fallback);
    let pbr = m.model.as_ref().expect("the slab the Slang drives");
    assert!(pbr.unlit);
    let slang = m.slang.as_ref().expect("translated");
    assert_eq!(
        slang.parameters["Trail_Color"],
        concordia_material_graph::ParamValue::Color([0.0, 1.0, 0.0, 1.0])
    );
    assert_eq!(
        texture_path(&doc, &Some(slang.textures["Trail_Texture"].texture.clone())),
        "textures/glow.png"
    );
    assert_eq!(
        texture_path(&doc, &Some(slang.textures["tex_frg_6"].texture.clone())),
        "textures/bumps.png"
    );
    let odd: Vec<&ReportEntry> = doc
        .report
        .entries
        .iter()
        .filter(|e| e.feature == "visual_shader_node")
        .collect();
    assert_eq!(odd.len(), 1, "{odd:#?}");
    assert_eq!(odd[0].severity, Severity::NeedsAgent);
    assert_eq!(odd[0].source_ref.object, "godot:res://shaders/trail.tres");
    assert_eq!(odd[0].source_ref.property_path, "nodes/fragment/7");
    assert!(
        odd[0]
            .message
            .contains("VisualShaderNodeParticleAccelerator"),
        "{}",
        odd[0].message
    );
}

const RAMP_GRAPH: &str = r#"[gd_resource type="VisualShader" format=3]

[sub_resource type="Gradient" id="Gradient_rb"]
offsets = PackedFloat32Array(0, 1)
colors = PackedColorArray(1, 0, 0, 1, 0, 0, 1, 1)

[sub_resource type="GradientTexture2D" id="GradientTexture2D_rb"]
gradient = SubResource("Gradient_rb")
width = 4
height = 2

[sub_resource type="VisualShaderNodeTexture" id="Ramp"]
texture = SubResource("GradientTexture2D_rb")
texture_type = 1

[resource]
nodes/fragment/2/node = SubResource("Ramp")
nodes/fragment/connections = PackedInt32Array(2, 0, 0, 0)
"#;

const RAMP: &str = r#"[gd_resource type="ShaderMaterial" format=3]

[ext_resource type="Shader" path="res://shaders/ramp.tres" id="1_ramp"]

[resource]
shader = ExtResource("1_ramp")
"#;

const RING: &str = r#"[gd_resource type="ShaderMaterial" format=3]

[ext_resource type="Shader" path="res://shaders/ring.gdshader" id="1_ring"]

[sub_resource type="Gradient" id="Gradient_wb"]
interpolation_mode = 1
offsets = PackedFloat32Array(0, 0.5)
colors = PackedColorArray(1, 1, 1, 1, 0, 0, 0, 1)

[sub_resource type="GradientTexture2D" id="GradientTexture2D_ring"]
gradient = SubResource("Gradient_wb")
width = 4
height = 4
fill = 1
fill_from = Vector2(0.5, 0.5)
fill_to = Vector2(1, 0.5)

[resource]
shader = ExtResource("1_ring")
shader_parameter/ramp = SubResource("GradientTexture2D_ring")
"#;

/// The decoded RGBA of the baked texture behind `texture`, with its usage.
fn baked_rgba(doc: &IxDocument, texture: &IxId) -> (u32, u32, Vec<[u8; 4]>, IxTextureUsage) {
    use base64::Engine as _;
    let t = doc.textures.iter().find(|t| &t.id == texture).unwrap();
    let b = doc
        .baked_textures
        .iter()
        .find(|b| b.id == t.asset)
        .unwrap_or_else(|| panic!("no baked texture {}", t.asset));
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(&b.levels)
        .unwrap();
    let px = bytes.chunks(4).map(|c| [c[0], c[1], c[2], c[3]]).collect();
    (b.width, b.height, px, b.rgba.expect("colour texels"))
}

/// M21 21.70: a VisualShader node's embedded `GradientTexture2D`, and a material's gradient
/// texture parameter, are baked at import into colour textures sampled at texel centres along the
/// fill (linear; radial with constant interpolation), decoded for the uniform's hint, and lowered
/// to PNG assets the Slang material binds.
#[test]
fn gradient_textures_are_baked_into_colour_textures() {
    let p = project();
    p.write("materials/ramp.tres", RAMP);
    p.write("shaders/ramp.tres", RAMP_GRAPH);
    p.write("materials/ring.tres", RING);
    p.write(
        "shaders/ring.gdshader",
        "shader_type spatial;\nuniform sampler2D ramp;\nvoid fragment() { ALBEDO = texture(ramp, UV).rgb; }\n",
    );
    let doc = p.read();
    assert!(
        !doc.report
            .entries
            .iter()
            .any(|e| e.message.contains("GradientTexture2D")),
        "{:#?}",
        doc.report.entries
    );
    let ramp = material(&doc, "godot:res://materials/ramp.tres");
    let slang = ramp.slang.as_ref().expect("translated");
    let (w, h, px, usage) = baked_rgba(&doc, &slang.textures["tex_frg_2"].texture.texture);
    assert_eq!((w, h, usage), (4, 2, IxTextureUsage::Color));
    let reds: Vec<u8> = px[..4].iter().map(|p| p[0]).collect();
    let blues: Vec<u8> = px[4..].iter().map(|p| p[2]).collect();
    assert_eq!(reds, [223, 159, 96, 32]);
    assert_eq!(blues, [32, 96, 159, 223]);
    let ring = material(&doc, "godot:res://materials/ring.tres");
    let slang = ring.slang.as_ref().expect("translated");
    let (w, h, px, usage) = baked_rgba(&doc, &slang.textures["ramp"].texture.texture);
    assert_eq!((w, h, usage), (4, 4, IxTextureUsage::Data));
    assert_eq!(px[0], [0, 0, 0, 255], "a corner is past the ring's end");
    assert_eq!(
        px[5],
        [255, 255, 255, 255],
        "constant: the first stop holds to 0.5"
    );
    let plan = p.lower(&doc);
    let png = plan
        .files
        .iter()
        .find(|f| f.path.ends_with("/textures/ramp-GradientTexture2D_rb.png"))
        .unwrap_or_else(|| {
            panic!(
                "{:?}",
                plan.files.iter().map(|f| &f.path).collect::<Vec<_>>()
            )
        });
    let asset = png.asset.as_ref().expect("an asset").id.to_string();
    let material_file = plan
        .files
        .iter()
        .find(|f| f.path.contains("ramp") && f.path.ends_with(".material.ron"))
        .expect("the ramp material");
    let concordia_interchange::lower::PlannedContent::Text(text) = &material_file.content else {
        panic!("a text material");
    };
    assert!(text.contains(&asset), "{asset} not bound in {text}");
}

/// M21 21.81: a `ShaderMaterial` whose values bound its vertex offset tighter than its shader's
/// ranges gets its own World Position Offset bound; one at the shader's bound keeps the shader's.
#[test]
fn a_shader_materials_values_bound_its_offset() {
    let p = project();
    p.write(
        "shaders/push.gdshader",
        "shader_type spatial;\nuniform float push : hint_range(0.0, 2.0) = 0.1;\n\
         void vertex() {\n  VERTEX.y += push;\n}\n",
    );
    let material = |push: f64| {
        format!(
            "[gd_resource type=\"ShaderMaterial\" format=3]\n\n\
             [ext_resource type=\"Shader\" path=\"res://shaders/push.gdshader\" id=\"1_push\"]\n\n\
             [resource]\nshader = ExtResource(\"1_push\")\nshader_parameter/push = {push:?}\n"
        )
    };
    p.write("materials/small_push.tres", &material(0.25));
    p.write("materials/full_push.tres", &material(2.0));
    let doc = p.read();
    let slang = |id: &str| material_of(&doc, id).slang.clone().expect("translated");
    let small = slang("godot:res://materials/small_push.tres");
    let bound = small.max_world_position_offset.expect("its own bound");
    assert!((0.25..0.251).contains(&bound), "{bound}");
    assert_eq!(
        slang("godot:res://materials/full_push.tres").max_world_position_offset,
        None
    );
    let plan = p.lower(&doc);
    let file = plan
        .files
        .iter()
        .find(|f| f.path.ends_with("small_push.material.ron"))
        .expect("the material file");
    let concordia_interchange::lower::PlannedContent::Text(text) = &file.content else {
        panic!("text")
    };
    assert!(text.contains("max_world_position_offset: 0.25"), "{text}");
}

fn material_of<'a>(doc: &'a IxDocument, id: &str) -> &'a IxMaterial {
    doc.materials
        .iter()
        .find(|m| m.id.as_str() == id)
        .unwrap_or_else(|| panic!("no {id}"))
}

/// A shader whose only offset sits behind a uniform that is 0 by default (M21 21.82).
const RELIEF_SHADER: &str = "shader_type spatial;\n\
uniform float relief : hint_range(0.0, 0.2) = 0.0;\n\
void vertex() {\n\
    if (relief > 0.0) {\n\
        VERTEX += NORMAL * UV.x * relief;\n\
    }\n\
}\n";

const RELIEF_MATERIAL: &str = r#"[gd_resource type="ShaderMaterial" load_steps=2 format=3]

[ext_resource type="Shader" path="res://shaders/relief.gdshader" id="1_s"]

[resource]
shader = ExtResource("1_s")
"#;

/// The VERTEX entry the relief shader's translation reports.
fn relief_entry(doc: &IxDocument) -> &ReportEntry {
    doc.report
        .entries
        .iter()
        .find(|e| e.feature == "VERTEX" && e.source_ref.file.ends_with("relief.gdshader"))
        .unwrap_or_else(|| panic!("{:#?}", doc.report.entries))
}

/// M21 21.82: the project's own scripts and resources decide whether a uniform keeps its
/// default: nothing setting `relief`, its branch is compiled out (Info); a script naming it keeps
/// the fallback bound (Approximated).
#[test]
fn a_uniform_nothing_sets_switches_its_offset_off() {
    let p = project();
    p.write("shaders/relief.gdshader", RELIEF_SHADER);
    p.write("materials/relief.tres", RELIEF_MATERIAL);
    p.write(
        "scripts/other.gd",
        "extends Node\n# sets \"relief\" one day\nfunc _ready():\n\tprint(\"ready\")\n",
    );
    let doc = p.read();
    let e = relief_entry(&doc);
    assert_eq!(e.severity, Severity::Info, "{e:#?}");

    let p = project();
    p.write("shaders/relief.gdshader", RELIEF_SHADER);
    p.write("materials/relief.tres", RELIEF_MATERIAL);
    p.write(
        "scripts/wall.gd",
        "extends MeshInstance3D\nconst RELIEF := &\"relief\"\nfunc _ready():\n\tmaterial_override.set_shader_parameter(RELIEF, 0.1)\n",
    );
    let doc = p.read();
    let e = relief_entry(&doc);
    // Set somewhere, the offset can't be bounded: unclamped and culled as Godot culls it (M21
    // 21.100; was the 10 m fallback, Approximated).
    assert_eq!(e.severity, Severity::Info, "{e:#?}");
    assert!(e.message.contains("unclamped"), "{e:#?}");
}

/// M21 21.85: Lambert diffuse and ambient off are kept, from a `StandardMaterial3D`'s
/// `diffuse_mode` and `disable_ambient_light` and from a shader's render modes, unreported.
#[test]
fn lambert_diffuse_and_ambient_off_are_kept() {
    let p = Project::new();
    p.cube_glb("models/crate.glb");
    p.write(
        "shaders/flat.gdshader",
        "shader_type spatial;\nrender_mode diffuse_lambert, ambient_light_disabled, \
         specular_disabled;\nvoid fragment() {\n  ALBEDO = vec3(0.5);\n}\n",
    );
    p.write(
        "scenes/flat.tscn",
        r#"[gd_scene format=3]

[ext_resource type="PackedScene" path="res://models/crate.glb" id="1_crate"]
[ext_resource type="Shader" path="res://shaders/flat.gdshader" id="2_flat"]

[sub_resource type="StandardMaterial3D" id="Chalk"]
diffuse_mode = 1
disable_ambient_light = true

[sub_resource type="ShaderMaterial" id="Flat"]
shader = ExtResource("2_flat")

[node name="Level" type="Node3D"]

[node name="Chalk" parent="." instance=ExtResource("1_crate")]

[node name="mesh" parent="Chalk" index="0"]
surface_material_override/0 = SubResource("Chalk")

[node name="Flat" parent="." instance=ExtResource("1_crate")]

[node name="mesh" parent="Flat" index="0"]
surface_material_override/0 = SubResource("Flat")
"#,
    );
    let doc = p.read();
    for id in [
        "godot:res://scenes/flat.tscn::Chalk",
        "godot:res://scenes/flat.tscn::Flat",
    ] {
        let pbr = material(&doc, id).model.as_ref().expect("a slab");
        assert_eq!(pbr.diffuse, IxDiffuse::Lambert, "{id}");
        assert!(!pbr.ambient, "{id}");
        let kept: Vec<_> = entries(&doc.report.entries, id)
            .into_iter()
            .filter(|e| {
                e.message.contains("diffuse")
                    || e.message.contains("ambient")
                    || ["diffuse_mode", "disable_ambient_light"]
                        .contains(&e.source_ref.property_path.as_str())
            })
            .collect();
        assert!(kept.is_empty(), "{id}: {kept:#?}");
    }
}
