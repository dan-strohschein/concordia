//! M21 21.10 acceptance: a Godot project whose shader declares an `instance uniform` and whose
//! nodes set `instance_shader_parameters/*` imports to one material with an `instance.color`
//! node and a `MaterialParams` per node, and renders each node's colour in one instanced draw.
//! GPU cases skip without a device unless one is required.

use std::sync::Arc;

use concordia_assets::{MaterialParams, MeshRenderer, read_material};
use concordia_core::id::DeterministicIdGen;
use concordia_core::math::{Quat, Vec3};
use concordia_interchange::lower::PlannedContent;
use concordia_interchange::{ImportPlan, LowerOptions, lower};
use concordia_render::{
    Camera, Image, MemoryAssets, Msaa, Projection, RenderRequest, RenderWorld, Renderer, Tonemap,
};
use concordia_scene::builtin::Transform;
use concordia_terra::World;
use serde_json::Value;

const SHADER: &str = "shader_type spatial;
render_mode unshaded;
instance uniform vec4 tint : source_color = vec4(1.0, 1.0, 1.0, 1.0);
void fragment() { ALBEDO = tint.rgb; }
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

[node name="Green" type="MeshInstance3D" parent="."]
mesh = SubResource("Box")
material_override = ExtResource("1_tint")
instance_shader_parameters/tint = Color(0, 1, 0, 1)

[node name="Blue" type="MeshInstance3D" parent="."]
mesh = SubResource("Box")
material_override = ExtResource("1_tint")
instance_shader_parameters/tint = Color(0, 0, 1, 1)
"#;

const W: u32 = 180;
const H: u32 = 60;
const XS: [f32; 3] = [-3.0, 0.0, 3.0];

/// The fixture project, imported.
fn import() -> (tempfile::TempDir, ImportPlan) {
    let dir = tempfile::tempdir().unwrap();
    let write = |rel: &str, text: &str| {
        let path = dir.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    write(
        "project.godot",
        "config_version=5\n\n[application]\n\nconfig/name=\"Fixture\"\n",
    );
    write("shaders/tint.gdshader", SHADER);
    write("materials/tint.tres", MATERIAL);
    write("scenes/level.tscn", SCENE);
    let formats = concordia_app::import_formats();
    let godot = formats.iter().find(|f| f.name() == "godot").unwrap();
    let doc = godot.read(dir.path()).unwrap();
    let opts = LowerOptions::new("imported/godot", dir.path(), "godot").unwrap();
    let plan = lower(&doc, &opts).unwrap();
    (dir, plan)
}

fn planned<'p>(plan: &'p ImportPlan, suffix: &str) -> &'p str {
    let file = plan.files.iter().find(|f| f.path.ends_with(suffix));
    match &file.unwrap_or_else(|| panic!("no {suffix}")).content {
        PlannedContent::Text(t) | PlannedContent::TextIfAbsent(t) => t,
        _ => panic!("{suffix} is text"),
    }
}

/// Each named entity's `MaterialParams` in the lowered scene.
fn params_by_name(scene: &str) -> Vec<(String, MaterialParams)> {
    let mut reg = concordia_reflect::TypeRegistry::new();
    concordia_scene::builtin::register(&mut reg).unwrap();
    concordia_render_types::register_components(&mut reg).unwrap();
    concordia_assets::register_types(&mut reg).unwrap();
    let doc = concordia_scene::read_scene(scene, &reg).unwrap_or_else(|e| panic!("{e}\n{scene}"));
    doc.entities
        .iter()
        .filter_map(|e| {
            let json = |k: &str| e.components.get(k).and_then(|c| c.to_json().ok());
            let name = json("Name")?.as_str()?.to_owned();
            let params: Value = json("MaterialParams")?;
            Some((name, serde_json::from_value(params).unwrap()))
        })
        .collect()
}

fn renderer() -> Option<Renderer> {
    if !concordia_tests::has_device() {
        return None;
    }
    let backend = concordia_rhi_select::choose_from_env(Default::default()).expect("a backend");
    let device = concordia_rhi_select::new_headless(backend).expect("a device");
    let compiler = concordia_testkit::shaders::shader_compiler();
    Some(Renderer::new(Arc::from(device), Box::new(compiler)).expect("a renderer"))
}

