//! `WorldEnvironment` post-processing (M16 16.7c): glow, tonemapping, adjustments and camera
//! attributes land on the scene's camera; SSAO, SSIL, SSR and SDFGI point to M9's Photon.

use concordia_interchange::testing::assert_no_silent_drop;
use concordia_interchange::*;
use concordia_render_types::{BloomBlend, Camera, ExposureMode, Tonemap, ev100_from_camera};

use crate::engine::*;
use crate::support::*;

/// A level with a camera and a `WorldEnvironment` whose `Environment` has `env` (and, given,
/// a camera-attributes resource of `attributes` = (type, properties)).
fn level(env: &str, attributes: Option<(&str, &str)>) -> String {
    let (attr_res, attr_prop) = match attributes {
        Some((kind, props)) => (
            format!("[sub_resource type=\"{kind}\" id=\"Attr\"]\n{props}\n\n"),
            "camera_attributes = SubResource(\"Attr\")\n",
        ),
        None => (String::new(), ""),
    };
    format!(
        "[gd_scene format=3]\n\n[ext_resource type=\"Texture3D\" path=\"res://grades/warm.cube\" \
         id=\"1_lut\"]\n\n[sub_resource type=\"Environment\" id=\"Env\"]\n{env}\n\n{attr_res}\
         [node name=\"Level\" type=\"Node3D\"]\n\n[node name=\"Eye\" type=\"Camera3D\" \
         parent=\".\"]\ncurrent = true\n\n[node name=\"World\" type=\"WorldEnvironment\" \
         parent=\".\"]\nenvironment = SubResource(\"Env\")\n{attr_prop}"
    )
}

/// The project with `scene` as `scenes/level.tscn` (and a `.cube` grade beside it).
fn project(scene: &str) -> Project {
    let p = Project::new();
    p.bytes(
        "grades/warm.cube",
        b"LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1\n",
    );
    p.write("scenes/level.tscn", scene);
    p
}

/// The environment's post settings as read.
fn post(doc: &IxDocument) -> IxPost {
    let level = scene(doc, "scenes/level.tscn");
    let IxComponent::Environment(env) = component(node(level, "World"), "Environment") else {
        unreachable!()
    };
    env.post
        .clone()
        .expect("the environment carries post settings")
}

/// The lowered camera.
fn camera(p: &Project, doc: &IxDocument) -> Camera {
    let plan = p.lower(doc);
    assert_no_silent_drop(doc, &plan);
    let s = read_scene(&plan, "level");
    let cam: Camera = get(entity(&s, "Eye"), "Camera");
    cam
}

fn no_entry_names_m16(entries: &[ReportEntry]) {
    let m16: Vec<_> = entries
        .iter()
        .filter(|e| e.message.contains("M16"))
        .map(|e| format!("{} {}", e.feature, e.message))
        .collect();
    assert!(m16.is_empty(), "post-processing is mapped now: {m16:#?}");
}

#[test]
fn world_environment_glow_maps_to_bloom() {
    // Additive glow is bloom with the Additive blend (M21 21.99).
    let p = project(&level(
        "glow_enabled = true\nglow_blend_mode = 0\nglow_intensity = 0.5\nglow_strength = 2.0\n\
         glow_hdr_threshold = 1.5\nglow_hdr_scale = 1.5\nglow_levels/2 = 1.0",
        None,
    ));
    let doc = p.read();
    let bloom = post(&doc).bloom;
    assert!(near(bloom.intensity.unwrap(), 0.5), "{bloom:?}");
    assert_eq!(bloom.blend, Some(IxBloomBlend::Additive));
    assert!(near(bloom.threshold.unwrap(), 1.5), "{bloom:?}");
    assert!(
        near(bloom.knee.unwrap(), 0.5),
        "scale / (2 · threshold): {bloom:?}"
    );
    let entries = &doc.report.entries;
    assert!(
        !entries
            .iter()
            .any(|e| e.feature == "environment/glow_blend_mode"),
        "the blend is modelled: {entries:#?}"
    );
    assert_reported(
        entries,
        "World",
        "environment/glow_strength",
        Severity::Approximated,
    );
    assert!(
        !reported(entries, "World", "environment/glow_*", Severity::NeedsAgent),
        "additive glow needs no agent"
    );
    no_entry_names_m16(entries);
    let cam = camera(&p, &doc);
    assert!((cam.bloom.intensity - 0.5).abs() < 1e-6, "{:?}", cam.bloom);
    assert_eq!(cam.bloom.blend, BloomBlend::Additive);
    assert!((cam.bloom.threshold - 1.5).abs() < 1e-6, "{:?}", cam.bloom);
    cam.bloom.validate().unwrap();

    // glow_bloom adds that share of the whole image to what glows; the threshold stays.
    let p = project(&level(
        "glow_enabled = true\nglow_blend_mode = 0\nglow_bloom = 0.2\nglow_hdr_threshold = 1.5",
        None,
    ));
    let doc = p.read();
    let bloom = post(&doc).bloom;
    assert_eq!((bloom.threshold, bloom.whole_image), (Some(1.5), Some(0.2)));
}

