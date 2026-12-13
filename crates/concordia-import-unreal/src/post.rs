//! Post-processing (bundle 1.3, M16 16.7c): a camera's own `FPostProcessSettings` and a
//! post-process volume's onto interchange `IxPost`. Only overridden fields are in the bundle.
//! The highest-priority unbound volume reaches the level's cameras through interchange's
//! environment `post`; bounded volumes wait for the backlog's post-process volumes.

use concordia_interchange::{
    IxColorCorrection, IxComponent, IxEnvironment, IxExposureMode, IxId, IxNode, IxPhysicalCamera,
    IxPost, ReportCategory, Severity,
};
use serde_json::{Map, Value};

use crate::level::{Cx, Props};
use crate::report::At;

const C: ReportCategory = ReportCategory::Camera;
/// The backlog item bounded volumes wait for.
pub(crate) const VOLUMES_ITEM: &str = "post-process volumes";
/// Unreal's defaults for the physical camera (Epic's docs: f/4, 1/60 s, ISO 100).
const FSTOP: f64 = 4.0;
const SHUTTER_PER_S: f64 = 60.0;
const ISO: f64 = 100.0;
/// The white-balance neutral (Unreal's default `WhiteTemp`).
const NEUTRAL_K: f64 = 6500.0;

/// A volume actor's record (`post_process` in its actor record) → the actor's node.
pub(crate) fn map_volume(raw: &Value, actor: &mut IxNode, at: &At, cx: &mut Cx<'_>) {
    let at = at.with("post_process");
    let Some(volume) = raw.get("post_process").and_then(Value::as_object) else {
        cx.report.add(
            Severity::NeedsAgent,
            C,
            &at,
            "post_volume",
            "the post-process volume has no settings in the bundle (exported before bundle 1.3); \
             re-export it",
        );
        return;
    };
    let flag = |k: &str, d: bool| volume.get(k).and_then(Value::as_bool).unwrap_or(d);
    let number = |k: &str, d: f64| volume.get(k).and_then(Value::as_f64).unwrap_or(d);
    let empty = Map::new();
    let settings = volume
        .get("settings")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    if !flag("enabled", true) {
        keep(actor, volume);
        cx.report.add(
            Severity::Dropped,
            C,
            &at,
            "post_volume",
            "the post-process volume is disabled in Unreal; its settings are kept in provenance",
        );
        return;
    }
    if !flag("unbound", false) {
        keep(actor, volume);
        cx.report.add(
            Severity::NeedsAgent,
            C,
            &at,
            "post_volume",
            format!(
                "a bounded post-process volume (priority {}, blend radius {} cm) applies only \
                 inside its brush; the engine keeps post settings on cameras until the backlog's \
                 {VOLUMES_ITEM}, so its settings are kept in provenance",
                number("priority", 0.0),
                number("blend_radius", 0.0)
            ),
        );
        return;
    }
    let mut post = settings_post(settings, &at.with("settings"), cx);
    post.weight = number("blend_weight", 1.0).clamp(0.0, 1.0);
    actor
        .components
        .push(IxComponent::Environment(IxEnvironment {
            fog: None,
            sky: None,
            post: Some(post),
            post_priority: number("priority", 0.0),
            ..Default::default()
        }));
}

/// Keeps a volume's record in provenance.
fn keep(actor: &mut IxNode, volume: &Map<String, Value>) {
    actor.components.push(IxComponent::Unknown {
        source_type: "PostProcessVolume:post_process".to_owned(),
        raw: Value::Object(volume.clone()),
    });
}

/// A camera's own settings (`post_process_settings`, `post_process_blend_weight`).
pub(crate) fn camera_post(props: &Props<'_>, at: &At, cx: &mut Cx<'_>) -> Option<IxPost> {
    let weight = props.f64("post_process_blend_weight").unwrap_or(1.0);
    let settings = props.get("post_process_settings")?.as_object()?;
    if settings.is_empty() {
        return None;
    }
    let mut post = settings_post(settings, &at.with("post_process_settings"), cx);
    post.weight = weight.clamp(0.0, 1.0);
    Some(post)
}