/// Three planes with the imported material, each with its node's values, seen head-on.
fn render(
    r: &mut Renderer,
    material: concordia_assets::Material,
    params: &[MaterialParams],
) -> Image {
    let mut world = World::new();
    let mut ids = DeterministicIdGen::new(3);
    let mut assets = MemoryAssets::default();
    let m = assets.insert_material("tint", material);
    let facing = Quat::from_rotation_arc(Vec3::Y, Vec3::Z);
    for (x, p) in XS.iter().zip(params) {
        let id = world.spawn(&mut ids).unwrap();
        let t = Transform {
            translation: Vec3::new(*x, 0.0, 0.0),
            rotation: facing,
            scale: Vec3::splat(2.0),
        };
        world.insert(id, t).unwrap();
        let mesh = MeshRenderer {
            mesh: "builtin:mesh/plane".parse().unwrap(),
            material: m.clone(),
            ..Default::default()
        };
        world.insert(id, mesh).unwrap();
        world.insert(id, p.clone()).unwrap();
    }
    let eye = Vec3::new(0.0, 0.0, 10.0);
    let id = world.spawn(&mut ids).unwrap();
    let t = Transform {
        translation: eye,
        rotation: Quat::IDENTITY,
        scale: Vec3::ONE,
    };
    world.insert(id, t).unwrap();
    let camera = Camera {
        projection: Projection::Orthographic {
            height: 3.0,
            near: 0.1,
            far: 100.0,
        },
        msaa: Msaa::Off,
        tonemap: Tonemap::Linear,
        exposure_ev100: 0.0,
        ..Camera::reference()
    };
    world.insert(id, camera).unwrap();
    let request = RenderRequest {
        camera: None,
        view: None,
        width: W,
        height: H,
        overlays: None,
        view_mode: Default::default(),
        debug: Vec::new(),
        rigs: Vec::new(),
        ui: Default::default(),
    };
    let image = r
        .render(&RenderWorld::extract(&world), &mut assets, &request)
        .expect("render");
    assert_eq!(
        r.stats().draw_calls,
        1,
        "one instanced draw: {:?}",
        r.stats()
    );
    image
}

fn screenshot(image: &Image) {
    if std::env::var("CONCORDIA_SCREENSHOTS").as_deref() != Ok("1") {
        return;
    }
    let dir = concordia_tests::repo_root().join("target/m21/21.10");
    std::fs::create_dir_all(&dir).unwrap();
    let file = std::fs::File::create(dir.join("godot_instance_params.png")).unwrap();
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), image.width, image.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().unwrap();
    writer.write_image_data(&image.rgba).unwrap();
}

#[test]
fn godot_instance_shader_parameters_import_and_render() {
    let (_dir, plan) = import();
    let material = read_material(planned(&plan, "tint.material.ron")).unwrap();
    let shader = material.shader.as_ref().expect("a shader graph");
    assert_eq!(shader.nodes["tint"].op, "instance.color");
    let by_name = params_by_name(planned(&plan, "level.scene.ron"));
    let order = ["Red", "Green", "Blue"];
    let params: Vec<MaterialParams> = order
        .iter()
        .map(|n| {
            by_name
                .iter()
                .find(|(name, _)| name == n)
                .unwrap_or_else(|| panic!("{n}'s MaterialParams: {by_name:?}"))
                .1
                .clone()
        })
        .collect();
    let Some(mut r) = renderer() else { return };
    let image = render(&mut r, material, &params);
    screenshot(&image);
    for (i, x) in XS.iter().enumerate() {
        let px = ((x / 9.0 + 0.5) * W as f32) as u32;
        let at = (H / 2 * W + px) as usize * 4;
        let rgb = &image.rgba[at..at + 3];
        let want: Vec<u8> = (0..3).map(|c| if c == i { 255 } else { 0 }).collect();
        assert_eq!(rgb, &want[..], "{}: {rgb:?}", order[i]);
    }
}
