//! Lens effects' CPU reference (M16 16.6): each effect's shape, grain's determinism, the order
//! within the tonemap pass, and the settings' validation.

use std::num::NonZeroU32;

use concordia_render_types::bloom::HdrImage;
use concordia_render_types::lens::{
    self, ChromaticAberration, Grain, Lens, LensDirt, LensError, PassInputs, Vignette,
};
use concordia_render_types::{Bloom, Camera, Grading, Tonemap};

fn image(w: u32, h: u32, f: impl Fn(u32, u32) -> [f32; 3]) -> HdrImage {
    let pixels = (0..h)
        .flat_map(|y| (0..w).map(move |x| [x, y]))
        .map(|[x, y]| f(x, y))
        .collect();
    HdrImage::new(
        NonZeroU32::new(w).unwrap(),
        NonZeroU32::new(h).unwrap(),
        pixels,
    )
    .unwrap()
}

#[test]
fn lens_is_off_by_default_and_round_trips() {
    let lens = Lens::default();
    assert!(!lens.is_on(true) && !lens.is_on(false), "every effect off");
    assert_eq!(Camera::default().lens, lens);
    lens.validate().unwrap();
    let on = Lens {
        vignette: Vignette { intensity: 0.4 },
        grain: Grain {
            intensity: 0.1,
            response: 0.5,
            size: 2,
        },
        ..Lens::default()
    };
    let text = serde_json::to_string(&on).unwrap();
    assert_eq!(serde_json::from_str::<Lens>(&text).unwrap(), on);
    let partial: Lens = serde_json::from_str(r#"{"vignette": {"intensity": 0.4}}"#).unwrap();
    assert_eq!(partial.grain, Grain::default());
    let camera: Camera = serde_json::from_str("{}").unwrap();
    assert_eq!(
        camera.lens,
        Lens::default(),
        "cameras without lens settings load off"
    );
}

#[test]
fn radius_is_zero_at_the_centre_and_one_at_the_corners() {
    assert!(lens::radius([50, 30], [101, 61]) < 1e-6);
    let corner = lens::radius([0, 0], [100, 60]);
    assert!((corner - 1.0).abs() < 0.02, "{corner}");
    // Round: the same distance in x and y is the same radius.
    let (x, y) = (
        lens::radius([80, 30], [100, 60]),
        lens::radius([50, 60], [100, 120]),
    );
    assert!(x > 0.0 && y > 0.0);
}

#[test]
fn vignette_darkens_corners_not_centre() {
    assert_eq!(lens::vignette(1.0, 0.0), 1.0, "the centre is untouched");
    assert_eq!(lens::vignette(0.0, 1.0), 1.0, "intensity 0 is off");
    // cos⁴ at a 45° field angle: a quarter.
    assert!((lens::vignette(1.0, 1.0) - 0.25).abs() < 1e-6);
    assert!((lens::vignette(0.4, 1.0) - (1.0 - 0.4 * 0.75)).abs() < 1e-6);
    let mut last = 1.0;
    for i in 1..=10 {
        let v = lens::vignette(0.8, i as f32 / 10.0);
        assert!(v < last, "falls monotonically: {v} after {last}");
        last = v;
    }
}

#[test]
fn chromatic_aberration_offsets_channels_radially() {
    // A ramp in x for red and blue (and green): CA shifts red inward and blue outward along the
    // pixel's offset, so right of the centre red reads less and blue more.
    let ramp = image(64, 48, |x, _| [x as f32, x as f32, x as f32]);
    let ca = ChromaticAberration {
        intensity: 4.0,
        start_offset: 0.0,
    };
    let right = lens::chromatic_aberration(&ca, &ramp, [60, 24]);
    let left = lens::chromatic_aberration(&ca, &ramp, [3, 24]);
    assert_eq!(right[1], 60.0, "green is unshifted");
    assert!(right[0] < 60.0 && right[2] > 60.0, "{right:?}");
    assert!(left[0] > 3.0 && left[2] < 3.0, "{left:?}");
    // Red and blue are symmetric about green; the shift is s = intensity · CA_SCALE · t times
    // the offset from the centre (32 − 60.5 here, t ≈ the radius).
    let s = right[2] - 60.0;
    assert!((60.0 - right[0] - s).abs() < 1e-3);
    let t = lens::radius([60, 24], [64, 48]);
    let want = 4.0 * lens::CA_SCALE * t * (60.5 - 32.0);
    assert!((s - want).abs() < 1e-3, "{s} against {want}");
    // Inside the start offset nothing moves.
    let late = ChromaticAberration {
        intensity: 4.0,
        start_offset: 0.9,
    };
    assert_eq!(
        lens::chromatic_aberration(&late, &ramp, [40, 24]),
        [40.0; 3]
    );
    // The centre never moves.
    let c = lens::chromatic_aberration(&ca, &ramp, [32, 24]);
    assert!(
        (c[0] - 32.0).abs() < 0.05 && (c[2] - 32.0).abs() < 0.05,
        "{c:?}"
    );
}

#[test]
fn bilinear_samples_between_texel_centres_and_clamps() {
    let img = image(4, 2, |x, y| [x as f32, y as f32, 0.0]);
    assert_eq!(lens::bilinear(&img, [1.5, 0.5]), [1.0, 0.0, 0.0]);
    assert_eq!(lens::bilinear(&img, [2.0, 1.0]), [1.5, 0.5, 0.0]);
    assert_eq!(lens::bilinear(&img, [-5.0, 9.0]), [0.0, 1.0, 0.0]);
}

#[test]
fn grain_response_weights_by_luminance() {
    let g = |response| Grain {
        intensity: 0.2,
        response,
        size: 1,
    };
    // The average grain amplitude (encoded) on a dark and a bright value.
    let amplitude = |grain: &Grain, v: f32| {
        let enc = concordia_render_types::tonemap::srgb_encode;
        let n = 400;
        (0..n)
            .map(|i| {
                let d = lens::grain(grain, [i % 20, i / 20], 7, [v; 3]);
                (enc(d[1]) - enc(v)).abs()
            })
            .sum::<f32>()
            / n as f32
    };
    let (dark, bright) = (0.01, 0.6);
    let (d0, b0) = (amplitude(&g(0.0), dark), amplitude(&g(0.0), bright));
    assert!(
        d0 > 0.02 && (d0 - b0).abs() < 0.1 * d0,
        "response 0 is uniform: {d0} {b0}"
    );
    let (d1, b1) = (amplitude(&g(1.0), dark), amplitude(&g(1.0), bright));
    assert!(d1 > 2.0 * b1, "response 1 favours the dark: {d1} {b1}");
    // Monochrome: one noise value for every channel.
    let px = lens::grain(&g(0.0), [3, 4], 1, [0.2; 3]);
    assert!(px[0] == px[1] && px[1] == px[2], "{px:?}");
    assert_eq!(
        lens::grain(&Grain::default(), [3, 4], 1, [0.2; 3]),
        [0.2; 3]
    );
}

#[test]
fn grain_noise_is_deterministic_centred_and_varies_by_frame_and_cell() {
    let n = lens::grain_noise([5, 9], 3, 1);
    assert_eq!(n, lens::grain_noise([5, 9], 3, 1));
    assert_ne!(n, lens::grain_noise([5, 9], 4, 1), "another frame");
    assert_ne!(n, lens::grain_noise([6, 9], 3, 1), "another pixel");
    assert_eq!(
        lens::grain_noise([4, 8], 3, 2),
        lens::grain_noise([5, 9], 3, 2),
        "one cell of 2 × 2 pixels"
    );
    let values: Vec<f32> = (0..4096)
        .map(|i| lens::grain_noise([i % 64, i / 64], 1, 1))
        .collect();
    assert!(values.iter().all(|v| (-0.5..0.5).contains(v)));
    let mean = values.iter().sum::<f32>() / values.len() as f32;
    assert!(mean.abs() < 0.02, "centred: {mean}");
    // Jarzynski & Olano's pcg3d of zero.
    assert_ne!(lens::pcg3d([0, 0, 0]), [0, 0, 0]);
}

#[test]
fn lens_dirt_scales_with_bloom() {
    let mask = [0.5, 1.0, 0.25];
    assert_eq!(
        lens::dirt([0.0; 3], mask, 4.0),
        [0.0; 3],
        "no glow, no dirt"
    );
    assert_eq!(lens::dirt([2.0; 3], mask, 4.0), [4.0, 8.0, 2.0]);
    assert_eq!(
        lens::dirt([4.0; 3], mask, 4.0),
        [8.0, 16.0, 4.0],
        "twice the glow"
    );
    // In the pass: a bright spot's glow lights the dirt; with bloom off, nothing.
    let hdr = image(64, 48, |x, y| match (x / 4 == 8, y / 4 == 6) {
        (true, true) => [50.0; 3],
        _ => [0.0; 3],
    });
    let white = image(2, 2, |_, _| [1.0; 3]);
    let lens = Lens {
        dirt: LensDirt {
            texture: None,
            intensity: 2.0,
        },
        ..Lens::default()
    };
    let pass = |bloom: &Bloom, dirt: Option<&HdrImage>| {
        lens::tonemap_pass(
            &lens,
            &PassInputs {
                hdr: &hdr,
                bloom,
                dirt,
                grading: &Grading::default(),
                lut: None,
                tonemap: Tonemap::Linear,
                frame: 0,
            },
        )
    };
    let bloom = Bloom {
        intensity: 0.05,
        ..Bloom::default()
    };
    let (clean, dirty) = (pass(&bloom, None), pass(&bloom, Some(&white)));
    let near = 6 * 4 * 64 + 26; // beside the spot, lit only by the glow
    assert!(
        dirty[near][0] > clean[near][0],
        "{:?} {:?}",
        dirty[near],
        clean[near]
    );
    let off = Bloom {
        intensity: 0.0,
        ..Bloom::default()
    };
    assert_eq!(
        pass(&off, Some(&white)),
        pass(&off, None),
        "bloom off: no dirt"
    );
    assert!(
        !lens.is_on(false) && !lens.is_on(true),
        "dirt needs a texture"
    );
}

#[test]
fn chromatic_aberration_runs_before_tonemap() {
    // A bright edge (8.0) on black under the linear clamp: fringes sampled from the HDR input
    // saturate where the same weights on clamped (display) values would give a fraction.
    let hdr = image(64, 48, |x, _| match x >= 48 {
        true => [8.0; 3],
        false => [0.0; 3],
    });
    let lens = Lens {
        chromatic_aberration: ChromaticAberration {
            intensity: 5.0,
            start_offset: 0.0,
        },
        ..Lens::default()
    };
    let out = lens::tonemap_pass(
        &lens,
        &PassInputs {
            hdr: &hdr,
            bloom: &Bloom::default(),
            dirt: None,
            grading: &Grading::default(),
            lut: None,
            tonemap: Tonemap::Linear,
            frame: 0,
        },
    );
    let clamped = image(64, 48, |x, y| {
        hdr.at(x.into(), y.into()).map(|v| v.min(1.0))
    });
    let fringe = (0..64u32)
        .map(|x| (x, out[(24 * 64 + x) as usize]))
        .find(|(x, c)| {
            let after = lens::chromatic_aberration(&lens.chromatic_aberration, &clamped, [*x, 24]);
            c[2] == 1.0 && after[2] < 0.9
        });
    assert!(fringe.is_some(), "a blue fringe saturates from HDR samples");
}

#[test]
fn vignette_and_grain_follow_the_operator() {
    // A value the operator clips to white is still darkened by the vignette (display values).
    let hdr = image(32, 32, |_, _| [5.0; 3]);
    let lens = Lens {
        vignette: Vignette { intensity: 1.0 },
        ..Lens::default()
    };
    let out = lens::tonemap_pass(
        &lens,
        &PassInputs {
            hdr: &hdr,
            bloom: &Bloom::default(),
            dirt: None,
            grading: &Grading::default(),
            lut: None,
            tonemap: Tonemap::Linear,
            frame: 0,
        },
    );
    let want = lens::vignette(1.0, lens::radius([0, 0], [32, 32]));
    assert!(
        (out[0][0] - want).abs() < 1e-6,
        "{:?} against {want}",
        out[0]
    );
}

#[test]
fn bad_lens_settings_are_errors_naming_the_field() {
    let cases: Vec<(Lens, &str)> = vec![
        (
            Lens {
                vignette: Vignette { intensity: 1.5 },
                ..Lens::default()
            },
            "vignette.intensity",
        ),
        (
            Lens {
                chromatic_aberration: ChromaticAberration {
                    intensity: -1.0,
                    start_offset: 0.0,
                },
                ..Lens::default()
            },
            "chromatic_aberration.intensity",
        ),
        (
            Lens {
                chromatic_aberration: ChromaticAberration {
                    intensity: 1.0,
                    start_offset: f32::NAN,
                },
                ..Lens::default()
            },
            "chromatic_aberration.start_offset",
        ),
        (
            Lens {
                grain: Grain {
                    intensity: 2.0,
                    ..Grain::default()
                },
                ..Lens::default()
            },
            "grain.intensity",
        ),
        (
            Lens {
                grain: Grain {
                    response: 1.1,
                    ..Grain::default()
                },
                ..Lens::default()
            },
            "grain.response",
        ),
        (
            Lens {
                grain: Grain {
                    size: 0,
                    ..Grain::default()
                },
                ..Lens::default()
            },
            "grain.size",
        ),
        (
            Lens {
                grain: Grain {
                    size: lens::MAX_GRAIN_SIZE + 1,
                    ..Grain::default()
                },
                ..Lens::default()
            },
            "grain.size",
        ),
        (
            Lens {
                chromatic_aberration: ChromaticAberration {
                    intensity: 5.01,
                    start_offset: 0.0,
                },
                ..Lens::default()
            },
            "chromatic_aberration.intensity",
        ),
        (
            Lens {
                dirt: LensDirt {
                    texture: None,
                    intensity: f32::INFINITY,
                },
                ..Lens::default()
            },
            "dirt.intensity",
        ),
    ];
    for (lens, field) in cases {
        let err = lens.validate().unwrap_err();
        assert!(
            matches!(err, LensError::OutOfRange { field: f, .. } if f == field),
            "{err}"
        );
        assert!(err.to_string().contains(field), "{err}");
    }
    // The bounds are inclusive.
    Lens {
        vignette: Vignette { intensity: 1.0 },
        chromatic_aberration: ChromaticAberration {
            intensity: 5.0,
            start_offset: 1.0,
        },
        grain: Grain {
            intensity: 1.0,
            response: 1.0,
            size: 8,
        },
        dirt: LensDirt {
            texture: None,
            intensity: 16.0,
        },
    }
    .validate()
    .unwrap();
}

/// The vignette between the centre and the corners follows cos⁴ exactly: at r = 0.5,
/// 1 / (1 + 0.25)² = 0.64 (mutant follow-up: r, not r², would give 0.444).
#[test]
fn vignette_follows_cos4_between_centre_and_corner() {
    assert!((lens::vignette(1.0, 0.5) - 0.64).abs() < 1e-6);
    assert!((lens::vignette(0.5, 0.5) - 0.82).abs() < 1e-6);
}

/// A start offset of 1 leaves chromatic aberration nothing to shift, so it is off; a dirt mask at
/// intensity 0 is not applied (mutant follow-up).
#[test]
fn full_start_offset_and_zero_dirt_are_off() {
    let ca = ChromaticAberration {
        intensity: 2.0,
        start_offset: 1.0,
    };
    assert!(!ca.is_on());
    let dirt = LensDirt {
        texture: Some("builtin:texture/white".parse().unwrap()),
        intensity: 0.0,
    };
    assert_eq!(dirt.applied_texture(), None);
    let lens = Lens {
        chromatic_aberration: ca,
        dirt,
        ..Lens::default()
    };
    assert!(!lens.is_on(true));
}

/// The dirt mask is sampled at pixel centres: a mask the frame's size reads back texel for texel
/// (mutant follow-up: without the half pixel it would average neighbours).
#[test]
fn dirt_mask_reads_texel_centres() {
    let mask = image(4, 2, |x, y| [x as f32, y as f32, (x * 10 + y) as f32]);
    for y in 0..2 {
        for x in 0..4 {
            assert_eq!(
                lens::dirt_mask(&mask, [x, y], [4, 2]),
                mask.at(x.into(), y.into())
            );
        }
    }
    // A 2 × 1 mask over an 8 × 4 frame: pixel 5's centre (5.5 of 8) lands at 1.375 mask texels,
    // 0.875 of the way from texel 0's centre to texel 1's.
    let half = image(2, 1, |x, _| [x as f32; 3]);
    assert_eq!(lens::dirt_mask(&half, [0, 0], [8, 4]), [0.0; 3]);
    assert_eq!(lens::dirt_mask(&half, [5, 0], [8, 4]), [0.875; 3]);
}

/// Dirt adds exactly the glow bloom adds (glow · bloom intensity) through the mask times the
/// dirt intensity (mutant follow-up: bloom intensity ≠ 1, so an unscaled glow shows).
#[test]
fn lens_dirt_adds_the_glow_bloom_adds() {
    let hdr = image(64, 48, |x, y| match (x / 4 == 8, y / 4 == 6) {
        (true, true) => [50.0; 3],
        _ => [0.0; 3],
    });
    let mask = image(64, 48, |x, _| [0.25 + x as f32 / 128.0; 3]);
    let bloom = Bloom {
        intensity: 0.05,
        ..Bloom::default()
    };
    let lens = Lens {
        dirt: LensDirt {
            texture: None,
            intensity: 2.0,
        },
        ..Lens::default()
    };
    let pass = |dirt: Option<&HdrImage>| {
        lens::tonemap_pass(
            &lens,
            &PassInputs {
                hdr: &hdr,
                bloom: &bloom,
                dirt,
                grading: &Grading::default(),
                lut: None,
                tonemap: Tonemap::Linear,
                frame: 0,
            },
        )
    };
    let (clean, dirty) = (pass(None), pass(Some(&mask)));
    let glow = concordia_render_types::bloom::glow(&hdr, &bloom).unwrap();
    for i in [6 * 4 * 64 + 26, 10 * 64 + 10, 30 * 64 + 50] {
        let (x, y) = ((i % 64) as u32, (i / 64) as u32);
        let m = lens::dirt_mask(&mask, [x, y], [64, 48]);
        let want = glow.pixels()[i][0] * 0.05 * m[0] * 2.0;
        assert!(clean[i][0] + want < 1.0, "unclamped");
        assert!(
            (dirty[i][0] - clean[i][0] - want).abs() < 1e-6,
            "pixel {i}: {} against {want}",
            dirty[i][0] - clean[i][0]
        );
    }
}
