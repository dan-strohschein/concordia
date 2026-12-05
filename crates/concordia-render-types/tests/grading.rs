//! Colour grading's CPU reference (M16 16.3b): each operator, the composition order (grade before
//! the tonemapper, LUT after it) and the settings' validation. The GPU is held to this reference
//! in `concordia-render`.

use concordia_assets::{LutData, parse_cube};
use concordia_render_types::grading::{
    ColorCorrection, CorrectionSet, Grading, GradingError, MIDDLE_GREY, WhiteBalance, apply_lut,
    correct, display, luma, range_weights, white_balance, white_rgb,
};
use concordia_render_types::{Camera, Tonemap, tonemap};

use concordia_render_types::grading::GradeConstants;

/// Our own warm grade (`tools/fixtures/make_lut.py`, 16.3a).
const WARM: &str = include_str!("../../../tests/fixtures/lut/warm_17.cube");

fn close(a: [f32; 3], b: [f32; 3], tolerance: f32) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() <= tolerance)
}

fn wb(temperature: f32, tint: f32) -> [[f32; 3]; 3] {
    white_balance(WhiteBalance { temperature, tint })
}

fn apply(m: [[f32; 3]; 3], c: [f32; 3]) -> [f32; 3] {
    m.map(|row| row[0] * c[0] + row[1] * c[1] + row[2] * c[2])
}

/// A set that changes only `f`'s field.
fn set(f: impl FnOnce(&mut CorrectionSet)) -> CorrectionSet {
    let mut s = CorrectionSet::default();
    f(&mut s);
    s
}

#[test]
fn grading_is_the_identity_by_default() {
    let g = Grading::default();
    assert_eq!(Camera::default().grading, g);
    assert!(!g.grades(), "the default grade changes nothing");
    assert_eq!(g.applied_lut(), None);
    assert_eq!(g.validate(), Ok(()));
    // Off is bit for bit because the renderer skips an identity grade (`grades()` is false);
    // its constants, applied anyway, are the identity up to rounding in the powers.
    for c in [[0.0, 0.0, 0.0], [0.18, 0.5, 2.0], [40.0, 3.0, 0.01]] {
        let kept = g.constants().apply(c);
        assert!(
            (0..3).all(|k| (kept[k] - c[k]).abs() <= 1e-5 * c[k].max(1.0)),
            "the identity grade keeps {c:?}: {kept:?}"
        );
        assert_eq!(
            display(&g, Tonemap::AgX, None, c),
            tonemap::apply(Tonemap::AgX, c)
        );
    }
}

#[test]
fn white_balance_6500k_is_identity() {
    let identity = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    assert_eq!(wb(6500.0, 0.0), identity, "exactly the identity");
    let near = wb(6501.0, 0.0);
    assert!(near != identity, "a kelvin off is a (tiny) adaptation");
    assert!(
        close(apply(near, [0.5, 0.5, 0.5]), [0.5, 0.5, 0.5], 1e-3),
        "and stays close: {near:?}"
    );
}

/// Unreal's default White Balance: the temperature is the scene light's, which the balance
/// neutralises, so a value below 6500 K cools the image and one above warms it; grey stays
/// about as bright.
#[test]
fn white_balance_cools_below_6500k() {
    let grey = [0.5, 0.5, 0.5];
    let cool = apply(wb(3200.0, 0.0), grey);
    assert!(
        cool[2] > grey[2] && cool[0] < grey[0],
        "3200 K cools grey: {cool:?}"
    );
    let warm = apply(wb(10000.0, 0.0), grey);
    assert!(
        warm[0] > grey[0] && warm[2] < grey[2],
        "10000 K warms grey: {warm:?}"
    );
    for c in [cool, warm] {
        assert!(
            (luma(c) - 0.5).abs() < 0.05,
            "luminance kept within 10%: {c:?}"
        );
    }
    // The light's own colour comes out neutral: a 3200 K white (warm) is balanced to 6500 K's.
    let lamp = white_rgb(WhiteBalance {
        temperature: 3200.0,
        tint: 0.0,
    });
    assert!(
        lamp[0] > lamp[1] && lamp[1] > lamp[2],
        "a 3200 K white is warm: {lamp:?}"
    );
    let balanced = apply(wb(3200.0, 0.0), lamp);
    let neutral = white_rgb(WhiteBalance::default());
    assert!(
        close(balanced, neutral, 1e-4),
        "{balanced:?} against {neutral:?}"
    );
    // Tint: positive pushes towards magenta (less green), negative towards green.
    let magenta = apply(wb(6500.0, 0.5), grey);
    let green = apply(wb(6500.0, -0.5), grey);
    assert!(
        magenta[1] < magenta[0] && magenta[1] < magenta[2],
        "{magenta:?}"
    );
    assert!(green[1] > green[0] && green[1] > green[2], "{green:?}");
}

