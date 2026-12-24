//! `WorldEnvironment` (D6): volumetric fog becomes `Fog`, fog `HeightFog` (which also switches
//! the volumetric fog), sky, background and ambient light `Environment` (M21 21.44);
//! post-processing (glow, tonemapping, adjustments, camera attributes) is `post.rs`'s (M16 16.7c).

use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;
use concordia_render_types::{AmbientSource, Environment, Fog, FogFalloff, HeightFog};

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
fn world_environment_fog_and_sky_map() {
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
    assert!(env.fog.is_none(), "no volumetric fog");
    let fog = env.height_fog.as_ref().expect("fog maps to height fog");
    assert_eq!(fog.density, 0.02);
    // Godot's height fog is the ground layer (M21 21.99): uniform distance fog.
    assert_eq!((fog.base_height, fog.height_falloff), (0.0, 0.0));
    assert_eq!((fog.ground_height, fog.ground_density), (1.0, 0.5));
    assert!(!fog.volumetric);
    let linear = |c: f64| ((c + 0.055) / 1.055).powf(2.4);
    assert!(near(fog.color[0], linear(0.7)), "sRGB → linear: {fog:?}");
    let sky = env.sky.as_ref().expect("the background maps");
    assert_eq!(sky.panorama, None);
    assert_eq!(sky.energy, 1.0, "the background's energy");
    assert!(sky.background, "a custom colour background is drawn");
    let bg = sky.background_color.expect("the custom colour");
    assert!(near(bg[2], linear(0.8)), "{bg:?}");
    let ambient = env.ambient.as_ref().expect("ambient light maps");
    assert_eq!(ambient.source, IxAmbientSource::Color);
    assert_eq!(ambient.energy, 0.5);
    assert!(near(ambient.color[1], linear(0.65)), "{ambient:?}");
    assert_eq!(ambient.tint, bg, "reflections show the background");
    assert!(
        !entries
            .iter()
            .any(|e| e.feature == "environment/fog_height_density"),
        "the ground layer maps exactly"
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
    // Godot's `volumetric_fog_ambient_inject` defaults to 0: no ambient light in the fog.
    assert_eq!(fog.ambient_scale, Some(0.0), "M21 21.111");
    let switch = dusk.height_fog.as_ref().expect("the volumetric switch");
    assert!(switch.volumetric);
    assert_eq!(
        (switch.density, switch.max_opacity),
        (0.0, 0.0),
        "no depth fog"
    );
    assert!(dusk.ambient.is_none(), "the sky's own light");

    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let s = read_scene(&plan, "grove");
    let world = entity(&s, "WorldEnvironment");
    assert!(!world.components.contains_key("Fog"), "no froxel fog");
    let fog: HeightFog = get(world, "HeightFog");
    fog.validate().unwrap();
    assert_eq!(fog.density, 0.02);
    assert_eq!((fog.ground_height, fog.ground_density), (1.0, 0.5));
    assert!(!fog.volumetric);
    let env: Environment = get(world, "Environment");
    env.validate().unwrap();
    assert!(env.skybox);
    assert!(env.background.is_some(), "the custom colour is drawn");
    assert!(env.intensity > 0.0);
    assert_eq!(env.ambient.source, AmbientSource::Color);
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
    let switch: HeightFog = get(entity(&s, "Dusk"), "HeightFog");
    assert!(switch.volumetric, "the froxel fog draws");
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
    let fog = env.height_fog.as_ref().expect("fog maps");
    assert!(
        near(fog.density, 0.01),
        "Godot 4.7's fog_density default: {fog:?}"
    );
    assert_eq!(fog.depth, None, "exponential by default");
    assert_eq!(fog.sky_affect, 1.0);
}

const DEPTH: &str = r#"[gd_scene format=3]

[sub_resource type="Environment" id="Environment_haze"]
background_mode = 0
ambient_light_source = 1
fog_enabled = true
fog_mode = 1
fog_density = 0.6
fog_light_color = Color(1, 1, 1, 1)
fog_light_energy = 0.5
fog_sun_scatter = 0.25
fog_sky_affect = 0.3
fog_depth_begin = 5.0
fog_depth_end = 80.0
fog_depth_curve = 2.0
fog_aerial_perspective = 0.5

[node name="Haze" type="Node3D"]

[node name="Env" type="WorldEnvironment" parent="."]
environment = SubResource("Environment_haze")
"#;

/// Depth fog, sun scatter and sky affect (M21 21.44): Godot's depth mode is height fog with a
/// depth ramp whose opacity peaks at `fog_density`; ambient light switched off is `Disabled`.
#[test]
fn world_environment_depth_fog_and_disabled_ambient_map() {
    let p = Project::new();
    p.write("scenes/haze.tscn", DEPTH);
    let doc = p.read();
    let IxComponent::Environment(env) =
        component(node(scene(&doc, "scenes/haze.tscn"), "Env"), "Environment")
    else {
        unreachable!()
    };
    let fog = env.height_fog.as_ref().expect("depth fog maps");
    assert_eq!(fog.depth, Some([5.0, 80.0, 2.0]));
    assert_eq!(fog.density, 0.0, "depth fog has no exponential density");
    assert_eq!(fog.max_opacity, 0.6, "fog_density is how much it hides");
    assert_eq!(
        (fog.energy, fog.sun_scatter, fog.sky_affect),
        (0.5, 0.25, 0.3)
    );
    let ambient = env.ambient.as_ref().expect("disabled ambient maps");
    assert_eq!(ambient.source, IxAmbientSource::Disabled);
    assert_eq!(
        fog.sky_color_blend, 0.0,
        "Godot blends only over a sky background"
    );
    assert!(
        !doc.report
            .entries
            .iter()
            .any(|e| e.feature == "environment/fog_aerial_perspective")
    );

    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let s = read_scene(&plan, "haze");
    let fog: HeightFog = get(entity(&s, "Env"), "HeightFog");
    fog.validate().unwrap();
    assert_eq!(
        fog.falloff,
        FogFalloff::Depth {
            begin: 5.0,
            end: 80.0,
            curve: 2.0
        }
    );
    assert!(fog.directional_inscattering[0] > 0.0, "sun scatter");
    let env: Environment = get(entity(&s, "Env"), "Environment");
    assert!(!env.skybox, "the clear colour shows, no sky");
    assert_eq!(
        env.ambient.source,
        AmbientSource::Disabled,
        "no ambient light"
    );
}

const SUN: &str = r#"[gd_scene format=3]

[node name="Day" type="Node3D"]

[node name="Sun" type="DirectionalLight3D" parent="."]
shadow_enabled = true
light_angular_distance = 1.0
shadow_blur = 2.5
directional_shadow_mode = 2
directional_shadow_split_1 = 0.05
directional_shadow_split_2 = 0.15
directional_shadow_split_3 = 0.4
directional_shadow_blend_splits = true
directional_shadow_max_distance = 150.0

[node name="Plain" type="DirectionalLight3D" parent="."]
shadow_enabled = true

[node name="Moon" type="DirectionalLight3D" parent="."]
shadow_enabled = true
directional_shadow_mode = 0
"#;

/// A `DirectionalLight3D`'s angular size, blur and cascade splits (M21 21.44) reach the sun's
/// `angular_radius` and `shadows`; a light setting none keeps the engine's cascades.
#[test]
fn directional_light_softness_and_splits_map() {
    let p = Project::new();
    p.write("scenes/day.tscn", SUN);
    let doc = p.read();
    let day = scene(&doc, "scenes/day.tscn");
    let IxComponent::Light(sun) = component(node(day, "Sun"), "Light") else {
        unreachable!()
    };
    assert!(
        near(sun.angular_radius, 0.5f64.to_radians()),
        "half the diameter"
    );
    let shadow = sun.shadow.as_ref().expect("the cascades map");
    assert_eq!(shadow.cascades, Some(4));
    assert_eq!(shadow.split_fractions, Some(vec![0.05, 0.15, 0.4]));
    assert_eq!(shadow.max_distance, Some(150.0));
    assert_eq!((shadow.transition, shadow.softness), (0.1, 2.5));
    let IxComponent::Light(plain) = component(node(day, "Plain"), "Light") else {
        unreachable!()
    };
    assert_eq!(plain.shadow, None, "the engine's cascades");
    let IxComponent::Light(moon) = component(node(day, "Moon"), "Light") else {
        unreachable!()
    };
    let moon = moon.shadow.as_ref().unwrap();
    assert_eq!(
        (moon.cascades, moon.split_fractions.clone()),
        (Some(1), Some(vec![]))
    );

    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let s = read_scene(&plan, "day");
    let light: concordia_render_types::DirectionalLight =
        get(entity(&s, "Sun"), "DirectionalLight");
    let cascades = light.shadows.expect("shadows on");
    cascades.validate().unwrap();
    assert_eq!(cascades.cascades, 4);
    assert_eq!(cascades.softness, 2.5);
    let splits = cascades.split_distances(0.0, 150.0);
    assert!(near(f64::from(splits[0]), 7.5), "{splits:?}");
    assert!((light.angular_radius - 0.5f32.to_radians()).abs() < 1e-6);
    let plain: concordia_render_types::DirectionalLight =
        get(entity(&s, "Plain"), "DirectionalLight");
    assert_eq!(
        plain.shadows,
        Some(concordia_render_types::CascadeSettings::default())
    );
}

/// Godot's `fog_sky_affect` (class reference: 1 lets the fog fully obscure the sky, 0 leaves it
/// alone) applies to a custom-colour background too (M21 21.101, the Godot sample's pale
/// background): at infinity the exponential fog hides the whole background at sky affect 1, half
/// of it at 0.5, so what shows is the fog's colour mixed in by that share.
#[test]
fn a_colour_background_is_fogged_by_its_sky_affect() {
    for (affect, line) in [(1.0f32, ""), (0.5, "fog_sky_affect = 0.5\n")] {
        let p = Project::new();
        p.write(
            "scenes/grove.tscn",
            &format!(
                "[gd_scene format=3]\n\n[sub_resource type=\"Environment\" id=\"Env\"]\n\
                 background_mode = 1\nbackground_color = Color(0.55, 0.68, 0.8, 1)\n\
                 fog_enabled = true\nfog_light_color = Color(0.7, 0.75, 0.8, 1)\n\
                 fog_density = 0.02\n{line}\n[node name=\"Grove\" type=\"Node3D\"]\n\n\
                 [node name=\"World\" type=\"WorldEnvironment\" parent=\".\"]\n\
                 environment = SubResource(\"Env\")\n"
            ),
        );
        let doc = p.read();
        let plan = p.lower(&doc);
        let s = read_scene(&plan, "grove");
        let world = entity(&s, "World");
        let fog: HeightFog = get(world, "HeightFog");
        let env: Environment = get(world, "Environment");
        let background = glam::Vec3::from_array(env.background.expect("the colour is drawn"));
        let dir = glam::Vec3::new(0.0, 0.2, -1.0).normalize();
        let f = fog.sample(
            glam::Vec3::new(0.0, 1.7, 0.0),
            dir,
            f32::INFINITY,
            (0.0, None, glam::Vec3::ZERO),
        );
        assert!((f.opacity - affect).abs() < 1e-5, "{affect}: {f:?}");
        let seen = background * (1.0 - f.opacity) + f.color * f.opacity;
        let fog_nits = glam::Vec3::from_array(fog.inscattering_color) * fog.intensity;
        let want = background.lerp(fog_nits, affect);
        assert!(
            (seen - want).abs().max_element() < 1e-3 * want.max_element(),
            "{affect}: {seen} vs {want}"
        );
        // The fog is paler than the background: its red share rises.
        assert!(seen.x / seen.z > background.x / background.z);
    }
}

const BIASED: &str = r#"[gd_scene format=3]

[sub_resource type="Environment" id="Environment_mist"]
volumetric_fog_enabled = true
volumetric_fog_ambient_inject = 0.15

[node name="Day" type="Node3D"]

[node name="Sun" type="DirectionalLight3D" parent="."]
shadow_enabled = true
shadow_bias = 0.05
shadow_normal_bias = 0.1

[node name="Mist" type="WorldEnvironment" parent="."]
environment = SubResource("Environment_mist")
"#;

/// M21 21.111 (the reference port's sun and fog): Godot's `shadow_bias` 0.05 and
/// `shadow_normal_bias` 0.1 are 0.5 and 0.05 of its defaults (0.1, 2.0; class reference), so
/// the sun's cascades take 0.5 × and 0.05 × the engine's default biases (0.02 → 0.01 m, 1.5 →
/// 0.075 texels); `volumetric_fog_ambient_inject` 0.15 scales the ambient light the froxel fog
/// scatters (the engine's `Fog.ambient_scale`, Unreal's static lighting scattering intensity).
/// Before: both biases and the ambient inject were reported Dropped, the fog took ambient at 1.
#[test]
fn sun_shadow_biases_and_fog_ambient_inject_map() {
    let p = Project::new();
    p.write("scenes/day.tscn", BIASED);
    let doc = p.read();
    let day = scene(&doc, "scenes/day.tscn");
    let IxComponent::Light(sun) = component(node(day, "Sun"), "Light") else {
        unreachable!()
    };
    let shadow = sun
        .shadow
        .as_ref()
        .expect("the biases make sun shadow settings");
    assert_eq!(shadow.depth_bias_scale, Some(0.5));
    assert!(near(shadow.normal_bias_scale.unwrap(), 0.05));
    let entries = &doc.report.entries;
    for key in [
        "shadow_bias",
        "shadow_normal_bias",
        "volumetric_fog_ambient_inject",
    ] {
        assert!(
            !entries
                .iter()
                .any(|e| e.message.contains(key) && e.severity != Severity::Info),
            "{key} is mapped: {entries:#?}"
        );
    }
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let s = read_scene(&plan, "day");
    let light: concordia_render_types::DirectionalLight =
        get(entity(&s, "Sun"), "DirectionalLight");
    let cascades = light.shadows.expect("shadows on");
    cascades.validate().unwrap();
    let base = concordia_render_types::CascadeSettings::default();
    assert!((cascades.depth_bias - base.depth_bias * 0.5).abs() < 1e-6);
    assert!((cascades.normal_bias - base.normal_bias * 0.05).abs() < 1e-6);
    let fog: concordia_render_types::Fog = get(entity(&s, "Mist"), "Fog");
    fog.validate().unwrap();
    assert!((fog.ambient_scale - 0.15).abs() < 1e-6, "{fog:?}");
}