#[test]
fn screen_glow_maps_with_its_levels() {
    // No glow_blend_mode: Godot's default, Screen; levels × 6 for the engine's average.
    let p = project(&level("glow_enabled = true\nglow_intensity = 0.3", None));
    let doc = p.read();
    let bloom = post(&doc).bloom;
    assert!(near(bloom.intensity.unwrap(), 0.3), "{bloom:?}");
    assert_eq!(bloom.blend, Some(IxBloomBlend::Screen));
    let w = bloom.level_weights.clone().unwrap();
    for (got, want) in w.iter().zip([0.0, 4.8, 2.4, 0.6, 0.0, 0.0]) {
        assert!(near(*got, want), "{w:?}");
    }
    assert_eq!(bloom.luminance_cap, Some(12.0));
    assert!(
        !doc.report
            .entries
            .iter()
            .any(|e| e.feature == "environment/glow_blend_mode"),
        "screen glow is modelled"
    );
    let cam = camera(&p, &doc);
    assert!(cam.bloom.is_on());
    assert_eq!(cam.bloom.blend, BloomBlend::Screen);
}

#[test]
fn every_glow_blend_maps() {
    for (mode, blend, share) in [
        (2, IxBloomBlend::Softlight, 0.8),
        (3, IxBloomBlend::Replace, 0.8),
        (4, IxBloomBlend::Mix, 0.05),
    ] {
        let p = project(&level(
            &format!("glow_enabled = true\nglow_blend_mode = {mode}\nglow_intensity = 0.8"),
            None,
        ));
        let doc = p.read();
        let bloom = post(&doc).bloom;
        assert_eq!(bloom.blend, Some(blend), "mode {mode}");
        assert!(
            near(bloom.intensity.unwrap(), share),
            "mode {mode}: {bloom:?}"
        );
        assert!(
            !reported(
                &doc.report.entries,
                "World",
                "environment/glow_*",
                Severity::NeedsAgent
            ),
            "mode {mode}"
        );
        no_entry_names_m16(&doc.report.entries);
        let cam = camera(&p, &doc);
        cam.bloom.validate().unwrap();
        assert!(cam.bloom.is_on(), "mode {mode}");
    }
}

/// A non-positive `tonemap_exposure` has no log2; it imports as no compensation.
#[test]
fn nonpositive_tonemap_exposure_imports_as_no_compensation() {
    for exposure in ["0.0", "-1.0"] {
        let p = project(&level(&format!("tonemap_exposure = {exposure}"), None));
        let doc = p.read();
        assert_eq!(
            post(&doc).exposure.compensation,
            Some(0.0),
            "tonemap_exposure {exposure}"
        );
    }
}