#[test]
fn saturation_zero_is_luminance() {
    let c = [0.9, 0.3, 0.05];
    let grey = correct(c, &set(|s| s.saturation = [0.0; 3]));
    let y = luma(c);
    assert!(close(grey, [y, y, y], 1e-6), "{grey:?} against luma {y}");
    // A colour that saturation 2 keeps above 0 (below it, channels clamp at 0).
    let soft = [0.5, 0.4, 0.3];
    let vivid = correct(soft, &set(|s| s.saturation = [2.0; 3]));
    assert!(
        vivid[0] - vivid[2] > soft[0] - soft[2],
        "saturation 2 widens the spread: {vivid:?}"
    );
    assert!(
        (luma(vivid) - luma(soft)).abs() < 1e-5,
        "and keeps the luminance"
    );
}

#[test]
fn contrast_pivots_at_middle_grey() {
    let grey = [MIDDLE_GREY; 3];
    for k in [0.5, 1.5, 2.0] {
        let s = set(|s| s.contrast = [k; 3]);
        assert!(
            close(correct(grey, &s), grey, 1e-6),
            "middle grey is fixed at {k}"
        );
        let (dark, bright) = (correct([0.05; 3], &s)[0], correct([2.0; 3], &s)[0]);
        assert_eq!(
            dark < 0.05,
            k > 1.0,
            "contrast {k} moves the darks away from grey: {dark}"
        );
        assert_eq!(bright > 2.0, k > 1.0, "and the brights: {bright}");
        let expected = (0.05f32 / MIDDLE_GREY).powf(k) * MIDDLE_GREY;
        assert!((dark - expected).abs() < 1e-6, "a power around the pivot");
    }
}

#[test]
fn gamma_gain_offset_per_channel() {
    let c = [0.25, 0.25, 0.25];
    let gamma = correct(c, &set(|s| s.gamma = [2.0, 1.0, 0.5]));
    assert!(
        close(gamma, [0.5, 0.25, 0.0625], 1e-6),
        "x^(1/gamma): {gamma:?}"
    );
    let gain = correct(c, &set(|s| s.gain = [2.0, 1.0, 0.0]));
    assert!(close(gain, [0.5, 0.25, 0.0], 1e-6), "{gain:?}");
    let offset = correct(c, &set(|s| s.offset = [0.1, 0.0, -0.5]));
    assert!(
        close(offset, [0.35, 0.25, 0.0], 1e-6),
        "added, never below 0: {offset:?}"
    );
    // Order: gamma, then gain, then offset.
    let all = correct(
        c,
        &set(|s| {
            s.gamma = [2.0; 3];
            s.gain = [2.0; 3];
            s.offset = [0.1; 3];
        }),
    );
    assert!(close(all, [1.1; 3], 1e-6), "{all:?}");
    // Extreme settings stay finite (a zero range weight times infinity would be NaN).
    let extreme = correct(
        [40.0; 3],
        &set(|s| {
            s.contrast = [2.0; 3];
            s.gamma = [0.01; 3];
        }),
    );
    assert!(extreme.iter().all(|v| v.is_finite()), "{extreme:?}");
    // The luminance channel (w) multiplies (adds, for offset) every channel; global × range.
    let g = Grading {
        global: ColorCorrection {
            gain: [1.0, 1.0, 2.0, 0.5],
            offset: [0.0, 0.1, 0.0, 0.05],
            ..ColorCorrection::default()
        },
        midtones: ColorCorrection {
            gain: [2.0, 1.0, 1.0, 1.0],
            ..ColorCorrection::default()
        },
        ..Grading::default()
    };
    let mid = g.constants().sets[1];
    assert_eq!(mid.gain, [1.0, 0.5, 1.0]);
    assert!(
        close(mid.offset, [0.05, 0.15, 0.05], 1e-7),
        "{:?}",
        mid.offset
    );
    assert_eq!(
        g.constants().sets[0].gain,
        [0.5, 0.5, 1.0],
        "shadows get only the global"
    );
}

