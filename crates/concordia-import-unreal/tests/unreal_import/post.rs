//! Post-processing (M16 16.7c, bundle 1.3): the highest-priority unbound post-process volume and
//! the camera's own settings land on the level's camera; bounded volumes need an agent.

use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;
use concordia_render_types::{Camera, ExposureMode, ev100_from_camera};
use serde_json::{Value, json};

use crate::common::*;

/// The level's one lowered camera.
fn lowered_camera(doc: &IxDocument, root: &std::path::Path) -> Camera {
    let plan = lowered(doc, root);
    assert_no_silent_drop(doc, &plan);
    let scene = plan
        .files
        .iter()
        .find(|f| f.path.ends_with("Courtyard.scene.ron"))
        .expect("the level's scene");
    let lower::PlannedContent::Text(text) = &scene.content else {
        panic!("scenes are text")
    };
    let cameras = concordia_scene::read_components::<Camera>(text, "Camera").unwrap();
    assert_eq!(cameras.len(), 1, "the level has one camera");
    cameras.into_iter().next().unwrap().1
}

fn volume_post(doc: &IxDocument, name: &str) -> Option<(IxPost, f64)> {
    node(doc, name).components.iter().find_map(|c| match c {
        IxComponent::Environment(IxEnvironment {
            post: Some(p),
            post_priority,
            ..
        }) => Some((p.clone(), *post_priority)),
        _ => None,
    })
}

#[test]
fn unreal_unbound_volume_maps_to_camera() {
    let doc = sample();
    let (post, priority) = volume_post(&doc, "PostProcessVolume_1").expect("the unbound volume");
    assert_eq!(priority, 1.0);
    let i = post.bloom.intensity.unwrap();
    assert!(close(i, 0.675 / 1.675, 1e-9), "ADR-0340's i / (1 + i): {i}");
    assert_eq!(post.bloom.threshold, Some(0.0), "Unreal's -1 is everything");
    let bloom = entries(&doc, "bloom_intensity");
    assert!(
        bloom.iter().any(|e| e.severity == Severity::Approximated
            && e.source_ref.object.ends_with("PostProcessVolume_1")),
        "{bloom:#?}"
    );

    let cam = lowered_camera(&doc, &sample_root());
    assert!(
        (f64::from(cam.bloom.intensity) - 0.675 / 1.675).abs() < 1e-6,
        "{:?}",
        cam.bloom
    );
    let ExposureMode::Auto(auto) = cam.exposure.mode else {
        panic!("histogram auto exposure: {:?}", cam.exposure)
    };
    assert_eq!((auto.min_ev100, auto.max_ev100), (-2.0, 14.0));
    assert_eq!((auto.low_percent, auto.high_percent), (75.0, 92.0));
    assert_eq!(
        cam.exposure.compensation, 0.0,
        "the camera's own bias wins over the volume's"
    );
    assert!(
        !cam.depth_of_field.enabled,
        "no focal distance is overridden"
    );
    assert!(
        (cam.depth_of_field.aperture - 2.8).abs() < 1e-6,
        "the cine lens's aperture"
    );

    // The rest of the settings, added to the volume (and a vignette and focus on the camera).
    let dir = edited(|root| {
        edit_json(root, LEVEL_FILE, |level| {
            let volume = &mut level_node(level, "PostProcessVolume_1")["components"][0]["Unknown"];
            let settings = &mut volume["raw"]["post_process"]["settings"];
            for (k, v) in [
                ("motion_blur_amount", json!(0.5)),
                ("motion_blur_max", json!(5.0)),
                ("motion_blur_target_fps", json!(30)),
                ("white_temp", json!(5000.0)),
                ("color_saturation", json!([1.0, 1.0, 1.0, 0.9])),
                ("color_gain_highlights", json!([1.1, 1.0, 0.9, 1.0])),
                ("vignette_intensity", json!(0.4)),
                ("scene_fringe_intensity", json!(0.5)),
                ("film_grain_intensity", json!(0.1)),
            ] {
                settings[k] = v;
            }
            let cam = camera_settings(level);
            cam["vignette_intensity"] = json!(0.2);
            cam["depth_of_field_focal_distance"] = json!(800.0);
        });
    });
    let doc = read(dir.path());
    let cam = lowered_camera(&doc, dir.path());
    assert_eq!(cam.motion_blur.amount, 0.5);
    assert!(
        (cam.motion_blur.max - 0.05).abs() < 1e-6,
        "Unreal's 5 % of the screen"
    );
    assert_eq!(cam.motion_blur.target_fps, Some(30.0));
    assert_eq!(cam.grading.white_balance.temperature, 5000.0);
    assert!((cam.grading.global.saturation[3] - 0.9).abs() < 1e-6);
    assert!((cam.grading.highlights.gain[0] - 1.1).abs() < 1e-6);
    assert!(
        (cam.lens.vignette.intensity - 0.2).abs() < 1e-6,
        "the camera's own setting wins"
    );
    assert_eq!(cam.lens.chromatic_aberration.intensity, 0.5);
    assert!((cam.lens.grain.intensity - 0.1).abs() < 1e-6);
    let dof = cam.depth_of_field;
    assert!(
        dof.enabled,
        "the camera's focal distance turns depth of field on"
    );
    assert!((dof.focus_distance - 8.0).abs() < 1e-4, "800 cm: {dof:?}");
    for (name, ok) in [
        ("bloom", cam.bloom.validate().is_ok()),
        ("exposure", cam.exposure.validate().is_ok()),
        ("dof", dof.validate().is_ok()),
        ("motion_blur", cam.motion_blur.validate().is_ok()),
        ("grading", cam.grading.validate().is_ok()),
        ("lens", cam.lens.validate().is_ok()),
    ] {
        assert!(ok, "{name} validates");
    }
}

