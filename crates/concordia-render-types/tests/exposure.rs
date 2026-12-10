//! Auto-exposure's CPU reference (M16 16.2, ADR-0341): metering, percentile clip, compensation,
//! adaptation, validation and the physical-camera EV100.

use std::num::NonZeroU32;

use concordia_render_types::exposure::{
    BINS, FULL_WEIGHT, Histogram, LOG2_MAX, LOG2_MIN, bin_center_log2, luminance_bin,
    metering_weight,
};
use concordia_render_types::{
    AutoExposure, Camera, Exposure, ExposureError, ExposureMode, Metering, ev100_from_camera,
};

/// Half a bin, in stops: the metering's quantisation.
const HALF_BIN: f32 = (LOG2_MAX - LOG2_MIN) / BINS as f32 / 2.0;

fn nz(v: u32) -> NonZeroU32 {
    NonZeroU32::new(v).unwrap()
}

/// A `w` × `h` image of absolute luminance `luminance(x, y)` (grey), pre-exposed by `exposure`.
fn image(w: u32, h: u32, exposure: f32, luminance: impl Fn(u32, u32) -> f32) -> Vec<[f32; 3]> {
    (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| [luminance(x, y) * exposure; 3])
        .collect()
}

fn metered(pixels: &[[f32; 3]], (w, h): (u32, u32), exposure: f32, auto: &AutoExposure) -> f32 {
    Histogram::from_pixels(pixels, (nz(w), nz(h)), exposure, auto.metering)
        .unwrap()
        .metered_ev100(auto.low_percent, auto.high_percent)
        .unwrap()
}

#[test]
fn luminance_bins_cover_the_documented_range() {
    assert_eq!(luminance_bin(2f32.powf(LOG2_MIN)), Some(0));
    assert_eq!(
        luminance_bin(0.0),
        None,
        "no light is not metered (M21: empty background pinned the exposure)"
    );
    assert_eq!(
        luminance_bin(1e-9),
        Some(0),
        "dim light falls into the first bin"
    );
    assert_eq!(luminance_bin(2f32.powf(LOG2_MAX + 4.0)), Some(BINS - 1));
    assert_eq!(luminance_bin(f32::NAN), None);
    assert_eq!(luminance_bin(f32::INFINITY), None);
    let one = luminance_bin(1.0).unwrap();
    assert!(
        (bin_center_log2(one) - 0.0).abs() <= HALF_BIN,
        "1 cd/m² sits near log2 0"
    );
    assert_eq!(bin_center_log2(0), LOG2_MIN + HALF_BIN);
}

/// A few very bright pixels above the high percentile don't move the meter; without the clip they
/// would.
/// Unlit pixels (empty background) are not metered: a lit patch on a black frame meters as the
/// patch alone, and a black frame meters nothing.
#[test]
fn empty_background_is_not_metered() {
    let auto = AutoExposure::default();
    let lit = image(32, 32, 1.0, |_, _| 4.0);
    let patch = image(32, 32, 1.0, |x, y| if x < 4 && y < 4 { 4.0 } else { 0.0 });
    let (alone, among) = (
        metered(&lit, (32, 32), 1.0, &auto),
        metered(&patch, (32, 32), 1.0, &auto),
    );
    assert!(
        (alone - among).abs() <= HALF_BIN,
        "the patch meters {among}, alone {alone}"
    );
    let black = Histogram::from_pixels(
        &image(8, 8, 1.0, |_, _| 0.0),
        (nz(8), nz(8)),
        1.0,
        auto.metering,
    )
    .unwrap();
    assert_eq!(black.total(), 0);
    assert_eq!(
        black.metered_ev100(auto.low_percent, auto.high_percent),
        None
    );
}

#[test]
fn percentile_clip_ignores_a_few_bright_pixels() {
    let exposure = 0.01;
    let (w, h) = (100, 100);
    let pixels = image(w, h, exposure, |x, y| {
        if (y * w + x) % 50 == 0 { 16_384.0 } else { 1.0 }
    });
    let auto = AutoExposure::default();
    let clipped = metered(&pixels, (w, h), exposure, &auto);
    assert!(
        (clipped - 3.0).abs() <= HALF_BIN,
        "1 cd/m² meters EV100 3, got {clipped}"
    );
    let all = AutoExposure {
        low_percent: 0.0,
        high_percent: 100.0,
        ..auto
    };
    let unclipped = metered(&pixels, (w, h), exposure, &all);
    assert!(
        unclipped > 3.0 + 0.2,
        "2 % of pixels at 2^14 cd/m² move an unclipped meter, got {unclipped}"
    );
    // Half the frame at 1/16 cd/m², half at 1: a low percentile of 60 ignores the dark half.
    let halves = image(w, h, exposure, |_, y| if y < h / 2 { 0.0625 } else { 1.0 });
    let low = AutoExposure {
        low_percent: 60.0,
        high_percent: 100.0,
        ..auto
    };
    let bright = metered(&halves, (w, h), exposure, &low);
    assert!(
        (bright - 3.0).abs() <= HALF_BIN,
        "the dark half is clipped: {bright}"
    );
}