#[test]
fn filmic_maps_to_the_filmic_tonemapper_with_its_white() {
    for (env, white) in [
        ("tonemap_mode = 2", 1.0),
        ("tonemap_mode = 2\ntonemap_white = 6.0", 6.0),
    ] {
        let p = project(&level(env, None));
        let doc = p.read();
        assert_eq!(
            post(&doc).tonemap,
            Some(IxTonemap::Filmic { white }),
            "{env}"
        );
        let entries = &doc.report.entries;
        assert!(
            !entries
                .iter()
                .any(|e| e.feature.starts_with("environment/tonemap")),
            "Filmic and its white are modelled exactly: {entries:#?}"
        );
        let plan = p.lower(&doc);
        assert_no_silent_drop(&doc, &plan);
        let cam: Camera = get(entity(&read_scene(&plan, "level"), "Eye"), "Camera");
        assert_eq!(
            cam.tonemap,
            Tonemap::Filmic {
                white: white as f32
            }
        );
    }
}

#[test]
fn adjustments_map_to_the_display_adjustment() {
    let p = project(&level(
        "tonemap_mode = 3\ntonemap_exposure = 2.0\nadjustment_enabled = true\n\
         adjustment_brightness = 1.2\nadjustment_contrast = 1.1\nadjustment_saturation = 0.8\n\
         adjustment_color_correction = ExtResource(\"1_lut\")",
        None,
    ));
    let doc = p.read();
    let settings = post(&doc);
    assert_eq!(settings.tonemap, Some(IxTonemap::AcesFitted));
    assert!(
        near(settings.exposure.compensation.unwrap(), 1.0),
        "log2 of tonemap_exposure"
    );
    let g = &settings.grading;
    assert_eq!(g.display_brightness, Some(1.2));
    assert_eq!(g.display_contrast, Some(1.1));
    assert_eq!(g.display_saturation, Some(0.8));
    assert_eq!(g.global.gain, None, "after the tonemapper, not the grade");
    assert_eq!(
        settings.grading.lut.as_ref().map(IxId::as_str),
        Some("godot:res://grades/warm.cube")
    );
    let entries = &doc.report.entries;
    assert!(
        !entries
            .iter()
            .any(|e| e.feature == "environment/adjustment_enabled"),
        "the adjustment is modelled: {entries:#?}"
    );
    assert_reported(
        entries,
        "World",
        "environment/tonemap_mode",
        Severity::Approximated,
    );
    no_entry_names_m16(entries);
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let cam: Camera = get(entity(&read_scene(&plan, "level"), "Eye"), "Camera");
    assert_eq!(cam.tonemap, Tonemap::AcesFitted);
    assert!((cam.exposure.compensation - 1.0).abs() < 1e-6);
    assert!((cam.grading.display.saturation - 0.8).abs() < 1e-6);
    assert!((cam.grading.display.brightness - 1.2).abs() < 1e-6);
    assert!((cam.grading.display.contrast - 1.1).abs() < 1e-6);
    cam.grading.validate().unwrap();
    let lut = cam.grading.lut.as_ref().expect("the .cube is the LUT");
    assert_eq!(
        path_of(&plan, lut),
        format!("{DEST}/assets/grades/warm.cube")
    );

    // An image LUT (a strip or a Texture3D) needs converting to a .cube first.
    let p = Project::new();
    p.bytes("grades/strip.png", b"\x89PNG fixture");
    p.write(
        "scenes/level.tscn",
        &level(
            "adjustment_enabled = true\nadjustment_color_correction = ExtResource(\"1_lut\")",
            None,
        )
        .replace("res://grades/warm.cube", "res://grades/strip.png"),
    );
    let doc = p.read();
    assert_eq!(post(&doc).grading.lut, None);
    assert_reported(
        &doc.report.entries,
        "World",
        "environment/adjustment_color_correction",
        Severity::NeedsAgent,
    );
}

