//! Sky and fog materials (M21 21.17): a `WorldEnvironment` whose sky is a `ShaderMaterial` names
//! it as the sky's material (lowered in the Sky domain); a `FogVolume` maps to an interchange
//! `FogVolume` with its `FogMaterial` (density and edge fade on the volume) or fog
//! `ShaderMaterial` (lowered in the Fog domain). With the environment's volumetric fog off, a
//! fog volume draws nothing in Godot, so it is dropped (M21 21.119).

use concordia_assets::{Material, MaterialDomain};
use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;

use crate::support::*;

const SCENE: &str = r#"[gd_scene format=3]

[ext_resource type="Shader" path="res://shaders/dusk.gdshader" id="1_dusk"]
[ext_resource type="Shader" path="res://shaders/mist.gdshader" id="2_mist"]

[sub_resource type="ShaderMaterial" id="ShaderMaterial_sky"]
shader = ExtResource("1_dusk")
shader_parameter/zenith = Color(0.1, 0.2, 0.9, 1)

[sub_resource type="Sky" id="Sky_dusk"]
sky_material = SubResource("ShaderMaterial_sky")

[sub_resource type="Environment" id="Environment_dusk"]
background_mode = 2
background_energy_multiplier = 1.5
sky = SubResource("Sky_dusk")
volumetric_fog_enabled = true

[sub_resource type="FogMaterial" id="FogMaterial_smoke"]
density = 0.6
albedo = Color(0.5, 0.5, 0.5, 1)
emission = Color(0.2, 0.1, 0, 1)
edge_fade = 0.3
height_falloff = 0.5

[sub_resource type="FogMaterial" id="FogMaterial_hollow"]
density = -0.4

[sub_resource type="ShaderMaterial" id="ShaderMaterial_mist"]
shader = ExtResource("2_mist")

[node name="Level" type="Node3D"]

[node name="Sky" type="WorldEnvironment" parent="."]
environment = SubResource("Environment_dusk")

[node name="Smoke" type="FogVolume" parent="."]
size = Vector3(4, 2, 6)
shape = 0
material = SubResource("FogMaterial_smoke")

[node name="Mist" type="FogVolume" parent="."]
material = SubResource("ShaderMaterial_mist")

[node name="Hollow" type="FogVolume" parent="."]
material = SubResource("FogMaterial_hollow")

[node name="Cone" type="FogVolume" parent="."]
shape = 1

[node name="Everywhere" type="FogVolume" parent="."]
shape = 4
"#;

const DUSK: &str = "shader_type sky;
uniform vec3 zenith : source_color = vec3(0.1, 0.3, 0.8);
void sky() {
    COLOR = mix(vec3(0.8, 0.6, 0.5), zenith, clamp(EYEDIR.y, 0.0, 1.0));
}
";

const MIST: &str = "shader_type fog;
void fog() {
    DENSITY = 1.0 - UVW.y;
    ALBEDO = vec3(0.9);
}
";

fn project() -> Project {
    project_with(SCENE)
}

fn project_with(scene: &str) -> Project {
    let p = Project::new();
    p.write("shaders/dusk.gdshader", DUSK);
    p.write("shaders/mist.gdshader", MIST);
    p.write("scenes/level.tscn", scene);
    p
}

fn fog_volume(n: &IxNode) -> &IxFogVolume {
    match component(n, "FogVolume") {
        IxComponent::FogVolume(v) => v,
        other => panic!("{other:?}"),
    }
}

