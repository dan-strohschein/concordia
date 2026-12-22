//! M21 21.44: the environment lighting controls' parameter evaluation: height fog density and
//! opacity by height and distance (exponential and depth), how much reaches the sky, the
//! volumetric switch, cascade split placement and blending, and the ambient light's SH terms.

use std::f32::consts::PI;

use concordia_core::math::Vec3;
use concordia_render_types::{
    AmbientLight, AmbientSource, CascadeDistribution, CascadeSettings, Fog, FogFalloff, HeightFog,
    lower_hemisphere_sh, uniform_sh, volumetric_fog,
};

const Y0: f32 = 0.282_095;
const Y1: f32 = 0.488_603;

fn close(a: f32, b: f32, eps: f32) -> bool {
    (a - b).abs() <= eps * b.abs().max(1.0)
}

fn fog() -> HeightFog {
    HeightFog {
        density: 0.05,
        height_falloff: 0.5,
        base_height: 2.0,
        ..HeightFog::default()
    }
}

#[test]
fn height_fog_thins_exponentially_above_its_base() {
    let f = fog();
    assert!(close(f.density_at(2.0), 0.05, 1e-5));
    assert!(close(f.density_at(4.0), 0.05 * (-1.0f32).exp(), 1e-4));
    assert!(f.density_at(0.0) > f.density_at(2.0), "thicker below");
}

#[test]
fn level_rays_hide_by_beer_lambert_and_rising_rays_less() {
    let f = fog();
    let eye = Vec3::new(0.0, 2.0, 0.0);
    // A level ray at the base sees constant density: 1 − e^(−σ d).
    let level = f.opacity(eye, Vec3::X, 20.0);
    assert!(close(level, 1.0 - (-0.05f32 * 20.0).exp(), 1e-3), "{level}");
    let up = Vec3::new(1.0, 1.0, 0.0).normalize();
    assert!(
        f.opacity(eye, up, 20.0) < level,
        "rising rays leave the fog"
    );
    assert!(f.opacity(eye, Vec3::X, 40.0) > level, "farther hides more");
    assert_eq!(f.opacity(eye, Vec3::X, 0.0), 0.0);
}

#[test]
fn start_distance_and_max_opacity_bound_the_fog() {
    let eye = Vec3::new(0.0, 2.0, 0.0);
    let started = HeightFog {
        start_distance: 10.0,
        ..fog()
    };
    assert_eq!(started.opacity(eye, Vec3::X, 9.0), 0.0);
    let expected = 1.0 - (-0.05f32 * 10.0).exp();
    assert!(close(started.opacity(eye, Vec3::X, 20.0), expected, 1e-3));
    let capped = HeightFog {
        max_opacity: 0.3,
        ..fog()
    };
    assert!(close(capped.opacity(eye, Vec3::X, 1.0e4), 0.3, 1e-5));
    // The froxel volume's reach pushes the start out, never in.
    assert!(close(
        started.opacity_from(eye, Vec3::X, 20.0, 5.0),
        expected,
        1e-3
    ));
    assert_eq!(started.opacity_from(eye, Vec3::X, 20.0, 25.0), 0.0);
}

#[test]
fn depth_fog_ramps_from_begin_to_end_by_its_curve() {
    let f = HeightFog {
        falloff: FogFalloff::Depth {
            begin: 10.0,
            end: 110.0,
            curve: 2.0,
        },
        max_opacity: 0.8,
        ..fog()
    };
    let eye = Vec3::new(0.0, 50.0, 0.0);
    assert_eq!(f.opacity(eye, Vec3::X, 5.0), 0.0);
    assert!(close(f.opacity(eye, Vec3::X, 60.0), 0.25 * 0.8, 1e-5));
    assert!(close(f.opacity(eye, Vec3::X, 500.0), 0.8, 1e-5));
    assert!(f.validate().is_ok());
    let backwards = HeightFog {
        falloff: FogFalloff::Depth {
            begin: 10.0,
            end: 5.0,
            curve: 1.0,
        },
        ..fog()
    };
    assert!(backwards.validate().is_err());
}

