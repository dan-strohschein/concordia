//! Light units (M21 21.101, ADR-0536): a unitless energy lights a white surface facing the light
//! 1 m away as a unit sun does, for every light type. The rows are Godot 4.6.3's own readings.

mod common;

use std::path::Path;

use common::*;
use concordia_interchange::*;
use concordia_render_types::{
    Camera, DirectionalLight, PointLight, SpotCone, SpotLight, candela, distance_window_pow,
};

const DEST: &str = "imported/level1";
const SCENE: &str = "imported/level1/scenes/godot-level.scene.ron";

/// What a unit-check row's light is.
#[derive(Clone, Copy)]
enum Kind {
    Sun,
    Omni,
    Spot,
}

/// One row of Godot's unit check: the light, its energy, range, attenuation, the distance to the
/// surface and the white surface's linear value ÷ (energy × linear colour) Godot displayed.
struct Row(Kind, f64, f64, f64, f32, f64);

/// Godot 4.6.3 (tonemap Linear, no shadows); the sun row is at N·L 0.4320.
const ROWS: [Row; 13] = [
    Row(Kind::Sun, 0.6, 0.0, 0.0, 0.0, 0.4318),
    Row(Kind::Omni, 1.7714, 16.0, 0.6, 1.0, 0.9999),
    Row(Kind::Omni, 1.7714, 16.0, 0.6, 2.5, 0.5764),
    Row(Kind::Omni, 1.4644, 5.0, 1.0, 1.0, 0.9963),
    Row(Kind::Omni, 1.4644, 5.0, 1.0, 2.5, 0.3514),
    Row(Kind::Omni, 2.3668, 7.0, 1.0, 1.0, 0.9985),
    Row(Kind::Omni, 2.3668, 7.0, 1.0, 2.5, 0.3870),
    Row(Kind::Omni, 2.8467, 11.0, 1.0, 1.0, 0.9997),
    Row(Kind::Omni, 2.8467, 11.0, 1.0, 2.5, 0.3976),
    Row(Kind::Spot, 6.4549, 12.0, 1.0, 1.0, 0.9997),
    Row(Kind::Spot, 6.4549, 12.0, 1.0, 2.5, 0.3982),
    Row(Kind::Spot, 7.5912, 11.0, 1.0, 1.0, 0.9998),
    Row(Kind::Spot, 7.5912, 11.0, 1.0, 2.5, 0.3978),
];
const SUN_N_DOT_L: f32 = 0.4320;

/// A Godot light of `row` as the importer writes it.
fn light(row: &Row) -> IxComponent {
    let Row(kind, energy, range, att, ..) = *row;
    let kind = match kind {
        Kind::Sun => IxLightKind::Directional,
        Kind::Omni => IxLightKind::Point { range },
        Kind::Spot => IxLightKind::Spot {
            range,
            inner_angle: 0.0,
            outer_angle: 0.65,
        },
    };
    IxComponent::Light(IxLight {
        kind,
        color: [1.0; 3],
        intensity: IxLightIntensity {
            value: energy,
            unit: IxLightUnit::Unitless {
                source_pipeline: "godot-energy".into(),
            },
        },
        shadows: false,
        angular_radius: 0.0,
        shadow: None,
        falloff_exponent: matches!(row.0, Kind::Omni | Kind::Spot).then_some(att),
        angle_attenuation: matches!(row.0, Kind::Spot).then_some(1.0),
        indirect_scale: 1.0,
        specular_scale: 1.0,
        volumetric_scale: 1.0,
    })
}

/// The lowered light's engine component, and the plan's report.
fn lowered(row: &Row) -> (serde_json::Value, ImportReport) {
    let mut d = doc();
    d.scenes.push(scene(
        "godot:level",
        vec![with(node("lamp", None), light(row))],
    ));
    let plan = lower(&d, &opts(DEST, Path::new("/src"))).unwrap();
    let s = concordia_scene::read_scene(text(&plan, SCENE), &registry()).unwrap();
    let e = &s.entities[0];
    let name = match row.0 {
        Kind::Sun => "DirectionalLight",
        Kind::Omni => "PointLight",
        Kind::Spot => "SpotLight",
    };
    let value = e.components[name].to_json().unwrap();
    (value, plan.report)
}

/// Illuminance (lux) on a surface facing the lowered light at the row's distance (on the axis).
fn illuminance(row: &Row, c: serde_json::Value) -> f32 {
    let d2 = row.4 * row.4;
    match row.0 {
        Kind::Sun => {
            let sun: DirectionalLight = serde_json::from_value(c).unwrap();
            sun.illuminance_lux * SUN_N_DOT_L
        }
        Kind::Omni => {
            let p: PointLight = serde_json::from_value(c).unwrap();
            candela(p.intensity_lumens) * distance_window_pow(d2, p.range, p.falloff_exponent)
        }
        Kind::Spot => {
            let s: SpotLight = serde_json::from_value(c).unwrap();
            let cone = SpotCone::of(s.inner_angle, s.outer_angle, s.angle_attenuation);
            candela(s.intensity_lumens)
                * distance_window_pow(d2, s.range, s.falloff_exponent)
                * cone.attenuation(1.0)
        }
    }
}

/// The camera a Godot environment with no camera attributes lowers to.
fn unit_camera() -> Camera {
    Camera {
        exposure_ev100: unitless_ev100() as f32,
        ..Camera::default()
    }
}

#[test]
fn every_unit_check_row_matches_godot_within_one_percent() {
    let exposure = unit_camera().exposure();
    for row in &ROWS {
        let (c, report) = lowered(row);
        // A white Lambert surface: radiance E / π, displayed through the unit camera.
        let shown = illuminance(row, c) / std::f32::consts::PI * exposure;
        let ratio = f64::from(shown) / row.1;
        assert!(
            (ratio / row.5 - 1.0).abs() < 0.01,
            "energy {} at {} m: engine {ratio:.4}, Godot {}",
            row.1,
            row.4,
            row.5
        );
        assert!(
            !report
                .entries
                .iter()
                .any(|e| e.severity != Severity::Info && e.category == ReportCategory::Light),
            "a unitless energy converts exactly: {:?}",
            report.entries
        );
    }
}

#[test]
fn a_unit_omni_at_one_metre_lights_as_a_unit_sun() {
    let omni = Row(Kind::Omni, 1.0, 1.0e6, 2.0, 1.0, 1.0);
    let (c, report) = lowered(&omni);
    let lux = illuminance(&omni, c);
    assert!(
        (f64::from(lux) / UNITLESS_LUX - 1.0).abs() < 1e-4,
        "{lux} lux"
    );
    assert!((UNITLESS_LUMENS / (4.0 * std::f64::consts::PI * UNITLESS_LUX) - 1.0).abs() < 1e-12);
    let entry = report
        .entries
        .iter()
        .find(|e| e.feature == "intensity_unit")
        .expect("the conversion is noted");
    assert_eq!(entry.severity, Severity::Info);
    assert!(entry.message.contains("godot-energy"), "{}", entry.message);
}

#[test]
fn the_unit_exposure_displays_a_white_surface_under_a_unit_sun_as_one() {
    assert!(
        (unitless_ev100() - 14.695).abs() < 1e-3,
        "{}",
        unitless_ev100()
    );
    let nits = UNITLESS_LUX as f32 / std::f32::consts::PI;
    let shown = nits * unit_camera().exposure();
    assert!((shown - 1.0).abs() < 1e-4, "{shown}");
}