/// Luminance is Rec. 709's: pure green weighs 0.7152, pure blue 0.0722.
#[test]
fn histogram_weights_rec709_luminance() {
    let one = (nz(1), nz(1));
    for (pixel, weight) in [
        ([0.0, 64.0, 0.0], 0.7152),
        ([0.0, 0.0, 64.0], 0.0722),
        ([64.0, 0.0, 0.0], 0.2126),
    ] {
        let h = Histogram::from_pixels(&[pixel], one, 1.0, Metering::Average).unwrap();
        let bin = luminance_bin(64.0 * weight).unwrap();
        assert_eq!(
            h.bins[bin], FULL_WEIGHT,
            "{pixel:?} lands in bin {bin}: {:?}",
            h.bins
        );
    }
}

/// Pixels are read row by row (x = i mod width): a wide image's weights follow its own columns.
#[test]
fn histogram_places_pixels_row_by_row() {
    let (w, h) = (9, 4);
    // Every pixel in its own bin, so the histogram shows which weight each one got.
    let luminance = |x: u32, y: u32| 2f32.powf(LOG2_MIN + 0.2 + 0.375 * (y * w + x) as f32);
    let pixels = image(w, h, 1.0, luminance);
    let got =
        Histogram::from_pixels(&pixels, (nz(w), nz(h)), 1.0, Metering::CenterWeighted).unwrap();
    let mut want = Histogram::default();
    for y in 0..h {
        for x in 0..w {
            let bin = luminance_bin(luminance(x, y)).unwrap();
            want.bins[bin] += metering_weight(Metering::CenterWeighted, (x, y), (w, h));
        }
    }
    assert_eq!(got, want);
}

/// The meter reads absolute luminance: the same scene pre-exposed differently meters the same.
#[test]
fn metering_reads_absolute_luminance() {
    let (w, h) = (16, 16);
    let auto = AutoExposure::default();
    let at = |e: f32| metered(&image(w, h, e, |_, _| 50.0), (w, h), e, &auto);
    assert!((at(0.001) - at(0.5)).abs() < 1e-4);
    assert!((at(0.001) - (50f32.log2() + 3.0)).abs() <= HALF_BIN);
}

#[test]
fn metering_modes_weight_as_documented() {
    let size = (101, 101);
    let centre = (50, 50);
    for m in [Metering::Average, Metering::CenterWeighted, Metering::Spot] {
        assert_eq!(
            metering_weight(m, centre, size),
            FULL_WEIGHT,
            "{m:?} centre"
        );
    }
    for p in [(0, 0), (50, 0), (100, 50)] {
        assert_eq!(metering_weight(Metering::Average, p, size), FULL_WEIGHT);
        assert_eq!(
            metering_weight(Metering::CenterWeighted, p, size),
            1,
            "{p:?}"
        );
        assert_eq!(metering_weight(Metering::Spot, p, size), 0, "{p:?}");
    }
    // d = 50/101 half-heights: 1 + ⌊15 · (1 − d²)⌋ = 12.
    assert_eq!(
        metering_weight(Metering::CenterWeighted, (50, 75), size),
        12
    );
    assert_eq!(
        metering_weight(Metering::CenterWeighted, (75, 50), size),
        12
    );
    // The spot's edge: 18/101 half-heights is in, 22/101 is out.
    assert_eq!(metering_weight(Metering::Spot, (50, 59), size), FULL_WEIGHT);
    assert_eq!(metering_weight(Metering::Spot, (50, 61), size), 0);
    // Wide images keep the circles round: distances are in half-heights on both axes.
    assert_eq!(
        metering_weight(Metering::Spot, (110, 50), (201, 101)),
        FULL_WEIGHT
    );
    assert_eq!(metering_weight(Metering::Spot, (112, 50), (201, 101)), 0);

    // A bright disc at the centre of a dark frame: the spot sees only it, the average mostly the
    // dark, the centre-weighted meter falls between.
    let (w, h) = (101, 101);
    let exposure = 0.01;
    let pixels = image(w, h, exposure, |x, y| {
        let (dx, dy) = (x as f32 - 50.0, y as f32 - 50.0);
        if dx * dx + dy * dy <= 144.0 {
            4096.0
        } else {
            1.0
        }
    });
    let meter = |metering| {
        let auto = AutoExposure {
            low_percent: 0.0,
            high_percent: 100.0,
            metering,
            ..AutoExposure::default()
        };
        metered(&pixels, (w, h), exposure, &auto)
    };
    let (average, centre, spot) = (
        meter(Metering::Average),
        meter(Metering::CenterWeighted),
        meter(Metering::Spot),
    );
    assert!((spot - 15.0).abs() <= HALF_BIN, "spot {spot}");
    assert!(
        average < centre && centre < spot,
        "{average} < {centre} < {spot}"
    );
    assert!(average < 4.0, "average {average}");
}