#[test]
fn shadows_midtones_highlights_weight_by_luminance() {
    let (lo, hi) = (0.09, 0.5);
    for y in [0.0, 0.02, 0.09, 0.2, 0.5, 0.7, 1.0, 5.0] {
        let w = range_weights(y, lo, hi);
        assert!(
            (w.iter().sum::<f32>() - 1.0).abs() < 1e-6,
            "{w:?} sums to 1"
        );
        assert!(w.iter().all(|v| (0.0..=1.0).contains(v)), "{w:?} at {y}");
    }
    assert_eq!(
        range_weights(0.0, lo, hi),
        [1.0, 0.0, 0.0],
        "black is all shadow"
    );
    assert_eq!(
        range_weights(0.3, lo, hi),
        [0.0, 1.0, 0.0],
        "between the bounds: midtones"
    );
    assert_eq!(
        range_weights(1.0, lo, hi),
        [0.0, 0.0, 1.0],
        "from 1 up: highlights"
    );
    assert_eq!(range_weights(4.0, lo, hi), [0.0, 0.0, 1.0]);
    let ramp = range_weights(0.045, lo, hi);
    assert!(ramp[0] > 0.0 && ramp[1] > 0.0, "a soft edge: {ramp:?}");
    // Each range's gain touches only its pixels.
    let g = Grading {
        shadows: ColorCorrection {
            gain: [2.0, 1.0, 1.0, 1.0],
            ..ColorCorrection::default()
        },
        midtones: ColorCorrection {
            gain: [1.0, 2.0, 1.0, 1.0],
            ..ColorCorrection::default()
        },
        highlights: ColorCorrection {
            gain: [1.0, 1.0, 2.0, 1.0],
            ..ColorCorrection::default()
        },
        ..Grading::default()
    };
    let k = g.constants();
    assert!(
        close(k.apply([0.001; 3]), [0.002, 0.001, 0.001], 1e-6),
        "shadow"
    );
    assert!(close(k.apply([0.3; 3]), [0.3, 0.6, 0.3], 1e-6), "midtone");
    assert!(close(k.apply([3.0; 3]), [3.0, 3.0, 6.0], 1e-5), "highlight");
}

/// Grading acts on scene-referred HDR before the operator: values above 1, graded down, come
/// back from the shoulder instead of all clipping to the same white.
#[test]
fn grading_runs_before_tonemap() {
    let g = Grading {
        global: ColorCorrection {
            gain: [1.0, 1.0, 1.0, 0.25],
            ..ColorCorrection::default()
        },
        ..Grading::default()
    };
    let (four, eight) = ([3.2; 3], [6.4; 3]);
    let (a, b) = (
        display(&g, Tonemap::Linear, None, four),
        display(&g, Tonemap::Linear, None, eight),
    );
    assert!(
        close(a, [0.8; 3], 1e-6) && close(b, [1.0; 3], 1e-6),
        "{a:?} {b:?}"
    );
    assert!(tonemap::apply(Tonemap::Linear, four) == tonemap::apply(Tonemap::Linear, eight));
}

#[test]
fn lut_applies_after_tonemap_with_intensity() {
    let warm = parse_cube(WARM).unwrap();
    let identity = LutData::identity(33).unwrap();
    let hdr = [0.4, 0.3, 0.2];
    let mapped = tonemap::apply(Tonemap::AgX, hdr);
    let lut = |intensity| Grading {
        lut_intensity: intensity,
        ..Grading::default()
    };
    let full = display(&lut(1.0), Tonemap::AgX, Some(&warm), hdr);
    let encoded = mapped.map(tonemap::srgb_encode);
    let expected = warm.sample(encoded).map(tonemap::srgb_decode);
    assert!(
        close(full, expected, 1e-6),
        "on sRGB-encoded display values: {full:?}"
    );
    assert!(
        full[0] > mapped[0] && full[2] < mapped[2],
        "the warm LUT warms: {full:?}"
    );
    let none = display(&lut(0.0), Tonemap::AgX, Some(&warm), hdr);
    assert_eq!(none, mapped, "intensity 0 is the tonemapped value");
    let half = display(&lut(0.5), Tonemap::AgX, Some(&warm), hdr);
    let mid = [0, 1, 2].map(|k| {
        let (a, b) = (encoded[k], warm.sample(encoded)[k]);
        tonemap::srgb_decode(a + (b - a) * 0.5)
    });
    assert!(
        close(half, mid, 1e-6),
        "blended halfway in display space: {half:?}"
    );
    let same = apply_lut(&identity, 1.0, mapped);
    assert!(
        close(same, mapped, 2e-3),
        "an identity LUT keeps the value: {same:?}"
    );
}