#[test]
fn sky_affect_scales_only_the_sky() {
    let f = HeightFog {
        sky_affect: 0.25,
        falloff: FogFalloff::Depth {
            begin: 0.0,
            end: 10.0,
            curve: 1.0,
        },
        ..fog()
    };
    let eye = Vec3::ZERO;
    let ground = f.sample(eye, Vec3::X, 100.0, (0.0, None, Vec3::ZERO));
    let sky = f.sample(eye, Vec3::X, f32::INFINITY, (0.0, None, Vec3::ZERO));
    assert!(close(ground.opacity, 1.0, 1e-5));
    assert!(close(sky.opacity, 0.25, 1e-5));
    let seen = sky.apply(Vec3::ZERO);
    assert!(close(seen.x, 0.25 * sky.color.x, 1e-5));
}

#[test]
fn inscattering_brightens_toward_the_sun() {
    let f = HeightFog {
        inscattering_color: [0.5, 0.5, 0.5],
        intensity: 100.0,
        directional_inscattering: [200.0, 100.0, 0.0],
        directional_exponent: 4.0,
        ..fog()
    };
    let away = f.inscattering(Vec3::X, Some(-Vec3::X));
    assert_eq!(away, Vec3::splat(50.0));
    let toward = f.inscattering(Vec3::X, Some(Vec3::X));
    assert_eq!(toward, Vec3::new(250.0, 150.0, 50.0));
    assert_eq!(f.inscattering(Vec3::X, None), Vec3::splat(50.0));
}

#[test]
fn bad_height_fog_values_are_refused_by_name() {
    for (bad, field) in [
        (
            HeightFog {
                density: -1.0,
                ..fog()
            },
            "density",
        ),
        (
            HeightFog {
                sky_affect: 2.0,
                ..fog()
            },
            "sky_affect",
        ),
        (
            HeightFog {
                max_opacity: f32::NAN,
                ..fog()
            },
            "max_opacity",
        ),
        (
            HeightFog {
                inscattering_color: [-1.0, 0.0, 0.0],
                ..fog()
            },
            "inscattering_color",
        ),
    ] {
        let why = bad.validate().unwrap_err();
        assert!(why.contains(field), "{why}");
    }
}

#[test]
fn height_fog_switches_the_volumetric_fog() {
    let froxel = Fog::default();
    assert!(
        volumetric_fog(Some(&froxel), None).is_some(),
        "no height fog: Fog decides"
    );
    let off = HeightFog::default();
    assert!(!off.volumetric);
    assert!(volumetric_fog(Some(&froxel), Some(&off)).is_none());
    let on = HeightFog {
        volumetric: true,
        ..off
    };
    assert!(volumetric_fog(Some(&froxel), Some(&on)).is_some());
    assert!(volumetric_fog(None, Some(&on)).is_none());
}

#[test]
fn cascades_split_by_lambda_exponent_or_fractions() {
    let default = CascadeSettings::default();
    let lambda = default.split_distances(0.1, 60.0);
    assert_eq!(lambda.len(), 3);
    assert!(close(lambda[2], 60.0, 1e-5));

    let exponent = CascadeSettings {
        cascades: 3,
        distribution: Some(CascadeDistribution::Exponent(2.0)),
        ..default.clone()
    };
    // Weights 1, 2, 4 of 7 over [0, 70].
    let d = exponent.split_distances(0.0, 70.0);
    assert!(close(d[0], 10.0, 1e-5) && close(d[1], 30.0, 1e-5) && close(d[2], 70.0, 1e-5));
    let uniform = CascadeSettings {
        distribution: Some(CascadeDistribution::Exponent(1.0)),
        ..exponent.clone()
    };
    let u = uniform.split_distances(0.0, 60.0);
    assert!(close(u[0], 20.0, 1e-5) && close(u[1], 40.0, 1e-5));

    let fractions = CascadeSettings {
        cascades: 4,
        distribution: Some(CascadeDistribution::Fractions(vec![0.1, 0.2, 0.5])),
        ..default.clone()
    };
    let f = fractions.split_distances(0.0, 100.0);
    assert_eq!(f.len(), 4);
    for (got, want) in f.iter().zip([10.0, 20.0, 50.0, 100.0]) {
        assert!(close(*got, want, 1e-5), "{f:?}");
    }
    assert!(fractions.validate().is_ok());
}

