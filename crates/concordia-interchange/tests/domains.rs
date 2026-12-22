//! Sky and fog materials (interchange 1.26, M21 21.17): the material an `IxSky` names lowers in
//! the Sky domain and onto the `Environment`; an `IxFogVolume` lowers to the engine's `FogVolume`
//! with its material in the Fog domain. Since 1.34 (M21 21.44) an environment's ambient light,
//! background colour and height fog lower too.

mod common;

use std::path::Path;

use common::*;
use concordia_assets::{Material, MaterialDomain};
use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;
use concordia_render_types::{Environment, FogShape, FogVolume};
use serde_json::json;

const DEST: &str = "imported/level1";
const SCENE: &str = "imported/level1/scenes/godot-level.scene.ron";

fn lowered(d: &IxDocument) -> ImportPlan {
    let plan = lower(d, &opts(DEST, Path::new("/src"))).unwrap();
    assert_no_silent_drop(d, &plan);
    plan
}

/// Component `kind` on the entity named `name`.
fn component<T: serde::de::DeserializeOwned>(plan: &ImportPlan, name: &str, kind: &str) -> T {
    let s = concordia_scene::read_scene(text(plan, SCENE), &registry()).unwrap();
    let e = s
        .entities
        .iter()
        .find(|e| e.components["Name"].to_json().unwrap() == json!(name))
        .unwrap_or_else(|| panic!("no entity named {name}"));
    serde_json::from_value(e.components[kind].to_json().unwrap()).unwrap()
}

fn material_of(plan: &ImportPlan, file: &str) -> Material {
    let path = format!("imported/level1/materials/{file}.material.ron");
    concordia_assets::read_material(text(plan, &path)).unwrap()
}

fn level(component: IxComponent, materials: &[&str]) -> IxDocument {
    let mut d = doc();
    for m in materials {
        d.materials.push(material(m, Some(pbr())));
    }
    d.scenes.push(scene(
        "godot:level",
        vec![with(node("Thing", None), component)],
    ));
    d
}

fn sky(material: Option<&str>) -> IxComponent {
    sky_of(material, 2.0)
}

fn sky_of(material: Option<&str>, energy: f64) -> IxComponent {
    IxComponent::Environment(IxEnvironment {
        fog: None,
        sky: Some(IxSky {
            panorama: None,
            color: [1.0; 3],
            energy,
            background: true,
            material: material.map(id),
            background_color: None,
        }),
        post: None,
        post_priority: 0.0,
        ..Default::default()
    })
}

#[test]
fn a_sky_material_lowers_in_the_sky_domain_onto_the_environment() {
    let plan = lowered(&level(sky(Some("mat:sky")), &["mat:sky", "mat:wall"]));
    let env: Environment = component(&plan, "Thing", "Environment");
    let sky = env.material.clone().expect("the sky material");
    assert!(sky.to_string().len() > 6, "{sky}");
    assert!(env.skybox);
    let one = lowered(&level(sky_of(Some("mat:sky"), 1.0), &["mat:sky"]));
    let unit: Environment = component(&one, "Thing", "Environment");
    assert!(unit.intensity > 0.0);
    assert!(
        (env.intensity / unit.intensity - 2.0).abs() < 1e-5,
        "energy scales the sky as it scales a panorama: {} vs {}",
        env.intensity,
        unit.intensity
    );
    assert_eq!(env.sky_material(), Some(&sky));
    assert_eq!(env.lighting_map(), None, "the material lights the scene");
    let m = material_of(&plan, "mat-sky");
    assert_eq!(m.domain, MaterialDomain::Sky);
    m.validate().unwrap();
    assert_eq!(
        material_of(&plan, "mat-wall").domain,
        MaterialDomain::Surface
    );
}

#[test]
fn a_missing_sky_material_is_reported() {
    let plan = lowered(&level(sky(Some("mat:gone")), &[]));
    let env: Environment = component(&plan, "Thing", "Environment");
    assert_eq!(env.material, None);
    assert!(
        plan.report
            .entries
            .iter()
            .any(|e| e.feature == "sky_material"),
        "{:?}",
        plan.report.entries
    );
}

#[test]
fn a_fog_volume_lowers_with_its_material_in_the_fog_domain() {
    let volume = IxFogVolume {
        shape: IxFogShape::Ellipsoid,
        size: [4.0, 2.0, 3.0],
        material: Some(id("mat:mist")),
        density: 0.5,
        edge_fade: 0.25,
    };
    let plan = lowered(&level(IxComponent::FogVolume(volume), &["mat:mist"]));
    let out: FogVolume = component(&plan, "Thing", "FogVolume");
    assert_eq!(out.shape, FogShape::Ellipsoid);
    assert_eq!(out.size, [4.0, 2.0, 3.0]);
    assert_eq!((out.density, out.edge_fade), (0.5, 0.25));
    out.validate().unwrap();
    let m = material_of(&plan, "mat-mist");
    assert_eq!(m.domain, MaterialDomain::Fog);
    m.validate().unwrap();
}

#[test]
fn fog_volume_values_out_of_range_are_clamped_and_reported() {
    let volume = IxFogVolume {
        shape: IxFogShape::Box,
        size: [0.0, 1.0, 1.0],
        material: Some(id("mat:missing")),
        density: -2000.0,
        edge_fade: 3.0,
    };
    let plan = lowered(&level(IxComponent::FogVolume(volume), &[]));
    let out: FogVolume = component(&plan, "Thing", "FogVolume");
    out.validate().unwrap();
    assert_eq!(
        out.material,
        FogVolume::default().material,
        "the built-in fog"
    );
    // A negative density removes fog (since 1.59), down to -1000.
    assert_eq!((out.density, out.edge_fade), (-1000.0, 1.0));
    let features: Vec<_> = plan
        .report
        .entries
        .iter()
        .map(|e| e.feature.as_str())
        .collect();
    assert!(features.contains(&"material"), "{features:?}");
}