#[test]
fn camera_attributes_practical_maps_auto_exposure_and_dof() {
    let p = project(&level(
        "background_mode = 1",
        Some((
            "CameraAttributesPractical",
            "auto_exposure_enabled = true\nauto_exposure_min_sensitivity = 50.0\n\
             auto_exposure_max_sensitivity = 1600.0\nauto_exposure_speed = 2.0\n\
             dof_blur_far_enabled = true\ndof_blur_far_distance = 20.0\ndof_blur_amount = 0.2",
        )),
    ));
    let doc = p.read();
    let entries = &doc.report.entries;
    assert_reported(
        entries,
        "World",
        "camera_attributes/auto_exposure_enabled",
        Severity::Approximated,
    );
    assert_reported(
        entries,
        "World",
        "camera_attributes/dof_blur_far_enabled",
        Severity::Approximated,
    );
    assert!(
        !reported(entries, "World", "camera_attributes", Severity::NeedsAgent),
        "camera attributes are mapped now"
    );
    no_entry_names_m16(entries);
    let cam = camera(&p, &doc);
    let ExposureMode::Auto(auto) = cam.exposure.mode else {
        panic!("auto exposure: {:?}", cam.exposure)
    };
    // Sensitivity stops around the unit camera (ISO 100 shows a unit sun on white as 1; 21.101).
    let unit = concordia_interchange::lower::unitless_ev100() as f32;
    assert!(
        (auto.min_ev100 - (unit - 4.0)).abs() < 1e-4,
        "ISO 1600: {auto:?}"
    );
    assert!(
        (auto.max_ev100 - (unit + 1.0)).abs() < 1e-4,
        "ISO 50: {auto:?}"
    );
    assert_eq!((auto.speed_up, auto.speed_down), (2.0, 2.0));
    cam.exposure.validate().unwrap();
    let dof = cam.depth_of_field;
    assert!(dof.enabled);
    assert!((dof.focus_distance - 20.0).abs() < 1e-5, "{dof:?}");
    assert!(
        (dof.max_coc - 0.05).abs() < 1e-6,
        "amount 0.2 is twice Godot's 0.1: {dof:?}"
    );
    dof.validate().unwrap();
}

#[test]
fn camera_attributes_physical_maps_exposure_and_dof() {
    let p = project(&level(
        "background_mode = 1",
        Some((
            "CameraAttributesPhysical",
            "exposure_aperture = 8.0\nexposure_shutter_speed = 250.0\nexposure_sensitivity = 200.0\n\
             frustum_focus_distance = 5.0\nfrustum_focal_length = 50.0",
        )),
    ));
    let doc = p.read();
    let exposure = post(&doc).exposure;
    let camera_triangle = exposure.camera.expect("a physical camera");
    assert_eq!(camera_triangle.aperture, 8.0);
    assert!(near(camera_triangle.shutter_s, 1.0 / 250.0));
    assert_eq!(camera_triangle.iso, 200.0);
    assert_reported(
        &doc.report.entries,
        "World",
        "camera_attributes/frustum_focal_length",
        Severity::Approximated,
    );
    no_entry_names_m16(&doc.report.entries);
    let cam = camera(&p, &doc);
    let want = ev100_from_camera(8.0, 1.0 / 250.0, 200.0).unwrap();
    assert!(
        (cam.exposure_ev100 - want).abs() < 1e-4,
        "{} vs {want}",
        cam.exposure_ev100
    );
    assert_eq!(cam.exposure.mode, ExposureMode::Manual);
    let dof = cam.depth_of_field;
    assert!(dof.enabled);
    assert_eq!((dof.aperture, dof.focus_distance), (8.0, 5.0));
}