#[test]
fn bad_distributions_and_blends_are_refused() {
    let base = CascadeSettings::default();
    for bad in [
        CascadeSettings {
            distribution: Some(CascadeDistribution::Exponent(0.0)),
            ..base.clone()
        },
        CascadeSettings {
            distribution: Some(CascadeDistribution::Fractions(vec![0.5, 0.2])),
            ..base.clone()
        },
        CascadeSettings {
            cascades: 4,
            distribution: Some(CascadeDistribution::Fractions(vec![0.2])),
            ..base.clone()
        },
        CascadeSettings {
            transition: 0.6,
            ..base.clone()
        },
        CascadeSettings {
            softness: -1.0,
            ..base.clone()
        },
    ] {
        assert!(bad.validate().is_err(), "{bad:?}");
    }
}

#[test]
fn cascades_blend_over_their_transition_fraction() {
    let none = CascadeSettings::default();
    assert_eq!(none.blend_start(10.0, 30.0), 30.0, "no blending by default");
    let blended = CascadeSettings {
        transition: 0.1,
        ..none
    };
    assert!(close(blended.blend_start(10.0, 30.0), 28.0, 1e-6));
}

#[test]
fn uniform_and_lower_hemisphere_sh_integrate_to_irradiance() {
    // A uniform sky of radiance L gives E = π L: sh[0] · Y0 = π L.
    let sh = uniform_sh([1.0, 2.0, 0.0]);
    assert!(close(sh[0][0] * Y0, PI, 1e-5));
    assert!(close(sh[0][1] * Y0, 2.0 * PI, 1e-5));
    assert!(sh[1..].iter().all(|c| *c == [0.0; 3]));
    // Light from below only: a floor facing down gets π L, a ceiling facing up none.
    let low = lower_hemisphere_sh([1.0; 3]);
    let down = low[0][0] * Y0 - low[1][0] * Y1; // n = −y; Y_1,-1 ∝ y.
    let up = low[0][0] * Y0 + low[1][0] * Y1;
    assert!(close(down, PI, 0.1), "{down}");
    assert!(up.abs() < 0.2 * PI, "{up}");
}

#[test]
fn ambient_sources_blend_sky_and_colour() {
    let mut sky = [[0.0; 3]; 9];
    sky[0] = [2.0, 2.0, 2.0];
    sky[3] = [1.0, 0.0, 0.0];
    let upper = sky;
    let default = AmbientLight::default();
    assert!(default.is_default());
    assert_eq!(
        default.irradiance_sh(&sky, &upper, 3.0)[0],
        [6.0; 3],
        "sky × intensity"
    );

    let color = AmbientLight {
        source: AmbientSource::Color,
        color: [0.5, 0.0, 0.0],
        intensity: Some(2.0),
        ..default.clone()
    };
    let c = color.irradiance_sh(&sky, &upper, 3.0);
    assert_eq!(
        c[0],
        uniform_sh([1.0, 0.0, 0.0])[0],
        "colour × own intensity"
    );
    assert_eq!(c[3], [0.0; 3], "the sky's direction is gone");

    let half = AmbientLight {
        sky_contribution: 0.5,
        color: [1.0; 3],
        tint: [1.0, 0.0, 1.0],
        ..default.clone()
    };
    let h = half.irradiance_sh(&sky, &upper, 1.0);
    let flat = uniform_sh([0.5; 3])[0][0];
    assert!(close(h[0][0], 1.0 + flat, 1e-5));
    assert!(close(h[0][1], flat, 1e-5), "the tint scales the sky only");
    assert_eq!(half.specular_scale(4.0), [4.0, 0.0, 4.0]);

    let off = AmbientLight {
        source: AmbientSource::Disabled,
        ..default
    };
    assert!(
        off.irradiance_sh(&sky, &upper, 1.0)
            .iter()
            .all(|c| *c == [0.0; 3])
    );
}

#[test]
fn a_lower_hemisphere_colour_replaces_the_sky_below_the_horizon() {
    let sky = uniform_sh([1.0; 3]);
    let mut upper = [[0.0; 3]; 9];
    upper[0] = sky[0].map(|v| v / 2.0);
    let ground = AmbientLight {
        lower_hemisphere: Some([0.2, 0.1, 0.0]),
        ..AmbientLight::default()
    };
    let sh = ground.irradiance_sh(&sky, &upper, 1.0);
    let low = lower_hemisphere_sh([0.2, 0.1, 0.0]);
    assert!(close(sh[0][0], upper[0][0] + low[0][0], 1e-5));
    assert!(close(sh[1][1], low[1][1], 1e-5));
    assert!(
        AmbientLight {
            sky_contribution: 2.0,
            ..ground
        }
        .validate()
        .is_err()
    );
}