/// An environment with ambient light, height fog and a background colour (interchange 1.34, M21
/// 21.44).
fn lit_environment(ambient: Option<IxAmbient>, height_fog: Option<IxHeightFog>) -> IxComponent {
    IxComponent::Environment(IxEnvironment {
        sky: Some(IxSky {
            panorama: None,
            color: [0.1, 0.2, 0.3],
            energy: 1.0,
            background: true,
            material: None,
            background_color: Some([0.1, 0.2, 0.3]),
        }),
        ambient,
        height_fog,
        ..Default::default()
    })
}

#[test]
fn ambient_light_and_a_background_colour_lower_onto_the_environment() {
    use concordia_render_types::AmbientSource;
    let ambient = IxAmbient {
        source: IxAmbientSource::Color,
        color: [1.0, 0.5, 0.0],
        energy: 0.5,
        sky_contribution: 0.0,
        tint: [1.0; 3],
        lower_hemisphere: Some([0.2, 0.1, 0.0]),
    };
    let plan = lowered(&level(lit_environment(Some(ambient), None), &[]));
    let env: Environment = component(&plan, "Thing", "Environment");
    assert_eq!(env.background, Some([0.1, 0.2, 0.3]));
    assert!(env.skybox);
    assert_eq!(env.ambient.source, AmbientSource::Color);
    assert_eq!(env.ambient.color, [1.0, 0.5, 0.0]);
    let nits = env.ambient.intensity.unwrap();
    assert!(
        (nits / env.intensity - 0.5).abs() < 1e-3,
        "the sky's scale per unit of energy: {nits} vs {}",
        env.intensity
    );
    assert_eq!(env.ambient.lower_hemisphere, Some([0.2, 0.1, 0.0]));
    env.validate().unwrap();
    let plain = lowered(&level(lit_environment(None, None), &[]));
    let env: Environment = component(&plain, "Thing", "Environment");
    assert!(env.ambient.is_default(), "no ambient: the sky's light");
}

#[test]
fn ambient_light_without_a_sky_lights_an_environment_that_draws_none() {
    use concordia_render_types::AmbientSource;
    let env = IxComponent::Environment(IxEnvironment {
        ambient: Some(IxAmbient {
            source: IxAmbientSource::Disabled,
            color: [0.0; 3],
            energy: 0.0,
            sky_contribution: 0.0,
            tint: [1.0; 3],
            lower_hemisphere: None,
        }),
        ..Default::default()
    });
    let plan = lowered(&level(env, &[]));
    let env: Environment = component(&plan, "Thing", "Environment");
    assert!(!env.skybox, "no sky drawn");
    assert_eq!(env.ambient.source, AmbientSource::Disabled);
    env.validate().unwrap();
}

#[test]
fn height_fog_lowers_with_its_depth_ramp_sun_scatter_and_volumetric_switch() {
    use concordia_render_types::{FogFalloff, HeightFog};
    let fog = IxHeightFog {
        density: 0.03,
        height_falloff: 0.2,
        base_height: 1.5,
        color: [0.5, 0.6, 0.7],
        energy: 0.01,
        sun_scatter: 0.001,
        start_distance: 2.0,
        max_opacity: 0.8,
        sky_affect: 0.25,
        depth: Some([5.0, 50.0, 2.0]),
        volumetric: true,
        ground_height: 2.0,
        ground_density: 0.05,
        sky_color_blend: 0.15,
        volumetric_distance: Some(96.0),
        volumetric_sky_affect: 0.5,
    };
    let plan = lowered(&level(lit_environment(None, Some(fog.clone())), &[]));
    let h: HeightFog = component(&plan, "Thing", "HeightFog");
    assert_eq!(h.density, 0.03);
    assert_eq!(h.base_height, 1.5);
    assert_eq!(h.inscattering_color, [0.5, 0.6, 0.7]);
    assert!((h.intensity - 318.31).abs() < 0.1, "{}", h.intensity);
    assert!((h.directional_inscattering[0] - 31.831).abs() < 0.01);
    assert_eq!(
        h.falloff,
        FogFalloff::Depth {
            begin: 5.0,
            end: 50.0,
            curve: 2.0
        }
    );
    assert_eq!(
        (h.max_opacity, h.sky_affect, h.volumetric),
        (0.8, 0.25, true)
    );
    // Since 1.69 (M21 21.99): Godot's ground layer, sky blend and the volume's reach and sky affect.
    assert_eq!((h.ground_height, h.ground_density), (2.0, 0.05));
    assert_eq!(h.sky_color_blend, 0.15);
    assert_eq!(h.volumetric_distance, Some(96.0));
    assert_eq!(h.volumetric_sky_affect, 0.5);
    h.validate().unwrap();

    let wild = IxHeightFog {
        density: 50.0,
        depth: Some([10.0, 5.0, 1.0]),
        ..fog
    };
    let plan = lowered(&level(lit_environment(None, Some(wild)), &[]));
    let h: HeightFog = component(&plan, "Thing", "HeightFog");
    assert_eq!(h.density, 10.0, "clamped");
    h.validate().unwrap();
    assert!(
        plan.report
            .entries
            .iter()
            .any(|e| format!("{e:?}").contains("height_fog.density")),
        "{:?}",
        plan.report.entries
    );
}
