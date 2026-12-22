//! The post defaults at M16's gate (ADR-0345): a camera blooms and auto-exposes unless pinned, and
//! `Camera::post_off` is the camera every scene rendered with before the flip.

use concordia_render_types::{
    AutoExposure, Bloom, Camera, DepthOfField, Exposure, ExposureMode, Grading, Lens, Metering,
    MotionBlur,
};

/// The bloom every camera had before the flip (16.1's defaults, written out).
fn pre_flip_bloom() -> Bloom {
    Bloom {
        intensity: 0.0,
        threshold: 0.0,
        knee: 0.5,
        radius: 1.0,
        ..Bloom::default()
    }
}

/// The exposure every camera had before the flip (16.2's defaults, written out).
fn pre_flip_exposure() -> Exposure {
    Exposure {
        mode: ExposureMode::Manual,
        compensation: 0.0,
    }
}

#[test]
fn camera_defaults_turn_bloom_and_auto_exposure_on() {
    let camera = Camera::default();
    assert!(camera.bloom.is_on(), "bloom is on: {:?}", camera.bloom);
    assert_eq!(
        camera.bloom.threshold, 0.0,
        "everything blooms (Unreal's −1)"
    );
    assert_eq!(camera.bloom, Bloom::default());
    let auto = camera.exposure.auto().copied();
    assert_eq!(
        auto,
        Some(AutoExposure {
            min_ev100: -4.0,
            max_ev100: 16.0,
            speed_up: 3.0,
            speed_down: 1.0,
            low_percent: 80.0,
            high_percent: 95.0,
            metering: Metering::Average,
            calibration_ev: 1.5,
        }),
        "auto-exposure with the refinement's defaults"
    );
    assert_eq!(camera.exposure, Exposure::default());
    assert_eq!(camera.bloom.validate(), Ok(()));
    assert_eq!(camera.exposure.validate(), Ok(()));
}

/// 16.8's measurements (ADR-0345): bloom 0.1 holds the dark room's look, and the meter's
/// +1.5-stop calibration brings auto-exposure to the dark room's and atrium's tuned manual EV.
/// Compensation stays 0, so Manual is untouched.
#[test]
fn the_defaults_are_the_measured_values() {
    let camera = Camera::default();
    assert_eq!(camera.bloom.intensity, 0.1);
    assert_eq!(
        camera.bloom.intensity,
        concordia_render_types::bloom::DEFAULT_INTENSITY
    );
    assert_eq!(
        camera.exposure.compensation, 0.0,
        "compensation is the user's"
    );
    let auto = camera.exposure.auto().expect("auto by default");
    assert_eq!(auto.calibration_ev, 1.5);
    assert_eq!(
        auto.calibration_ev,
        concordia_render_types::exposure::DEFAULT_CALIBRATION_EV
    );
}

