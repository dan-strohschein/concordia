//! M21 21.117: canonical text omits a field at its default (Unreal leaves properties equal to the
//! class default unsaved; Godot leaves properties at their default out of `.tscn`), so fields
//! added since the M6 pins don't grow every scene, and the omitted text reads back as the value.

use concordia_render_types::{
    Bloom, DirectionalLight, Fog, Grading, HeightFog, PointLight, SpotLight,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::fmt::Debug;

/// `value`'s text has none of `omitted` and reads back as `value`.
fn omits<T: Serialize + DeserializeOwned + PartialEq + Debug>(value: &T, omitted: &[&str]) {
    let json = serde_json::to_value(value).unwrap();
    let object = json.as_object().unwrap();
    for field in omitted {
        assert!(
            !object.contains_key(*field),
            "{field} written at its default: {json}"
        );
    }
    assert_eq!(&serde_json::from_value::<T>(json).unwrap(), value);
}

#[test]
fn default_components_omit_their_defaulted_fields() {
    omits(&PointLight::default(), &["falloff_exponent", "scales"]);
    omits(
        &SpotLight::default(),
        &["falloff_exponent", "scales", "angle_attenuation"],
    );
    omits(&DirectionalLight::default(), &["scales"]);
    omits(
        &Bloom::default(),
        &["level_weights", "blend", "luminance_cap", "whole_image"],
    );
    omits(&Grading::default(), &["display"]);
    omits(&Fog::default(), &["ambient_scale"]);
    omits(
        &HeightFog::default(),
        &[
            "ground_height",
            "ground_density",
            "sky_color_blend",
            "volumetric_distance",
            "volumetric_sky_affect",
        ],
    );
}

#[test]
fn changed_fields_are_written_and_read_back() {
    let mut light = PointLight {
        falloff_exponent: 0.5,
        ..PointLight::default()
    };
    light.scales.specular = 0.25;
    let json = serde_json::to_value(&light).unwrap();
    assert_eq!(json["falloff_exponent"], 0.5);
    assert_eq!(json["scales"]["specular"], 0.25);
    assert_eq!(serde_json::from_value::<PointLight>(json).unwrap(), light);
    let mut bloom = Bloom::default();
    bloom.level_weights[2] = 0.0;
    let json = serde_json::to_value(bloom).unwrap();
    assert_eq!(json["level_weights"][2], 0.0);
    assert_eq!(serde_json::from_value::<Bloom>(json).unwrap(), bloom);
}

#[test]
fn an_omitted_field_is_its_default_through_reflection_too() {
    let mut registry = concordia_reflect::TypeRegistry::new();
    concordia_render_types::register_components(&mut registry).unwrap();
    let r = registry.get_by_name("PointLight").unwrap();
    let text = serde_json::to_value(PointLight::default()).unwrap();
    let dynamic = concordia_reflect::DynamicValue::from_json(r.info(), text).unwrap();
    let back = r
        .from_json(serde_json::to_value(&dynamic).unwrap())
        .unwrap();
    let back: PointLight = serde_json::from_value(back.to_json().unwrap()).unwrap();
    assert_eq!(
        back,
        PointLight::default(),
        "falloff 2 and unit scales, not zero"
    );
}
