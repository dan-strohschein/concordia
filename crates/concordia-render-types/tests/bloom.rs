//! Bloom's CPU reference (M16 16.1): energy, symmetry, fireflies, the soft threshold and the
//! settings' validation. The GPU is held to this reference in `concordia-render`.

use std::num::NonZeroU32;

use concordia_render_types::bloom::{
    HdrImage, MAX_LEVELS, chain, composite, level_sizes, luma, prefilter,
};
use concordia_render_types::{Bloom, BloomError, Camera};

fn nz(v: u32) -> NonZeroU32 {
    NonZeroU32::new(v).unwrap()
}

fn image(w: u32, h: u32, f: impl Fn(u32, u32) -> [f32; 3]) -> HdrImage {
    let pixels = (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| f(x, y))
        .collect();
    HdrImage::new(nz(w), nz(h), pixels).unwrap()
}

fn total_luma(i: &HdrImage) -> f64 {
    i.pixels().iter().map(|p| f64::from(luma(*p))).sum()
}

fn on(intensity: f32) -> Bloom {
    Bloom {
        intensity,
        ..Bloom::default()
    }
}

#[test]
fn level_sizes_halve_from_half_resolution_and_stop_small() {
    assert_eq!(level_sizes(nz(64), nz(32)), vec![[32, 16], [16, 8], [8, 4]]);
    assert_eq!(level_sizes(nz(7), nz(9)), vec![[4, 5]]);
    assert!(level_sizes(nz(6), nz(64)).is_empty(), "3 texels is too few");
    let hd = level_sizes(nz(1920), nz(1080));
    assert_eq!(hd.len(), MAX_LEVELS);
    assert_eq!((hd[0], hd[5]), ([960, 540], [30, 17]));
}

/// A smooth HDR image keeps its total luminance through the composite at any intensity, with or
/// without a threshold (the Karis weighting moves a smooth image's energy by well under 1 %).
#[test]
fn bloom_conserves_energy() {
    let hdr = image(64, 48, |x, y| {
        let (dx, dy) = (x as f32 - 30.0, y as f32 - 20.0);
        let blob = 6.0 * (-(dx * dx + dy * dy) / 60.0).exp();
        [0.2 + blob, 0.1 + 0.5 * blob, 0.05 + 0.25 * blob]
    });
    let before = total_luma(&hdr);
    for settings in [
        on(1.0),
        on(0.4),
        Bloom {
            threshold: 1.0,
            knee: 0.5,
            ..on(0.8)
        },
    ] {
        let after = total_luma(&composite(&hdr, &settings));
        let error = ((after - before) / before).abs();
        assert!(error < 0.01, "{settings:?}: {before} → {after} ({error})");
    }
}

/// A bright 2 × 2 spot in the middle of an even image glows the same in every direction and gets
/// dimmer with distance.
#[test]
fn a_point_light_glows_symmetrically_and_falls_off_monotonically() {
    let n = 64u32;
    let hdr = image(n, n, |x, y| {
        let spot = (n / 2 - 1..=n / 2).contains(&x) && (n / 2 - 1..=n / 2).contains(&y);
        if spot { [50.0; 3] } else { [0.0; 3] }
    });
    let out = composite(&hdr, &on(0.5));
    let at = |x: u32, y: u32| luma(out.at(i64::from(x), i64::from(y)));
    for y in 0..n {
        for x in 0..n {
            let (mx, my) = (n - 1 - x, n - 1 - y);
            for (ox, oy) in [(mx, y), (x, my), (y, x)] {
                let (a, b) = (at(x, y), at(ox, oy));
                assert!(
                    (a - b).abs() <= 1e-4 * a.abs().max(1e-3),
                    "({x}, {y}) {a} vs ({ox}, {oy}) {b}"
                );
            }
        }
    }
    let profile: Vec<f32> = (n / 2..n).map(|x| at(x, n / 2)).collect();
    assert!(profile[2] > 0.0, "it glows: {profile:?}");
    for w in profile.windows(2) {
        assert!(w[1] <= w[0] * (1.0 + 1e-5), "falls off: {profile:?}");
    }
}

/// A single-pixel firefly blooms far less than a patch carrying the same energy: the first
/// level's Karis average weights it down.
#[test]
fn karis_average_keeps_a_firefly_from_blooming() {
    let n = 64u32;
    let energy = 10_000.0f32;
    let firefly = image(n, n, |x, y| {
        if (x, y) == (31, 31) {
            [energy; 3]
        } else {
            [0.0; 3]
        }
    });
    let patch = image(n, n, |x, y| {
        let inside = (28..36).contains(&x) && (28..36).contains(&y);
        if inside { [energy / 64.0; 3] } else { [0.0; 3] }
    });
    let bloomed = |i: &HdrImage| total_luma(&chain(i, &on(1.0)).unwrap());
    let (fly, wide) = (bloomed(&firefly), bloomed(&patch));
    assert!(wide > 0.0);
    assert!(fly < 0.01 * wide, "firefly {fly} against patch {wide}");
}