/// Overridden `FPostProcessSettings` fields → `IxPost`; unknown fields are reported.
pub(crate) fn settings_post(settings: &Map<String, Value>, at: &At, cx: &mut Cx<'_>) -> IxPost {
    let p = Props::new(settings);
    let mut post = IxPost::default();
    bloom(&p, &mut post, at, cx);
    exposure(&p, &mut post, at, cx);
    depth_of_field(&p, &mut post);
    motion_blur(&p, &mut post);
    grading(&p, &mut post, at, cx);
    lens(&p, &mut post, at, cx);
    for (key, value) in p.leftovers() {
        cx.report.add(
            Severity::Dropped,
            C,
            &at.with(&key),
            &key,
            format!("post setting {key} = {value} has no engine equivalent"),
        );
    }
    post
}

fn bloom(p: &Props<'_>, post: &mut IxPost, at: &At, cx: &mut Cx<'_>) {
    if let Some(i) = p.f64("bloom_intensity") {
        let i = i.max(0.0);
        post.bloom.intensity = Some(i / (1.0 + i));
        cx.report.add(
            Severity::Approximated,
            C,
            &at.with("bloom_intensity"),
            "bloom_intensity",
            format!(
                "Unreal adds bloom (scene + bloom × {i}); the engine mixes it, so intensity is \
                 i / (1 + i) = {:.3} (ADR-0340). Unreal's image is {:.2} stops brighter; the \
                 exposure is left as set, and per-level sizes and tints are not mapped",
                i / (1.0 + i),
                (1.0 + i).log2()
            ),
        );
    }
    if let Some(t) = p.f64("bloom_threshold") {
        post.bloom.threshold = Some(t.max(0.0));
    }
}

fn exposure(p: &Props<'_>, post: &mut IxPost, at: &At, cx: &mut Cx<'_>) {
    let e = &mut post.exposure;
    e.compensation = p.f64("auto_exposure_bias");
    e.min_ev100 = p.f64("auto_exposure_min_brightness");
    e.max_ev100 = p.f64("auto_exposure_max_brightness");
    e.speed_up = p.f64("auto_exposure_speed_up");
    e.speed_down = p.f64("auto_exposure_speed_down");
    e.low_percent = p.f64("auto_exposure_low_percent");
    e.high_percent = p.f64("auto_exposure_high_percent");
    if e.min_ev100.is_some() || e.max_ev100.is_some() {
        cx.report.add(
            Severity::Info,
            C,
            &at.with("auto_exposure_min_brightness"),
            "exposure_range",
            "min and max brightness are read as EV100 (Unreal's \"Extend default luminance \
             range\", on by default since 5.0)",
        );
    }
    let physical = p
        .bool("auto_exposure_apply_physical_camera_exposure")
        .unwrap_or(true);
    let camera = IxPhysicalCamera {
        aperture: p.f64("depth_of_field_fstop").unwrap_or(FSTOP),
        shutter_s: 1.0 / p.f64("camera_shutter_speed").unwrap_or(SHUTTER_PER_S),
        iso: p.f64("camera_iso").unwrap_or(ISO),
    };
    e.mode = match p.str("auto_exposure_method") {
        Some("AEM_MANUAL") => Some(IxExposureMode::Manual),
        Some("AEM_HISTOGRAM") => Some(IxExposureMode::Auto),
        Some(other) => {
            cx.report.add(
                Severity::Approximated,
                C,
                &at.with("auto_exposure_method"),
                "auto_exposure_method",
                format!("{other} is metered with the engine's 64-bin histogram"),
            );
            Some(IxExposureMode::Auto)
        }
        None => None,
    };
    if e.mode == Some(IxExposureMode::Manual) {
        match physical {
            true => e.camera = Some(camera),
            // Unreal's manual exposure without the physical camera is a scale of 1.
            false => e.ev100 = Some(-(1.2f64).log2()),
        }
    }
}

fn depth_of_field(p: &Props<'_>, post: &mut IxPost) {
    let d = &mut post.depth_of_field;
    d.aperture = p.f64("depth_of_field_fstop");
    d.sensor_width = p.f64("depth_of_field_sensor_width");
    if let Some(focus) = p.f64("depth_of_field_focal_distance") {
        d.enabled = Some(focus > 0.0);
        d.focus_distance = (focus > 0.0).then_some(focus);
    }
}

fn motion_blur(p: &Props<'_>, post: &mut IxPost) {
    let m = &mut post.motion_blur;
    m.amount = p.f64("motion_blur_amount");
    m.max = p.f64("motion_blur_max").map(|percent| percent / 100.0);
    m.target_fps = p.f64("motion_blur_target_fps");
}