#[test]
fn ssao_maps_and_ssil_ssr_sdfgi_point_to_m9() {
    let p = project(&level(
        "ssao_enabled = true\nssao_radius = 2.0\nssil_enabled = true\nssr_enabled = true\n\
         sdfgi_enabled = true",
        None,
    ));
    let doc = p.read();
    let entries = &doc.report.entries;
    for key in ["ssil_enabled", "ssr_enabled", "sdfgi_enabled"] {
        let feature = format!("environment/{key}");
        assert_reported(entries, "World", &feature, Severity::Approximated);
        let e = entries.iter().find(|e| e.feature == feature).unwrap();
        assert!(e.message.contains("M9"), "{}", e.message);
    }
    assert!(
        !entries
            .iter()
            .any(|e| e.feature.starts_with("environment/ssao")),
        "SSAO is the engine's screen-space AO now: {entries:#?}"
    );
    let ao = post(&doc).ambient_occlusion;
    assert_eq!((ao.intensity, ao.radius), (Some(2.0), Some(2.0)), "{ao:?}");
    no_entry_names_m16(entries);
    let plan = p.lower(&doc);
    assert_no_silent_drop(&doc, &plan);
    let cam: Camera = get(entity(&read_scene(&plan, "level"), "Eye"), "Camera");
    assert!(cam.ambient_occlusion.is_on());
    assert!((cam.ambient_occlusion.radius - 2.0).abs() < 1e-6);

    // Tuning with no equivalent is dropped, said so.
    let p = project(&level("ssao_enabled = true\nssao_sharpness = 0.5", None));
    let doc = p.read();
    assert_reported(
        &doc.report.entries,
        "World",
        "environment/ssao_sharpness",
        Severity::Dropped,
    );
}

#[test]
fn default_environment_writes_its_look_explicitly() {
    // No glow, no tonemap_mode: bloom off and Linear, set rather than left to the engine's
    // defaults (so 16.8's defaults don't change an import).
    let p = project(&level("background_mode = 1", None));
    let doc = p.read();
    let settings = post(&doc);
    assert_eq!(settings.bloom.intensity, Some(0.0), "glow off is bloom 0");
    assert_eq!(settings.tonemap, Some(IxTonemap::Linear), "Godot's default");
    assert!(
        !reported(
            &doc.report.entries,
            "World",
            "environment/tonemap_mode",
            Severity::Approximated
        ),
        "Linear is exact"
    );
    // Godot has no auto-exposure by default: Manual, with the compensation written (M16 16.8).
    assert_eq!(settings.exposure.mode, Some(IxExposureMode::Manual));
    assert_eq!(settings.exposure.compensation, Some(0.0));
    let cam = camera(&p, &doc);
    assert_eq!(cam.tonemap, Tonemap::Linear);
    assert_eq!(cam.bloom.intensity, 0.0);
    assert_eq!(
        cam.exposure.mode,
        ExposureMode::Manual,
        "{:?}",
        cam.exposure
    );
    assert_eq!(cam.exposure.compensation, 0.0);
}

/// Camera attributes without auto-exposure keep Godot's Manual look, compensation written even
/// at 0 (M16 16.8: the engine defaults to auto).
#[test]
fn attributes_without_auto_exposure_import_as_manual() {
    let p = project(&level(
        "background_mode = 1",
        Some(("CameraAttributesPractical", "exposure_multiplier = 1.0")),
    ));
    let doc = p.read();
    let e = post(&doc).exposure;
    assert_eq!(e.mode, Some(IxExposureMode::Manual), "{e:?}");
    assert_eq!(e.compensation, Some(0.0), "{e:?}");
    let cam = camera(&p, &doc);
    assert_eq!(cam.exposure.mode, ExposureMode::Manual);
    assert_eq!(cam.exposure.compensation, 0.0);
}

/// Godot's auto-exposure aims at `auto_exposure_scale` (carried as compensation), so the engine
/// meter's own calibration is written as 0; at scale 0.18 the compensation is written as 0.
#[test]
fn godot_auto_exposure_writes_no_meter_calibration() {
    let p = project(&level(
        "background_mode = 1",
        Some((
            "CameraAttributesPractical",
            "auto_exposure_enabled = true\nauto_exposure_scale = 0.18",
        )),
    ));
    let doc = p.read();
    let e = post(&doc).exposure;
    assert_eq!(e.calibration_ev, Some(0.0), "{e:?}");
    assert_eq!(
        e.compensation,
        Some(0.0),
        "middle grey is no compensation: {e:?}"
    );
    let cam = camera(&p, &doc);
    let ExposureMode::Auto(auto) = cam.exposure.mode else {
        panic!("auto exposure: {:?}", cam.exposure)
    };
    assert_eq!(auto.calibration_ev, 0.0);
    assert_eq!(cam.exposure.compensation, 0.0);
}