#[test]
fn bad_grading_settings_are_errors_naming_the_field() {
    let cases: [(&str, Grading); 8] = [
        (
            "white_balance.temperature",
            Grading {
                white_balance: WhiteBalance {
                    temperature: 500.0,
                    tint: 0.0,
                },
                ..Grading::default()
            },
        ),
        (
            "white_balance.tint",
            Grading {
                white_balance: WhiteBalance {
                    temperature: 6500.0,
                    tint: f32::NAN,
                },
                ..Grading::default()
            },
        ),
        (
            "midtones.gamma[2]",
            Grading {
                midtones: ColorCorrection {
                    gamma: [1.0, 1.0, 0.0, 1.0],
                    ..ColorCorrection::default()
                },
                ..Grading::default()
            },
        ),
        (
            "global.saturation[3]",
            Grading {
                global: ColorCorrection {
                    saturation: [1.0, 1.0, 1.0, -0.1],
                    ..ColorCorrection::default()
                },
                ..Grading::default()
            },
        ),
        (
            "highlights.offset[0]",
            Grading {
                highlights: ColorCorrection {
                    offset: [f32::INFINITY, 0.0, 0.0, 0.0],
                    ..ColorCorrection::default()
                },
                ..Grading::default()
            },
        ),
        (
            "shadows_max",
            Grading {
                shadows_max: 0.0,
                ..Grading::default()
            },
        ),
        (
            "lut_intensity",
            Grading {
                lut_intensity: 1.5,
                ..Grading::default()
            },
        ),
        (
            "highlights_min",
            Grading {
                shadows_max: 0.6,
                highlights_min: 0.5,
                ..Grading::default()
            },
        ),
    ];
    for (field, grading) in cases {
        let err = grading.validate().expect_err(field);
        assert!(err.to_string().contains(field), "{field}: {err}");
    }
    assert!(matches!(
        Grading {
            shadows_max: 0.6,
            highlights_min: 0.5,
            ..Grading::default()
        }
        .validate(),
        Err(GradingError::Overlap { .. })
    ));
}