fn grading(p: &Props<'_>, post: &mut IxPost, at: &At, cx: &mut Cx<'_>) {
    let g = &mut post.grading;
    let kelvin = p.f64("white_temp");
    g.temperature = match (p.str("temperature_type"), kelvin) {
        (Some("TEMP_COLOR_TEMPERATURE"), Some(k)) if k > 0.0 => {
            // The light's colour, not its balance: mirror it about the neutral in mireds.
            let mirror = 2.0 / NEUTRAL_K - 1.0 / k;
            Some(if mirror > 0.0 { 1.0 / mirror } else { 25000.0 })
        }
        (_, k) => k,
    };
    g.tint = p.f64("white_tint");
    for (range, out) in [
        ("", &mut g.global),
        ("_shadows", &mut g.shadows),
        ("_midtones", &mut g.midtones),
        ("_highlights", &mut g.highlights),
    ] {
        *out = correction(p, range);
    }
    g.shadows_max = p.f64("color_correction_shadows_max");
    g.highlights_min = p.f64("color_correction_highlights_min");
    g.lut_intensity = p.f64("color_grading_intensity");
    if let Some(lut) = p.str("color_grading_lut") {
        cx.report.add(
            Severity::NeedsAgent,
            C,
            &at.with("color_grading_lut"),
            "color_grading_lut",
            format!(
                "the colour grading LUT {lut} is a 256 × 16 strip texture; the engine's LUTs are \
                 .cube files and there is no strip importer yet, so convert it to a .cube and \
                 set grading.lut"
            ),
        );
    }
}

fn correction(p: &Props<'_>, range: &str) -> IxColorCorrection {
    let v4 = |op: &str| {
        p.get(&format!("color_{op}{range}"))
            .and_then(|v| serde_json::from_value::<[f64; 4]>(v.clone()).ok())
    };
    IxColorCorrection {
        saturation: v4("saturation"),
        contrast: v4("contrast"),
        gamma: v4("gamma"),
        gain: v4("gain"),
        offset: v4("offset"),
    }
}

fn lens(p: &Props<'_>, post: &mut IxPost, at: &At, cx: &mut Cx<'_>) {
    let l = &mut post.lens;
    l.vignette = p.f64("vignette_intensity");
    l.chromatic_aberration = p.f64("scene_fringe_intensity");
    l.chromatic_aberration_start = p.f64("chromatic_aberration_start_offset");
    l.grain = p.f64("film_grain_intensity");
    l.grain_size = p.f64("film_grain_texel_size");
    let ranges = [
        p.f64("film_grain_intensity_shadows"),
        p.f64("film_grain_intensity_midtones"),
        p.f64("film_grain_intensity_highlights"),
    ];
    if ranges.iter().any(Option::is_some) {
        let [s, m, h] = ranges.map(|v| v.unwrap_or(1.0).max(0.0));
        let dark = s.max(m);
        l.grain_response = Some(if dark > 0.0 {
            (1.0 - h / dark).clamp(0.0, 1.0)
        } else {
            0.0
        });
        cx.report.add(
            Severity::Approximated,
            C,
            &at.with("film_grain_intensity_highlights"),
            "film_grain_ranges",
            "per-range grain intensities become one luminance response: how much less grain \
             the highlights get than the darker ranges",
        );
    }
    l.dirt_intensity = p.f64("bloom_dirt_mask_intensity");
    if let Some(mask) = p.str("bloom_dirt_mask") {
        l.dirt = dirt_mask(mask, at, cx);
    }
}

/// The bundle image of a dirt mask texture, if exported.
fn dirt_mask(path: &str, at: &At, cx: &mut Cx<'_>) -> Option<IxId> {
    match cx.bundle.textures.get(path) {
        Some(info) => Some(IxId::new(format!("unreal:{}", info.object_path))),
        None => {
            let why = cx.bundle.skipped(path).unwrap_or("it is not in the bundle");
            cx.report.add(
                Severity::Dropped,
                C,
                &at.with("bloom_dirt_mask"),
                "bloom_dirt_mask",
                format!("dirt mask {path} is missing ({why}); no dirt is set"),
            );
            None
        }
    }
}