#[test]
fn glow_defaults_and_read_properties_are_not_reported_unread() {
    // Additive glow with no threshold: Godot's 1.0.
    let p = project(&level(
        "glow_enabled = true\nglow_blend_mode = 0\nglow_intensity = 1.0\nglow_hdr_scale = 1.0",
        None,
    ));
    let doc = p.read();
    let bloom = post(&doc).bloom;
    assert_eq!(bloom.threshold, Some(1.0), "Godot's default threshold");
    assert!(near(bloom.knee.unwrap(), 0.5), "{bloom:?}");
    // The glow properties the mapping read are not also reported as unread.
    for key in ["glow_intensity", "glow_hdr_scale", "glow_blend_mode"] {
        let feature = format!("environment/{key}");
        assert!(
            !doc.report
                .entries
                .iter()
                .any(|e| e.feature == feature && e.severity == Severity::Dropped),
            "{feature} was read: {:#?}",
            doc.report.entries
        );
    }
}

#[test]
fn practical_exposure_sums_multiplier_sensitivity_and_auto_scale() {
    // ×2 (1 stop) + ISO 200 (1 stop) + auto scale 0.36 = 2 × middle grey (1 stop).
    let p = project(&level(
        "background_mode = 1",
        Some((
            "CameraAttributesPractical",
            "exposure_multiplier = 2.0\nexposure_sensitivity = 200.0\n\
             auto_exposure_enabled = true\nauto_exposure_scale = 0.36",
        )),
    ));
    let doc = p.read();
    let e = post(&doc).exposure;
    assert!(near(e.compensation.unwrap(), 3.0), "{e:?}");
    let cam = camera(&p, &doc);
    assert!((cam.exposure.compensation - 3.0).abs() < 1e-5);
}

#[test]
fn practical_near_and_far_blur_focus_between_them() {
    let p = project(&level(
        "background_mode = 1",
        Some((
            "CameraAttributesPractical",
            "dof_blur_far_enabled = true\ndof_blur_far_distance = 20.0\n\
             dof_blur_near_enabled = true\ndof_blur_near_distance = 4.0",
        )),
    ));
    let doc = p.read();
    let d = post(&doc).depth_of_field;
    assert_eq!(d.enabled, Some(true));
    assert!(
        near(d.focus_distance.unwrap(), 12.0),
        "the ramps' middle: {d:?}"
    );
}

#[test]
fn physical_sensitivity_is_the_camera_not_compensation() {
    let p = project(&level(
        "background_mode = 1",
        Some((
            "CameraAttributesPhysical",
            "exposure_sensitivity = 400.0\nexposure_shutter_speed = 100.0",
        )),
    ));
    let doc = p.read();
    let e = post(&doc).exposure;
    // Compensation is always written since M16 16.8; the ISO adds no stops to it.
    assert_eq!(
        e.compensation,
        Some(0.0),
        "ISO goes into EV100, not compensation: {e:?}"
    );
    assert_eq!(e.camera.map(|c| c.iso), Some(400.0));
}

#[test]
fn physical_zero_shutter_sets_no_camera() {
    let p = project(&level(
        "background_mode = 1",
        Some(("CameraAttributesPhysical", "exposure_shutter_speed = 0.0")),
    ));
    let doc = p.read();
    assert!(post(&doc).exposure.camera.is_none(), "1/0 s is no shutter");
    camera(&p, &doc).exposure.validate().unwrap();
}

#[test]
fn physical_auto_exposure_range_maps_min_and_max() {
    let p = project(&level(
        "background_mode = 1",
        Some((
            "CameraAttributesPhysical",
            "auto_exposure_enabled = true\nauto_exposure_min_exposure_value = -2.0\n\
             auto_exposure_max_exposure_value = 12.0",
        )),
    ));
    let doc = p.read();
    let e = post(&doc).exposure;
    assert_eq!((e.min_ev100, e.max_ev100), (Some(-2.0), Some(12.0)));
    let cam = camera(&p, &doc);
    let ExposureMode::Auto(auto) = cam.exposure.mode else {
        panic!("auto: {:?}", cam.exposure)
    };
    assert_eq!((auto.min_ev100, auto.max_ev100), (-2.0, 12.0));
}

