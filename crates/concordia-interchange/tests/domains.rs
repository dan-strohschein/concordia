//! Sky and fog materials (interchange 1.26, M21 21.17): the material an `IxSky` names lowers in
//! the Sky domain and onto the `Environment`; an `IxFogVolume` lowers to the engine's `FogVolume`
//! with its material in the Fog domain.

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
        }),
        post: None,
        post_priority: 0.0,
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
        density: -1.0,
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
    assert_eq!((out.density, out.edge_fade), (0.0, 1.0));
    let features: Vec<_> = plan
        .report
        .entries
        .iter()
        .map(|e| e.feature.as_str())
        .collect();
    assert!(features.contains(&"material"), "{features:?}");
}