/// The lowered material written for interchange material `id`.
fn written(plan: &ImportPlan, id: &IxId) -> Material {
    plan.files
        .iter()
        .filter(|f| f.origin.as_deref() == Some(id.as_str()))
        .find_map(|f| match &f.content {
            lower::PlannedContent::Text(t) if f.path.ends_with(".material.ron") => {
                Some(concordia_assets::read_material(t).unwrap())
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("{id} is written"))
}

#[test]
fn a_sky_shader_material_becomes_the_sky_material() {
    let p = project();
    let doc = p.read();
    let level = scene(&doc, "scenes/level.tscn");
    let IxComponent::Environment(env) = component(node(level, "Sky"), "Environment") else {
        unreachable!()
    };
    let sky = env.sky.as_ref().expect("a sky");
    assert!(sky.background);
    assert_eq!(sky.energy, 1.5);
    assert_eq!(sky.panorama, None);
    let id = sky.material.clone().expect("the sky material");
    let m = doc.materials.iter().find(|m| m.id == id).unwrap();
    let slang = m.slang.as_ref().expect("translated");
    assert!(slang.code.contains("gd_cx.i.domain[0]"), "{}", slang.code);
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let lowered = written(&plan, &id);
    assert_eq!(lowered.domain, MaterialDomain::Sky);
    lowered.validate().unwrap();
}

#[test]
fn fog_volumes_map_with_their_materials() {
    let p = project();
    let doc = p.read();
    let level = scene(&doc, "scenes/level.tscn");
    let smoke = fog_volume(node(level, "Smoke"));
    assert_eq!(smoke.shape, IxFogShape::Ellipsoid);
    assert_eq!(smoke.size, [4.0, 2.0, 6.0]);
    assert_eq!((smoke.density, smoke.edge_fade), (0.6, 0.3));
    let mist = fog_volume(node(level, "Mist"));
    assert_eq!(mist.shape, IxFogShape::Box);
    assert_eq!(mist.size, [2.0; 3]);
    assert_eq!(mist.density, 1.0);
    // M21 21.86: a negative density removes fog, as Godot's does; kept, not clamped or noted.
    assert_eq!(fog_volume(node(level, "Hollow")).density, -0.4);
    let cone = fog_volume(node(level, "Cone"));
    assert_eq!(cone.shape, IxFogShape::Ellipsoid);
    assert!(cone.material.is_none());
    assert!(
        !node(level, "Everywhere")
            .components
            .iter()
            .any(|c| matches!(c, IxComponent::FogVolume(_))),
        "a world-wide volume is refused"
    );
    let entries = &doc.report.entries;
    assert!(
        !entries.iter().any(|e| e.feature == "material/density"),
        "{entries:#?}"
    );
    for (feature, severity) in [
        ("material/height_falloff", Severity::NeedsAgent),
        ("shape", Severity::Approximated),
    ] {
        assert!(
            entries
                .iter()
                .any(|e| e.feature == feature && e.severity == severity),
            "{feature}: {entries:#?}"
        );
    }

    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let smoke_m = written(&plan, smoke.material.as_ref().unwrap());
    assert_eq!(smoke_m.domain, MaterialDomain::Fog);
    smoke_m.validate().unwrap();
    let mist_m = written(&plan, mist.material.as_ref().unwrap());
    assert_eq!(mist_m.domain, MaterialDomain::Fog);
    assert!(mist_m.slang.is_some(), "the fog shader's Slang");
    mist_m.validate().unwrap();
}

#[test]
fn fog_volumes_without_volumetric_fog_are_dropped() {
    let text = SCENE.replace("volumetric_fog_enabled = true\n", "");
    let p = project_with(&text);
    let doc = p.read();
    let level = scene(&doc, "scenes/level.tscn");
    for name in ["Smoke", "Mist", "Hollow", "Cone"] {
        assert!(
            !node(level, name)
                .components
                .iter()
                .any(|c| matches!(c, IxComponent::FogVolume(_))),
            "{name} draws nothing"
        );
        let dropped = doc.report.entries.iter().any(|e| {
            e.source_ref.object == name
                && e.severity == Severity::Dropped
                && e.feature == "fog_volume"
                && e.message.contains("volumetric_fog_enabled")
        });
        assert!(dropped, "{name} reported: {:#?}", doc.report.entries);
    }
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
}

/// M21 21.124: a `FogMaterial`'s density is the volume's extinction per metre, 1:1. The volume
/// carries it, and the lowered Fog-domain material adds no density of its own (its medium is 1
/// everywhere inside), so the engine's extinction is exactly the material's density.
#[test]
fn a_fog_materials_density_is_the_volumes_extinction_per_metre() {
    use concordia_core::math::{Mat4, Vec3};
    let p = project();
    let doc = p.read();
    let level = scene(&doc, "scenes/level.tscn");
    let smoke = fog_volume(node(level, "Smoke"));
    assert_eq!(smoke.density, 0.6);
    let plan = p.lower(&doc);
    let program = concordia_material::MaterialProgram::compile(&written(
        &plan,
        smoke.material.as_ref().unwrap(),
    ))
    .unwrap();
    let volume = concordia_render_types::FogVolume {
        density: smoke.density as f32,
        edge_fade: 0.0,
        ..concordia_render_types::FogVolume::default()
    };
    let placement =
        concordia_render_types::FogVolumePlacement::new(Mat4::IDENTITY, &volume).unwrap();
    for at in [Vec3::ZERO, Vec3::new(0.5, -0.5, 0.9)] {
        let (input, fade) = placement
            .shader_in(at, Vec3::new(0.0, 0.0, 10.0), 0.0)
            .unwrap();
        let medium = concordia_material::fog_point(&program, &input, &|_, _| [1.0; 4]);
        let extinction = placement.density * medium.density * fade;
        assert!(
            (extinction - 0.6).abs() < 1e-6,
            "{at}: {extinction} per metre"
        );
    }
}
