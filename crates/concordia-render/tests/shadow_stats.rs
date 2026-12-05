//! `render.stats.shadows` (M10 10.8): its schema is a reviewed snapshot, every field is
//! documented, and CSM reports its cascades as VSM reports its pages.

mod common;

use common::{M1, Scene, renderer};
use concordia_core::math::{Quat, Vec3};
use concordia_reflect::Reflect;
use concordia_render::shadow::CascadeSettings;
use concordia_render::vsm::{ShadowStats, ShadowTechnique};
use concordia_render::{Camera, DirectionalLight};

/// The schema agents and the editor read `render.stats.shadows` through.
fn schema() -> serde_json::Value {
    concordia_reflect::schema_for(ShadowStats::type_info())
}

#[test]
fn shadow_stats_schema_snapshot() {
    insta::assert_json_snapshot!(schema());
}

/// Every counter says what it counts: an agent explains a frame's shadow cost from these alone.
#[test]
fn every_shadow_stat_is_documented() {
    let schema = schema();
    let properties = schema["properties"].as_object().expect("a struct");
    let undocumented: Vec<&String> = properties
        .iter()
        .filter(|(_, p)| p["description"].as_str().is_none_or(str::is_empty))
        .map(|(name, _)| name)
        .collect();
    assert!(undocumented.is_empty(), "undocumented: {undocumented:?}");
}

/// A grey floor and a cube under a sun of three 1024-texel cascades.
fn yard() -> Scene {
    let mut s = Scene::new();
    let grey = s.material("grey", M1::default());
    s.mesh(
        "plane",
        grey.clone(),
        Vec3::ZERO,
        Quat::IDENTITY,
        Vec3::splat(20.0),
    );
    s.mesh(
        "cube",
        grey,
        Vec3::new(0.0, 0.5, 0.0),
        Quat::IDENTITY,
        Vec3::ONE,
    );
    let sun = s.sun(Vec3::new(-0.4, -1.0, -0.3), 20_000.0);
    s.world
        .insert(
            sun,
            DirectionalLight {
                illuminance_lux: 20_000.0,
                shadows: Some(CascadeSettings {
                    cascades: 3,
                    resolution: 1024,
                    ..CascadeSettings::default()
                }),
                ..Default::default()
            },
        )
        .unwrap();
    s.camera(Vec3::new(0.0, 3.0, 8.0), Vec3::ZERO, Camera::reference());
    s
}

/// CSM reports the cascades it drew and their size; VSM, which draws no cascades, reports none.
#[test]
fn csm_reports_its_cascades() {
    let Some(mut r) = renderer() else { return };
    r.set_shadows(ShadowTechnique::csm);
    yard().render(&mut r, 64, 64);
    let csm = r.stats().shadows;
    assert_eq!(csm.technique, ShadowTechnique::csm);
    assert_eq!((csm.cascades, csm.cascade_resolution), (3, 1024), "{csm:?}");
    r.set_shadows(ShadowTechnique::vsm);
    yard().render(&mut r, 64, 64);
    let vsm = r.stats().shadows;
    if vsm.technique == ShadowTechnique::vsm {
        assert_eq!((vsm.cascades, vsm.cascade_resolution), (0, 0), "{vsm:?}");
    }
}