/// The cine camera's raw `post_process_settings` in a level file.
fn camera_settings(level: &mut Value) -> &mut Value {
    let cam = level_node(level, "CineCameraActor_1")["components"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|c| c["Unknown"]["source_type"] == "CineCameraComponent")
        .unwrap();
    &mut cam["Unknown"]["raw"]["properties"]["post_process_settings"]
}

#[test]
fn bounded_volume_needs_an_agent() {
    let doc = sample();
    assert!(
        volume_post(&doc, "PostProcessVolume_2").is_none(),
        "bounded: not on the camera"
    );
    let e = entries(&doc, "post_volume")
        .into_iter()
        .find(|e| e.source_ref.object.ends_with("PostProcessVolume_2"))
        .expect("the bounded volume is reported");
    assert_eq!(e.severity, Severity::NeedsAgent);
    assert!(
        e.message.contains("post-process volumes"),
        "names the backlog item: {}",
        e.message
    );
    let kept = node(&doc, "PostProcessVolume_2").components.iter().any(
        |c| matches!(c, IxComponent::Unknown { raw, .. } if raw["settings"]["bloom_intensity"] == json!(2.0)),
    );
    assert!(kept, "its settings stay in provenance");
    let cam = lowered_camera(&doc, &sample_root());
    assert!(
        (f64::from(cam.bloom.intensity) - 0.675 / 1.675).abs() < 1e-6,
        "the unbound one's"
    );
}

#[test]
fn unreal_physical_camera_exposure_maps_ev100() {
    let dir = edited(|root| {
        edit_json(root, LEVEL_FILE, |level| {
            let settings = camera_settings(level);
            settings["auto_exposure_method"] = Value::from("AEM_MANUAL");
            settings["auto_exposure_apply_physical_camera_exposure"] = Value::from(true);
            settings["camera_iso"] = Value::from(400.0);
            settings["camera_shutter_speed"] = Value::from(125.0);
        });
    });
    let doc = read(dir.path());
    let cam = lowered_camera(&doc, dir.path());
    assert_eq!(
        cam.exposure.mode,
        ExposureMode::Manual,
        "the camera's manual method wins"
    );
    let want = ev100_from_camera(2.8, 1.0 / 125.0, 400.0).unwrap();
    assert!(
        (cam.exposure_ev100 - want).abs() < 1e-4,
        "{} vs {want}",
        cam.exposure_ev100
    );
    assert_eq!(
        cam.exposure.compensation, 0.0,
        "the camera's own bias, over the volume's 0.5"
    );
}