#[test]
fn compensation_shifts_by_whole_stops() {
    let at = |compensation: f32| Camera {
        exposure_ev100: 10.0,
        exposure: Exposure {
            compensation,
            ..Exposure::default()
        },
        ..Camera::default()
    };
    let base = at(0.0).exposure();
    assert_eq!(
        base.to_bits(),
        (1.0 / (1.2 * 2f32.powf(10.0))).to_bits(),
        "compensation 0 is bit for bit today's exposure"
    );
    for stops in [1.0, 2.0, -1.0, -3.0] {
        let ratio = at(stops).exposure() / base;
        assert!(
            (ratio - 2f32.powf(stops)).abs() <= 1e-5 * ratio,
            "{stops} stops: ×{ratio}"
        );
    }
}

#[test]
fn min_equal_max_disables_adaptation() {
    let fixed = AutoExposure {
        min_ev100: 7.0,
        max_ev100: 7.0,
        ..AutoExposure::default()
    };
    assert_eq!(fixed.start_ev100(), 7.0);
    for metered in [-20.0, 0.0, 7.0, 12.5, 40.0] {
        assert_eq!(fixed.target_ev100(metered), 7.0);
        assert_eq!(
            fixed.adapt(7.0, fixed.target_ev100(metered), 1.0).unwrap(),
            7.0
        );
    }
    assert_eq!(
        fixed.adapt(3.0, 12.0, 0.01).unwrap(),
        7.0,
        "clamped into min..max"
    );
}

/// Adaptation is linear in EV at the speed limit, up and down, and stops at the target.
#[test]
fn adaptation_is_linear_in_ev_and_never_overshoots() {
    let auto = AutoExposure::default();
    assert_eq!(auto.start_ev100(), 6.0);
    assert_eq!(auto.target_ev100(30.0), 16.0);
    assert_eq!(auto.target_ev100(-30.0), -4.0);
    let dt = 1.0 / 60.0;
    let up = auto.adapt(2.0, 8.0, dt).unwrap();
    assert!((up - (2.0 + 3.0 * dt)).abs() < 1e-6, "up {up}");
    let down = auto.adapt(8.0, 2.0, dt).unwrap();
    assert!((down - (8.0 - dt)).abs() < 1e-6, "down {down}");
    assert_eq!(auto.adapt(7.99, 8.0, dt).unwrap(), 8.0, "no overshoot");
    assert_eq!(
        auto.adapt(2.01, 2.0, 1.0).unwrap(),
        2.0,
        "no overshoot down"
    );
    assert_eq!(auto.adapt(5.0, 5.0, 0.0).unwrap(), 5.0);
    let mut ev = 0.0;
    let frames = (0..1000)
        .take_while(|_| {
            ev = auto.adapt(ev, 9.0, dt).unwrap();
            ev < 9.0
        })
        .count()
        + 1;
    // ⌈Δ / (speed · dt)⌉ steps; summing f32 steps may need one more.
    let n = (9.0f32 / (3.0 * dt)).ceil() as usize;
    assert!(
        (n..=n + 1).contains(&frames),
        "{frames} steps, analytic {n}"
    );
}

