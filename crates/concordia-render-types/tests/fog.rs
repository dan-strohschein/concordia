//! The fog medium both renderers use (M9 9.8a2): extinction falling exponentially with height,
//! optical depth along a ray in closed form (and its inverse, for sampling distances), Beer–Lambert
//! transmittance and the Henyey–Greenstein phase function.

use concordia_core::math::Vec3;
use concordia_render_types::Fog;

fn homogeneous(density: f32) -> Fog {
    Fog {
        density,
        height_falloff: 0.0,
        ..Fog::default()
    }
}

fn height(density: f32, falloff: f32, base: f32) -> Fog {
    Fog {
        density,
        height_falloff: falloff,
        base_height: base,
        ..Fog::default()
    }
}

/// Optical depth by the midpoint rule (the closed form's check), summed in f64.
fn integrated(fog: &Fog, origin: Vec3, dir: Vec3, distance: f32) -> f32 {
    let steps = 20_000;
    let dt = distance / steps as f32;
    (0..steps)
        .map(|i| f64::from(fog.extinction_at((origin + dir * ((i as f32 + 0.5) * dt)).y) * dt))
        .sum::<f64>() as f32
}

#[test]
fn defaults_are_valid_and_bad_values_are_refused() {
    assert_eq!(Fog::default().validate(), Ok(()));
    let bad = [
        (
            Fog {
                density: -0.1,
                ..Fog::default()
            },
            "density",
        ),
        (
            Fog {
                density: f32::NAN,
                ..Fog::default()
            },
            "density",
        ),
        (
            Fog {
                albedo: [1.2, 0.5, 0.5],
                ..Fog::default()
            },
            "albedo",
        ),
        (
            Fog {
                anisotropy: 1.0,
                ..Fog::default()
            },
            "anisotropy",
        ),
        (
            Fog {
                height_falloff: -1.0,
                ..Fog::default()
            },
            "height_falloff",
        ),
        (
            Fog {
                base_height: f32::INFINITY,
                ..Fog::default()
            },
            "base_height",
        ),
    ];
    for (fog, word) in bad {
        let err = fog.validate().expect_err(word);
        assert!(err.contains(word), "{word}: {err}");
    }
}

#[test]
fn extinction_falls_exponentially_with_height() {
    let fog = height(0.2, 0.5, 1.0);
    assert!((fog.extinction_at(1.0) - 0.2).abs() < 1e-7);
    assert!((fog.extinction_at(3.0) - 0.2 * (-1.0f32).exp()).abs() < 1e-7);
    assert!((fog.extinction_at(-1.0) - 0.2 * 1.0f32.exp()).abs() < 1e-6);
    assert_eq!(homogeneous(0.3).extinction_at(1e6), 0.3);
    assert!(fog.extinction_at(-1e6).is_finite(), "bounded far below");
}

#[test]
fn optical_depth_is_the_integral_of_extinction() {
    let dirs = [
        Vec3::X,
        Vec3::new(0.3, 0.8, -0.2).normalize(),
        Vec3::new(0.1, -0.6, 0.7).normalize(),
        Vec3::new(1.0, 1e-5, 0.0).normalize(),
    ];
    let origin = Vec3::new(0.5, 2.0, -1.0);
    for fog in [homogeneous(0.15), height(0.4, 0.7, 0.5)] {
        for dir in dirs {
            let closed = fog.optical_depth(origin, dir, 6.0);
            let numeric = integrated(&fog, origin, dir, 6.0);
            assert!(
                (closed - numeric).abs() < 1e-4 * numeric.max(1.0),
                "{fog:?} along {dir}: {closed} vs {numeric}"
            );
        }
    }
}

#[test]
fn optical_depth_to_infinity_is_finite_only_upward_through_height_fog() {
    let fog = height(0.4, 0.5, 0.0);
    let up = fog.optical_depth(Vec3::ZERO, Vec3::Y, f32::INFINITY);
    assert!(
        (up - 0.8).abs() < 1e-6,
        "density / falloff straight up: {up}"
    );
    assert_eq!(
        fog.optical_depth(Vec3::ZERO, Vec3::NEG_Y, f32::INFINITY),
        f32::INFINITY
    );
    assert_eq!(
        homogeneous(0.1).optical_depth(Vec3::ZERO, Vec3::X, f32::INFINITY),
        f32::INFINITY
    );
    assert_eq!(
        homogeneous(0.0).optical_depth(Vec3::ZERO, Vec3::X, f32::INFINITY),
        0.0
    );
}

#[test]
fn transmittance_is_beer_lambert() {
    let fog = homogeneous(0.25);
    for d in [0.0, 1.0, 4.0, 20.0] {
        let t = fog.transmittance(Vec3::ZERO, Vec3::Z, d);
        assert!((t - (-0.25 * d).exp()).abs() < 1e-6, "{d}: {t}");
    }
}

#[test]
fn distance_for_depth_inverts_optical_depth() {
    let origin = Vec3::new(0.0, 1.5, 0.0);
    for fog in [homogeneous(0.3), height(0.5, 0.8, 0.0)] {
        for dir in [
            Vec3::X,
            Vec3::new(0.2, 0.9, 0.1).normalize(),
            Vec3::new(0.0, -0.5, 0.8).normalize(),
        ] {
            for t in [0.01, 0.7, 3.0] {
                let depth = fog.optical_depth(origin, dir, t);
                let back = fog.distance_for_depth(origin, dir, depth).expect("reached");
                assert!(
                    (back - t).abs() < 1e-3 * t.max(1.0),
                    "{fog:?} {dir}: {t} → {back}"
                );
            }
        }
    }
    let thin = height(0.4, 0.5, 0.0);
    assert_eq!(
        thin.distance_for_depth(Vec3::ZERO, Vec3::Y, 1.0),
        None,
        "only 0.8 lies above"
    );
}

#[test]
fn phase_function_is_normalized_and_peaks_forward() {
    for g in [-0.6, 0.0, 0.3, 0.9] {
        let fog = Fog {
            anisotropy: g,
            ..Fog::default()
        };
        let n = 20_000;
        let integral: f32 = (0..n)
            .map(|i| {
                let mu = -1.0 + (i as f32 + 0.5) * 2.0 / n as f32;
                fog.phase(mu) * 2.0 * std::f32::consts::PI * (2.0 / n as f32)
            })
            .sum();
        assert!((integral - 1.0).abs() < 2e-3, "g = {g}: ∫p dω = {integral}");
    }
    let iso = Fog {
        anisotropy: 0.0,
        ..Fog::default()
    };
    assert!((iso.phase(0.3) - 1.0 / (4.0 * std::f32::consts::PI)).abs() < 1e-7);
    let forward = Fog {
        anisotropy: 0.5,
        ..Fog::default()
    };
    assert!(forward.phase(1.0) > forward.phase(0.0) && forward.phase(0.0) > forward.phase(-1.0));
}