/// With a threshold, pixels below it are left as they are: an image all below it is unchanged,
/// and around a bright patch the dim pixels only gain light.
#[test]
fn soft_threshold_keeps_dim_pixels_clean() {
    let settings = Bloom {
        threshold: 1.0,
        knee: 0.5,
        ..on(1.0)
    };
    assert_eq!(prefilter([0.4, 0.3, 0.2], 1.0, 0.5), [0.0; 3]);
    assert_eq!(prefilter([0.4, 0.3, 0.2], 0.0, 0.5), [0.4, 0.3, 0.2]);
    let dim = image(32, 32, |x, y| {
        [0.1 + 0.01 * x as f32, 0.2, 0.05 * (y % 3) as f32]
    });
    assert_eq!(
        composite(&dim, &settings),
        dim,
        "nothing above the threshold"
    );
    let lit = image(32, 32, |x, y| {
        let bright = (14..18).contains(&x) && (14..18).contains(&y);
        if bright { [20.0; 3] } else { [0.3, 0.2, 0.1] }
    });
    let out = composite(&lit, &settings);
    let mut gained = 0;
    for (before, after) in lit.pixels().iter().zip(out.pixels()) {
        if before[0] < 1.0 {
            assert!(
                (0..3).all(|c| after[c] >= before[c]),
                "{before:?} → {after:?}"
            );
            gained += usize::from(after[0] > before[0]);
        }
    }
    assert!(gained > 0, "the patch glows onto its dim neighbours");
}

#[test]
fn bloom_is_on_by_default_and_bypassed_while_off() {
    // Changed deliberately at M16's gate (16.8, ADR-0345): bloom is on by default; at intensity 0
    // it is still bypassed.
    assert!(Bloom::default().is_on());
    assert_eq!(Camera::default().bloom, Bloom::default());
    let hdr = image(16, 16, |x, _| [x as f32; 3]);
    assert_eq!(composite(&hdr, &on(0.0)), hdr);
    assert!(!on(0.0).is_on());
    assert!(on(0.1).is_on());
}

#[test]
fn bad_bloom_settings_are_errors_naming_the_field() {
    assert_eq!(Bloom::default().validate(), Ok(()));
    let bad = [
        ("intensity", on(-0.1)),
        ("intensity", on(1.5)),
        ("intensity", on(f32::NAN)),
        (
            "threshold",
            Bloom {
                threshold: -1.0,
                ..on(0.5)
            },
        ),
        (
            "threshold",
            Bloom {
                threshold: f32::INFINITY,
                ..on(0.5)
            },
        ),
        (
            "knee",
            Bloom {
                knee: 2.0,
                ..on(0.5)
            },
        ),
        (
            "radius",
            Bloom {
                radius: -0.5,
                ..on(0.5)
            },
        ),
        (
            "radius",
            Bloom {
                radius: f32::NAN,
                ..on(0.5)
            },
        ),
    ];
    for (field, settings) in bad {
        let err = settings.validate().expect_err(field);
        assert!(
            matches!(err, BloomError::OutOfRange { field: f, .. } if f == field),
            "{field}: {err:?}"
        );
        assert!(err.to_string().contains(field), "{field}: {err}");
    }
    // The reflected ranges refuse the same values where `component.set` checks them (up to the
    // glow blends' 8 since M21 21.99; `validate` keeps the mix's share at 1).
    use concordia_reflect::Reflect;
    let json = serde_json::json!({ "bloom": { "intensity": 9.0 } });
    let err = concordia_reflect::validate_json(&json, Camera::type_info()).unwrap_err();
    assert!(err.to_string().contains("intensity"), "{err}");
    // A camera written before bloom existed still loads, with bloom off.
    let old: Camera = serde_json::from_str(r#"{"exposure_ev100": 9.0}"#).unwrap();
    assert_eq!(old.bloom, Bloom::default());
}

/// Each range's ends are accepted, and just past the top is an error naming the field.
#[test]
fn bloom_setting_bounds_are_inclusive() {
    let top = Bloom {
        intensity: 1.0,
        threshold: 64.0,
        knee: 1.0,
        radius: 4.0,
        ..Bloom::default()
    };
    assert_eq!(top.validate(), Ok(()));
    let bottom = Bloom {
        intensity: 0.0,
        threshold: 0.0,
        knee: 0.0,
        radius: 0.0,
        ..Bloom::default()
    };
    assert_eq!(bottom.validate(), Ok(()));
    let past = [
        (
            "intensity",
            Bloom {
                intensity: 1.001,
                ..top
            },
        ),
        (
            "threshold",
            Bloom {
                threshold: 64.01,
                ..top
            },
        ),
        ("knee", Bloom { knee: 1.001, ..top }),
        (
            "radius",
            Bloom {
                radius: 4.001,
                ..top
            },
        ),
    ];
    for (field, settings) in past {
        let err = settings.validate().expect_err(field);
        assert!(
            matches!(err, BloomError::OutOfRange { field: f, .. } if f == field),
            "{field}: {err:?}"
        );
    }
}

/// An image whose pixels don't fill its size, too few or too many, is refused.
#[test]
fn hdr_image_refuses_pixels_that_dont_fill_it() {
    for got in [5, 7] {
        let err = HdrImage::new(nz(3), nz(2), vec![[0.0; 3]; got]).unwrap_err();
        assert_eq!(
            err,
            BloomError::ImageSize {
                width: 3,
                height: 2,
                expected: 6,
                got,
            }
        );
    }
    assert!(HdrImage::new(nz(3), nz(2), vec![[0.0; 3]; 6]).is_ok());
}