/// Godot 4.6.3 (M21 21.101, B6): with no `WorldEnvironment` at all a camera shows a white plane
/// under a unit sun as 1.0 too: the unit exposure, Linear and no glow are Godot's defaults.
#[test]
fn a_camera_with_no_environment_displays_a_unit_sun_on_white_as_one() {
    let p = project(
        "[gd_scene format=3]\n\n[node name=\"Level\" type=\"Node3D\"]\n\n\
         [node name=\"Eye\" type=\"Camera3D\" parent=\".\"]\ncurrent = true\n\n\
         [node name=\"Sun\" type=\"DirectionalLight3D\" parent=\".\"]\n\
         transform = Transform3D(1, 0, 0, 0, 0, 1, 0, -1, 0, 0, 10, 0)\nlight_energy = 1.0\n",
    );
    let doc = p.read();
    let level = scene(&doc, "scenes/level.tscn");
    let IxComponent::Camera(own) = component(node(level, "Eye"), "Camera") else {
        unreachable!()
    };
    let unit = concordia_interchange::lower::unitless_ev100();
    assert_eq!(own.post.as_ref().and_then(|p| p.exposure.ev100), Some(unit));
    let cam = camera(&p, &doc);
    assert_eq!(cam.tonemap, Tonemap::Linear);
    assert_eq!(cam.exposure.mode, ExposureMode::Manual);
    assert!(
        (f64::from(cam.exposure_ev100) - unit).abs() < 1e-5,
        "{cam:?}"
    );
    assert_eq!(
        cam.bloom.intensity, 0.0,
        "Godot has no glow without an environment"
    );
    let plan = p.lower(&doc);
    let sun: concordia_render_types::DirectionalLight = get(
        entity(&read_scene(&plan, "level"), "Sun"),
        "DirectionalLight",
    );
    for (albedo, godot) in [(1.0f32, 1.0f32), (0.5, 0.5)] {
        let shown = albedo * sun.illuminance_lux / std::f32::consts::PI * cam.exposure();
        assert!(
            (shown / godot - 1.0).abs() < 0.005,
            "albedo {albedo}: engine {shown}, Godot {godot}"
        );
    }
}

/// Godot 4.6.3 (M21 21.101): a white Lambert plane under a `DirectionalLight3D` of energy 1
/// straight down, tonemap Linear, exposure 1 and no camera attributes, displays 1.0 (and 0.5 at
/// albedo 0.5, so it isn't clipped). The engine gave 0.81 at its default EV100 15.
#[test]
fn no_camera_attributes_displays_a_unit_sun_on_white_as_one() {
    let scene = format!(
        "{}\n[node name=\"Sun\" type=\"DirectionalLight3D\" parent=\".\"]\n\
         transform = Transform3D(1, 0, 0, 0, 0, 1, 0, -1, 0, 0, 10, 0)\nlight_energy = 1.0\n",
        level(
            "background_mode = 1\ntonemap_mode = 0\ntonemap_exposure = 1.0",
            None
        )
    );
    let p = project(&scene);
    let doc = p.read();
    let plan = p.lower(&doc);
    let s = read_scene(&plan, "level");
    let cam: Camera = get(entity(&s, "Eye"), "Camera");
    assert_eq!(cam.tonemap, Tonemap::Linear);
    assert_eq!(cam.exposure.mode, ExposureMode::Manual);
    let sun: concordia_render_types::DirectionalLight = get(entity(&s, "Sun"), "DirectionalLight");
    for (albedo, godot) in [(1.0f32, 1.0f32), (0.5, 0.5)] {
        // Lambert at normal incidence: albedo · E / π, then the camera's exposure.
        let shown = albedo * sun.illuminance_lux / std::f32::consts::PI * cam.exposure();
        assert!(
            (shown / godot - 1.0).abs() < 0.005,
            "albedo {albedo}: engine {shown}, Godot {godot}"
        );
    }
}