#[test]
fn bad_exposure_settings_are_errors_naming_the_field() {
    let auto = AutoExposure::default();
    let cases: Vec<(AutoExposure, &str)> = vec![
        (
            AutoExposure {
                min_ev100: f32::NAN,
                ..auto
            },
            "min_ev100",
        ),
        (
            AutoExposure {
                max_ev100: f32::INFINITY,
                ..auto
            },
            "max_ev100",
        ),
        (
            AutoExposure {
                min_ev100: 9.0,
                max_ev100: 8.0,
                ..auto
            },
            "min_ev100",
        ),
        (
            AutoExposure {
                speed_up: 0.0,
                ..auto
            },
            "speed_up",
        ),
        (
            AutoExposure {
                speed_down: -1.0,
                ..auto
            },
            "speed_down",
        ),
        (
            AutoExposure {
                speed_up: f32::NAN,
                ..auto
            },
            "speed_up",
        ),
        (
            AutoExposure {
                low_percent: -1.0,
                ..auto
            },
            "low_percent",
        ),
        (
            AutoExposure {
                high_percent: 101.0,
                ..auto
            },
            "high_percent",
        ),
        (
            AutoExposure {
                low_percent: 90.0,
                high_percent: 90.0,
                ..auto
            },
            "low_percent",
        ),
    ];
    for (bad, field) in cases {
        let exposure = Exposure {
            mode: ExposureMode::Auto(bad),
            compensation: 0.0,
        };
        let err = exposure.validate().expect_err(field).to_string();
        assert!(err.contains(field), "{field}: {err}");
    }
    let err = Exposure {
        compensation: f32::NAN,
        ..Exposure::default()
    }
    .validate()
    .unwrap_err();
    assert!(err.to_string().contains("compensation"), "{err}");
    assert!(Exposure::default().validate().is_ok());
    assert!(
        Exposure {
            mode: ExposureMode::Auto(auto),
            compensation: -2.0
        }
        .validate()
        .is_ok()
    );

    let err = auto.adapt(1.0, 2.0, -0.1).unwrap_err();
    assert!(err.to_string().contains("dt"), "{err}");
    let err = auto.adapt(f32::NAN, 2.0, 0.1).unwrap_err();
    assert!(err.to_string().contains("current"), "{err}");
    let err =
        Histogram::from_pixels(&[[1.0; 3]; 4], (nz(2), nz(2)), 0.0, Metering::Average).unwrap_err();
    assert!(err.to_string().contains("exposure"), "{err}");
    assert!(matches!(
        Histogram::from_pixels(&[[1.0; 3]; 3], (nz(2), nz(2)), 1.0, Metering::Average),
        Err(ExposureError::ImageSize {
            expected: 4,
            got: 3,
            ..
        })
    ));
    assert!(matches!(
        Histogram::from_pixels(&[[1.0; 3]; 5], (nz(2), nz(2)), 1.0, Metering::Average),
        Err(ExposureError::ImageSize {
            expected: 4,
            got: 5,
            ..
        })
    ));
    // The bounds themselves are allowed: min = max, 0 and 100 percent.
    let edges = AutoExposure {
        min_ev100: 7.0,
        max_ev100: 7.0,
        low_percent: 0.0,
        high_percent: 100.0,
        ..auto
    };
    assert_eq!(edges.validate(), Ok(()));
    for (args, field) in [
        ((0.0, 0.01, 100.0), "aperture"),
        ((2.8, -1.0, 100.0), "shutter_s"),
        ((2.8, 0.01, f32::NAN), "iso"),
    ] {
        let err = ev100_from_camera(args.0, args.1, args.2).unwrap_err();
        assert!(err.to_string().contains(field), "{field}: {err}");
    }
}

/// EV100 = log2(N² / t · 100 / S) (Lagarde & de Rousiers 2014, eq. 9).
#[test]
fn ev100_from_camera_matches_lagarde() {
    let close = |got: f32, want: f32| assert!((got - want).abs() < 1e-4, "{got} vs {want}");
    close(ev100_from_camera(1.0, 1.0, 100.0).unwrap(), 0.0);
    // Sunny 16: f/16, 1/125 s at ISO 125 → log2(256 · 125 · 100 / 125) = log2(25 600).
    close(
        ev100_from_camera(16.0, 1.0 / 125.0, 125.0).unwrap(),
        25_600f32.log2(),
    );
    // f/1.4, 1/60 s, ISO 100 → log2(1.96 · 60).
    close(
        ev100_from_camera(1.4, 1.0 / 60.0, 100.0).unwrap(),
        (1.96f32 * 60.0).log2(),
    );
    // Doubling the ISO is one stop less EV100.
    close(
        ev100_from_camera(4.0, 0.01, 200.0).unwrap(),
        ev100_from_camera(4.0, 0.01, 100.0).unwrap() - 1.0,
    );
}