/// A camera written `exposure: (mode: Manual)` with no compensation exposes exactly as every
/// camera did before the flip: its own `exposure_ev100`, nothing added.
#[test]
fn manual_without_compensation_renders_as_before_the_flip() {
    let camera: Camera =
        serde_json::from_str(r#"{"exposure_ev100": 9.0, "exposure": {"mode": "Manual"}}"#).unwrap();
    assert_eq!(camera.exposure, pre_flip_exposure());
    assert_eq!(
        camera.exposure().to_bits(),
        (1.0 / (1.2 * 2f32.powf(9.0))).to_bits(),
        "Manual at EV100 9, bit for bit"
    );
    let pinned = Camera {
        exposure_ev100: 9.0,
        ..Camera::default()
    }
    .post_off();
    assert_eq!(camera.exposure().to_bits(), pinned.exposure().to_bits());
}

#[test]
fn the_other_effects_stay_off() {
    let camera = Camera::default();
    assert_eq!(camera.lens, Lens::default());
    assert!(!camera.lens.is_on(true), "vignette, grain, CA and dirt off");
    assert!(!camera.depth_of_field.enabled);
    assert_eq!(camera.depth_of_field, DepthOfField::default());
    assert!(!camera.motion_blur.is_on());
    assert_eq!(camera.motion_blur, MotionBlur::default());
    assert_eq!(camera.grading, Grading::default());
}

#[test]
fn post_off_is_the_pre_flip_camera() {
    let pinned = Camera::default().post_off();
    assert_eq!(pinned.bloom, pre_flip_bloom());
    assert_eq!(pinned.exposure, pre_flip_exposure());
    assert!(!pinned.bloom.is_on());
    assert_eq!(
        pinned.exposure().to_bits(),
        (1.0 / (1.2 * 2f32.powf(15.0))).to_bits(),
        "Manual at EV100 15 with no compensation"
    );
    let rest = Camera {
        bloom: Camera::default().bloom,
        exposure: Camera::default().exposure,
        ..pinned.clone()
    };
    assert_eq!(rest, Camera::default(), "only bloom and exposure change");
}

#[test]
fn post_off_keeps_the_rest_of_a_camera() {
    let tuned = Camera {
        exposure_ev100: 7.5,
        bloom: Bloom {
            threshold: 2.0,
            knee: 0.25,
            ..Bloom::default()
        },
        ..Camera::default()
    };
    let pinned = tuned.clone().post_off();
    assert_eq!(pinned.exposure_ev100, 7.5);
    assert_eq!(
        (
            pinned.bloom.threshold,
            pinned.bloom.knee,
            pinned.bloom.radius
        ),
        (2.0, 0.25, tuned.bloom.radius),
        "only the intensity is pinned"
    );
    assert_eq!(pinned.bloom.intensity, 0.0);
    assert_eq!(pinned.exposure, pre_flip_exposure());
    assert_eq!(pinned.clone().post_off(), pinned, "idempotent");
}

#[test]
fn partial_post_settings_keep_the_defaults() {
    let camera: Camera = serde_json::from_str(r#"{"bloom": {"threshold": 1.0}}"#).unwrap();
    assert!(camera.bloom.is_on(), "naming a threshold keeps bloom on");
    let camera: Camera = serde_json::from_str(r#"{"exposure": {"compensation": 1.0}}"#).unwrap();
    assert!(
        camera.exposure.auto().is_some(),
        "naming a compensation keeps auto"
    );
    let camera: Camera = serde_json::from_str(r#"{"exposure_ev100": 9.0}"#).unwrap();
    assert_eq!(camera.exposure, Exposure::default());
    assert_eq!(camera.bloom, Bloom::default());
}

#[test]
fn pinned_cameras_round_trip_post_off() {
    let pinned = Camera::default().post_off();
    let text = serde_json::to_string(&pinned).unwrap();
    let back: Camera = serde_json::from_str(&text).unwrap();
    assert_eq!(back, pinned);
    let written: Camera =
        serde_json::from_str(r#"{"bloom": {"intensity": 0.0}, "exposure": {"mode": "Manual"}}"#)
            .unwrap();
    assert!(!written.bloom.is_on());
    assert_eq!(written.exposure.mode, ExposureMode::Manual);
}

#[test]
fn post_off_drops_a_tuned_compensation() {
    let tuned = Camera {
        exposure: Exposure {
            mode: ExposureMode::Manual,
            compensation: 1.5,
        },
        ..Camera::default()
    };
    assert_eq!(tuned.post_off().exposure, pre_flip_exposure());
}

#[test]
fn reference_is_the_default_camera_pinned() {
    let reference = Camera::reference();
    assert_eq!(reference, Camera::default().post_off());
    assert!(!reference.bloom.is_on(), "no bloom");
    assert_eq!(reference.exposure, pre_flip_exposure(), "Manual, no stops");
}

#[test]
fn compensation_brightens_the_camera_exposure() {
    let at = |compensation: f32| Camera {
        exposure_ev100: 10.0,
        exposure: Exposure {
            mode: ExposureMode::Manual,
            compensation,
        },
        ..Camera::default()
    };
    let plain = at(0.0).exposure();
    assert_eq!(at(1.0).exposure(), plain * 2.0, "+1 stop doubles it");
    assert_eq!(at(-1.0).exposure(), plain / 2.0, "−1 stop halves it");
}