#[test]
fn grading_settings_round_trip_and_default_when_absent() {
    let g = Grading {
        white_balance: WhiteBalance {
            temperature: 4000.0,
            tint: 0.1,
        },
        lut: Some("builtin:lut/identity".parse().unwrap()),
        lut_intensity: 0.5,
        ..Grading::default()
    };
    let text = serde_json::to_string(&g).unwrap();
    assert_eq!(serde_json::from_str::<Grading>(&text).unwrap(), g);
    let sparse: Grading = serde_json::from_str(r#"{"lut_intensity":0.25}"#).unwrap();
    assert_eq!(
        sparse,
        Grading {
            lut_intensity: 0.25,
            ..Grading::default()
        }
    );
    assert!(
        serde_json::from_str::<Grading>(r#"{"exposure":1}"#).is_err(),
        "unknown fields"
    );
}

/// Mutant follow-up (16.3b): white balance runs inside `GradeConstants::apply`, and the range
/// weights come from the balanced colour's luminance.
#[test]
fn apply_balances_first_and_weighs_the_balanced_luminance() {
    let g = Grading {
        white_balance: WhiteBalance {
            temperature: 2000.0,
            tint: 0.0,
        },
        shadows: ColorCorrection {
            gain: [2.0, 2.0, 2.0, 1.0],
            ..ColorCorrection::default()
        },
        ..Grading::default()
    };
    let k: GradeConstants = g.constants();
    // White balance alone (4000 K keeps grey inside the gamut) is a grade, and `apply` is the
    // matrix.
    let alone = Grading {
        white_balance: WhiteBalance {
            temperature: 4000.0,
            tint: 0.0,
        },
        ..Grading::default()
    };
    assert!(alone.grades(), "white balance alone is a grade");
    let alone = alone.constants();
    let grey = [0.5; 3];
    let balanced = apply(alone.white_balance, grey);
    assert!(
        close(alone.apply(grey), balanced, 1e-5),
        "{:?} against {balanced:?}",
        alone.apply(grey)
    );
    assert!(
        !close(balanced, grey, 1e-2),
        "4000 K moves grey: {balanced:?}"
    );
    // A dark colour on the shadows' ramp: the balance changes its luminance, so the weights must
    // follow the balanced value.
    let c = [0.03, 0.04, 0.08];
    let b = apply(k.white_balance, c);
    assert!((luma(b) - luma(c)).abs() > 1e-3, "{c:?} → {b:?}");
    let w = range_weights(luma(b), g.shadows_max, g.highlights_min);
    let mut want = [0.0; 3];
    for (set, wk) in k.sets.iter().zip(w) {
        let v = correct(b, set);
        (0..3).for_each(|i| want[i] += v[i] * wk);
    }
    assert!(
        close(k.apply(c), want, 1e-6),
        "{:?} against {want:?}",
        k.apply(c)
    );
}

/// Mutant follow-up (16.3b): the boundaries of the settings and of the weights.
#[test]
fn grading_bounds_are_exact() {
    let ok = |g: Grading| g.validate().map_err(|e| e.to_string());
    assert_eq!(
        ok(Grading {
            shadows_max: 0.3,
            highlights_min: 0.3,
            ..Grading::default()
        }),
        Ok(()),
        "equal bounds are allowed"
    );
    assert!(
        ok(Grading {
            highlights_min: 1.0,
            ..Grading::default()
        })
        .unwrap_err()
        .contains("highlights_min")
    );
    for tint in [1.5, -1.5] {
        let g = Grading {
            white_balance: WhiteBalance {
                temperature: 6500.0,
                tint,
            },
            ..Grading::default()
        };
        assert!(
            ok(g).unwrap_err().contains("white_balance.tint"),
            "tint {tint}"
        );
    }
    assert_eq!(
        ok(Grading {
            white_balance: WhiteBalance {
                temperature: 6500.0,
                tint: 1.0
            },
            ..Grading::default()
        }),
        Ok(())
    );
    // Highlights reach full weight at luminance 1, not before.
    let w = range_weights(0.95, 0.09, 0.5);
    assert!(w[2] < 1.0 && w[1] > 0.0, "{w:?}");
    assert!(
        (range_weights(0.95, 0.09, 0.5)[2] - {
            let t: f32 = 0.9;
            t * t * (3.0 - 2.0 * t)
        })
        .abs()
            < 1e-6
    );
    // A LUT at intensity 0 is not applied.
    let lut: concordia_assets::AssetRef = "builtin:lut/identity".parse().unwrap();
    let off = Grading {
        lut: Some(lut.clone()),
        lut_intensity: 0.0,
        ..Grading::default()
    };
    assert_eq!(off.applied_lut(), None);
    let on = Grading {
        lut: Some(lut.clone()),
        lut_intensity: 0.001,
        ..Grading::default()
    };
    assert_eq!(on.applied_lut(), Some(&lut));
}

/// Mutant follow-up (16.3b): sRGB decoding's linear segment ends at 0.04045 (encoded).
#[test]
fn srgb_decode_is_linear_up_to_its_threshold() {
    for e in [0.004, 0.02, 0.04] {
        assert!((tonemap::srgb_decode(e) - e / 12.92).abs() < 1e-9, "{e}");
        assert!(
            (tonemap::srgb_encode(tonemap::srgb_decode(e)) - e).abs() < 1e-6,
            "{e} round-trips"
        );
    }
    assert!((tonemap::srgb_decode(0.5) - 0.214_041).abs() < 1e-5);
}

/// Mutant follow-up (16.3b): the tint's direction holds over the whole temperature range.
#[test]
fn tint_pushes_towards_magenta_at_every_temperature() {
    for temperature in [1667.0, 2500.0, 4000.0, 6500.0, 12000.0, 25000.0] {
        // The tinted white is greener (it moved up across the locus), at every temperature.
        let lamp = white_rgb(WhiteBalance {
            temperature,
            tint: 0.5,
        });
        let plain = white_rgb(WhiteBalance {
            temperature,
            tint: 0.0,
        });
        assert!(
            // Both whites have luminance 1 (some leave the sRGB gamut, so no channel ratios).
            lamp[1] > plain[1] && (luma(lamp) - 1.0).abs() < 1e-3,
            "a positive tint's white is greener at {temperature} K: {plain:?} → {lamp:?}"
        );
    }
    // Balancing it away pushes grey towards magenta (temperatures that keep grey in gamut).
    for temperature in [4000.0, 6500.0, 12000.0] {
        let neutral = apply(wb(temperature, 0.0), [0.5; 3]);
        let magenta = apply(wb(temperature, 0.5), [0.5; 3]);
        assert!(
            magenta[1] < neutral[1],
            "{temperature} K: {neutral:?} → {magenta:?}"
        );
    }
}