/// A camera saved before 16.2 (no `exposure`) loads as Manual with no compensation.
#[test]
fn cameras_without_exposure_load_as_auto() {
    // Changed deliberately at M16's gate (16.8, ADR-0345): auto-exposure is the default; a
    // camera that should keep its `exposure_ev100` says `mode: Manual`.
    let camera: Camera = serde_json::from_str(r#"{"exposure_ev100": 9.0}"#).unwrap();
    assert_eq!(camera.exposure, Exposure::default());
    assert_eq!(
        camera.exposure.mode,
        ExposureMode::Auto(AutoExposure::default())
    );
    let manual: Exposure = serde_json::from_str(r#"{"mode": "Manual"}"#).unwrap();
    assert_eq!(manual.mode, ExposureMode::Manual);
    let auto: Exposure = serde_json::from_str(r#"{"mode": {"Auto": {}}}"#).unwrap();
    assert_eq!(auto.auto(), Some(&AutoExposure::default()));
}

/// The percentile EV the `exposure_histogram` view marks (M16 16.7a): the EV100 below which that
/// share of the weight lies, interpolated inside its bin; none for an empty histogram.
#[test]
fn percentile_ev100_finds_where_the_weight_crosses_the_percent() {
    use concordia_render_types::exposure::{BINS, EV100_OFFSET, Histogram, LOG2_MAX, LOG2_MIN};
    let width = (LOG2_MAX - LOG2_MIN) / BINS as f32;
    let ev_at = |edge: f32| LOG2_MIN + edge * width + EV100_OFFSET;
    assert_eq!(Histogram::default().percentile_ev100(50.0), None);
    let mut h = Histogram::default();
    h.bins[10] = 30;
    h.bins[20] = 70;
    assert!((h.percentile_ev100(0.0).unwrap() - ev_at(10.0)).abs() < 1e-4);
    assert!((h.percentile_ev100(15.0).unwrap() - ev_at(10.5)).abs() < 1e-4);
    assert!((h.percentile_ev100(30.0).unwrap() - ev_at(11.0)).abs() < 1e-4);
    assert!((h.percentile_ev100(65.0).unwrap() - ev_at(20.5)).abs() < 1e-4);
    assert!((h.percentile_ev100(100.0).unwrap() - ev_at(21.0)).abs() < 1e-4);
    let mut one = Histogram::default();
    one.bins[0] = 4;
    assert!((one.percentile_ev100(50.0).unwrap() - ev_at(0.5)).abs() < 1e-4);
}

/// A percent outside 0–100 is clamped to it: above 100 is the top of the weight, below 0 its
/// bottom (never `None` while something was weighed).
#[test]
fn percentile_ev100_clamps_the_percent_to_0_100() {
    use concordia_render_types::exposure::Histogram;
    let mut h = Histogram::default();
    h.bins[10] = 30;
    h.bins[20] = 70;
    assert_eq!(h.percentile_ev100(150.0), h.percentile_ev100(100.0));
    assert_eq!(h.percentile_ev100(-5.0), h.percentile_ev100(0.0));
    assert!(h.percentile_ev100(150.0).is_some());
}

/// The meter's calibration (ADR-0345) brightens the auto target by its stops before the clamp,
/// and is refused when not finite or past ±15 stops.
#[test]
fn calibration_brightens_the_auto_target() {
    let plain = AutoExposure {
        calibration_ev: 0.0,
        ..AutoExposure::default()
    };
    let calibrated = AutoExposure {
        calibration_ev: 1.5,
        ..plain
    };
    assert_eq!(plain.target_ev100(8.0), 8.0);
    assert_eq!(calibrated.target_ev100(8.0), 6.5, "1.5 stops brighter");
    assert_eq!(calibrated.target_ev100(-30.0), -4.0, "still clamped to min");
    for bad in [f32::NAN, 16.0, -16.0] {
        let err = AutoExposure {
            calibration_ev: bad,
            ..plain
        }
        .validate()
        .unwrap_err();
        assert!(err.to_string().contains("calibration_ev"), "{err}");
    }
}

/// The ±15-stop bound is inclusive, and a non-finite calibration is named as such.
#[test]
fn calibration_bounds_are_inclusive_and_non_finite_is_refused() {
    for edge in [15.0, -15.0] {
        let auto = AutoExposure {
            calibration_ev: edge,
            ..AutoExposure::default()
        };
        assert_eq!(auto.validate(), Ok(()), "{edge} is within ±15");
    }
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let err = AutoExposure {
            calibration_ev: bad,
            ..AutoExposure::default()
        }
        .validate()
        .unwrap_err();
        assert!(
            matches!(
                err,
                ExposureError::NotFinite {
                    field: "auto.calibration_ev",
                    ..
                }
            ),
            "{bad}: {err}"
        );
    }
}
