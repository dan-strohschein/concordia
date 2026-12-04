//! `WorldEnvironment` (D6): fog becomes `Fog`, sky and ambient light become `Environment`;
//! glow, exposure, tonemapping and adjustments are `NeedsAgent` entries naming M16.

use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;
use concordia_render_types::{Environment, Fog};

use crate::engine::*;
use crate::support::*;

const WORLD: &str = r#"[gd_scene format=3]

[ext_resource type="Texture2D" path="res://sky/dusk.hdr" id="1_sky"]

[sub_resource type="Environment" id="Environment_grove"]
background_mode = 1
background_color = Color(0.55, 0.68, 0.8, 1)
ambient_light_source = 2
ambient_light_color = Color(0.6, 0.65, 0.7, 1)
ambient_light_energy = 0.5
tonemap_mode = 2
glow_enabled = true
glow_intensity = 0.6
adjustment_enabled = true
adjustment_brightness = 1.1
ssao_enabled = true
fog_enabled = true
fog_light_color = Color(0.7, 0.75, 0.8, 1)
fog_density = 0.02
fog_height = 1.0
fog_height_density = 0.5

[sub_resource type="PanoramaSkyMaterial" id="PanoramaSkyMaterial_dusk"]
panorama = ExtResource("1_sky")
energy_multiplier = 2.0

[sub_resource type="Sky" id="Sky_dusk"]
sky_material = SubResource("PanoramaSkyMaterial_dusk")

[sub_resource type="Environment" id="Environment_dusk"]
background_mode = 2
sky = SubResource("Sky_dusk")
volumetric_fog_enabled = true
volumetric_fog_density = 0.03
volumetric_fog_albedo = Color(0.9, 0.8, 0.7, 1)
volumetric_fog_anisotropy = 0.4

[node name="Grove" type="Node3D"]

[node name="WorldEnvironment" type="WorldEnvironment" parent="."]
environment = SubResource("Environment_grove")

[node name="Dusk" type="WorldEnvironment" parent="."]
environment = SubResource("Environment_dusk")
"#;

#[test]
fn world_environment_fog_maps_and_glow_reported() {
    let p = Project::new();
    p.bytes("sky/dusk.hdr", b"#?RADIANCE fixture");
    p.write("scenes/grove.tscn", WORLD);
    let doc = p.read();
    let grove = scene(&doc, "scenes/grove.tscn");
    let entries = &doc.report.entries;
    let IxComponent::Environment(env) = component(node(grove, "WorldEnvironment"), "Environment")
    else {
        unreachable!()
    };
    let fog = env.fog.as_ref().expect("fog maps");
    assert_eq!(fog.density, 0.02);
    assert_eq!(fog.base_height, 1.0);
    assert_eq!(fog.anisotropy, 0.0, "Godot's depth fog scatters evenly");
    let linear = |c: f64| ((c + 0.055) / 1.055).powf(2.4);
    assert!(near(fog.albedo[0], linear(0.7)), "sRGB → linear: {fog:?}");
    let sky = env.sky.as_ref().expect("ambient light maps");
    assert_eq!(sky.panorama, None);
    assert_eq!(sky.energy, 0.5);
    assert!(!sky.background, "a colour background is not the sky");
    for feature in [
        "glow_enabled",
        "tonemap_mode",
        "adjustment_enabled",
        "ssao_enabled",
    ] {
        assert_reported(
            entries,
            "WorldEnvironment",
            &format!("environment/{feature}"),
            Severity::NeedsAgent,
        );
        let e = entries
            .iter()
            .find(|e| e.feature == format!("environment/{feature}"))
            .unwrap();
        assert!(e.message.contains("M16"), "{}", e.message);
    }
    assert_reported(
        entries,
        "WorldEnvironment",
        "environment/fog_height_density",
        Severity::Approximated,
    );
    assert_reported(
        entries,
        "WorldEnvironment",
        "environment/background_color",
        Severity::Approximated,
    );

    let IxComponent::Environment(dusk) = component(node(grove, "Dusk"), "Environment") else {
        unreachable!()
    };
    let sky = dusk.sky.as_ref().unwrap();
    assert_eq!(
        sky.panorama.as_ref().map(IxId::as_str),
        Some("godot:res://sky/dusk.hdr")
    );
    assert_eq!(sky.energy, 2.0);
    let panorama = doc
        .assets
        .iter()
        .find(|a| a.id.as_str() == "godot:res://sky/dusk.hdr")
        .expect("the panorama is a document asset");
    assert_eq!(panorama.kind, IxAssetKind::Image);
    assert_eq!(panorama.generate_lods, None, "LODs are for models");
    assert!(sky.background);
    let fog = dusk.fog.as_ref().expect("volumetric fog maps");
    assert_eq!((fog.density, fog.anisotropy), (0.03, 0.4));

    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let s = read_scene(&plan, "grove");
    let world = entity(&s, "WorldEnvironment");
    let fog: Fog = get(world, "Fog");
    fog.validate().unwrap();
    assert_eq!(fog.density, 0.02);
    assert_eq!(fog.base_height, 1.0);
    let env: Environment = get(world, "Environment");
    assert!(!env.skybox);
    assert!(env.intensity > 0.0);
    let dusk: Environment = get(entity(&s, "Dusk"), "Environment");
    assert!(dusk.skybox);
    let nits = 2.0 * concordia_interchange::lower::UNITLESS_LUX / std::f64::consts::PI;
    assert!(
        (f64::from(dusk.intensity) / nits - 1.0).abs() < 1e-4,
        "the panorama's energy scales its brightness: {}",
        dusk.intensity
    );
    assert_eq!(
        path_of(&plan, &dusk.map),
        format!("{DEST}/assets/sky/dusk.hdr")
    );
    let fog: Fog = get(entity(&s, "Dusk"), "Fog");
    assert_eq!(fog.anisotropy, 0.4);
}

#[test]
fn world_environment_fog_maps_default_density() {
    let p = Project::new();
    p.write(
        "scenes/mist.tscn",
        "[gd_scene format=3]\n\n[sub_resource type=\"Environment\" id=\"Environment_mist\"]\n\
         fog_enabled = true\n\n[node name=\"Mist\" type=\"Node3D\"]\n\n\
         [node name=\"Env\" type=\"WorldEnvironment\" parent=\".\"]\n\
         environment = SubResource(\"Environment_mist\")\n",
    );
    let doc = p.read();
    let IxComponent::Environment(env) =
        component(node(scene(&doc, "scenes/mist.tscn"), "Env"), "Environment")
    else {
        unreachable!()
    };
    let fog = env.fog.as_ref().expect("fog maps");
    assert!(
        near(fog.density, 0.01),
        "Godot 4.7's fog_density default: {fog:?}"
    );
}
