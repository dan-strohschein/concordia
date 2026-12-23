//! `WorldEnvironment` post-processing (M16 16.7c): glow → bloom, tonemapping, adjustments →
//! the display adjustment, `CameraAttributes` → exposure and depth of field, all onto
//! interchange `IxPost` (lowering puts it on the scene's cameras). SSAO → screen-space AO
//! (M21 21.99); SSIL, SSR and SDFGI are M9 Photon's.

use std::collections::BTreeSet;

use concordia_interchange::{
    IxAmbientOcclusion, IxAssetKind, IxBloomBlend, IxExposure, IxExposureMode, IxPhysicalCamera,
    IxPost, IxTonemap, ReportCategory, Severity,
};

use super::res::Res;
use crate::map::value::{file_asset, file_id};
use crate::map::view::MappedNode;

const C: ReportCategory = ReportCategory::Environment;

/// `glow_blend_mode` values (Godot 4: Additive, Screen, Softlight, Replace, Mix) as the engine's.
const BLENDS: [IxBloomBlend; 5] = [
    IxBloomBlend::Additive,
    IxBloomBlend::Screen,
    IxBloomBlend::Softlight,
    IxBloomBlend::Replace,
    IxBloomBlend::Mix,
];
/// Godot's default blend mode (Screen).
const DEFAULT_BLEND: i64 = 1;
/// `glow_levels/1..=7` defaults (Godot 4's class reference).
const GODOT_LEVELS: [f64; 7] = [0.0, 0.8, 0.4, 0.1, 0.0, 0.0, 0.0];
/// The engine's bloom levels: its composite divides their sum by this many.
const ENGINE_LEVELS: f64 = concordia_render_types::bloom::MAX_LEVELS as f64;
/// The luminance the meter centres on (middle grey), for `auto_exposure_scale`.
const MIDDLE_GREY: f64 = 0.18;
/// Godot's default DoF blur amount, which the engine's default `max_coc` stands for.
const GODOT_BLUR_AMOUNT: f64 = 0.1;
const ENGINE_MAX_COC: f64 = 0.025;
/// The aperture fitted to Godot's distance-ramp DoF (a fast lens, so the blur reads).
const RAMP_APERTURE: f64 = 2.8;

/// Glow properties the mapping reads when glow maps.
const GLOW: [&str; 16] = [
    "glow_mix",
    "glow_enabled",
    "glow_blend_mode",
    "glow_intensity",
    "glow_strength",
    "glow_bloom",
    "glow_hdr_threshold",
    "glow_hdr_scale",
    "glow_hdr_luminance_cap",
    "glow_normalized",
    "glow_levels/1",
    "glow_levels/2",
    "glow_levels/3",
    "glow_levels/4",
    "glow_levels/5",
    "glow_levels/6",
];
const GLOW_LEVEL_7: &str = "glow_levels/7";
const ADJUSTMENT: [&str; 4] = [
    "adjustment_enabled",
    "adjustment_brightness",
    "adjustment_contrast",
    "adjustment_saturation",
];
const TONEMAP: [&str; 3] = ["tonemap_mode", "tonemap_exposure", "tonemap_white"];
const SSAO: [&str; 5] = [
    "ssao_enabled",
    "ssao_intensity",
    "ssao_radius",
    "ssao_power",
    "ssao_horizon",
];

/// What the environment's post mapping produced, and the properties it read.
pub(crate) struct EnvPost {
    pub post: IxPost,
    pub read: BTreeSet<&'static str>,
}

/// Godot's exposure without camera attributes: Manual, so the engine's auto default never
/// applies (M16 16.8), at the unit EV100 that shows a white surface under a unit sun as 1.0
/// (M21 21.101).
fn unit_exposure() -> IxExposure {
    IxExposure {
        mode: Some(IxExposureMode::Manual),
        ev100: Some(concordia_interchange::unitless_ev100()),
        ..IxExposure::default()
    }
}

/// What a Godot camera shows with no `WorldEnvironment` in its scene (M21 21.101): the unit
/// exposure, the Linear tonemapper and no glow, Godot's defaults.
pub(crate) fn no_environment() -> IxPost {
    let mut post = IxPost {
        exposure: unit_exposure(),
        tonemap: Some(IxTonemap::Linear),
        ..IxPost::default()
    };
    post.bloom.intensity = Some(0.0);
    post
}

/// The environment's glow, tonemapping and adjustments.
pub(crate) fn environment(env: &Res<'_>, out: &mut MappedNode) -> EnvPost {
    let mut r = EnvPost {
        post: IxPost::default(),
        read: BTreeSet::new(),
    };
    r.post.exposure = unit_exposure();
    glow(env, &mut r, out);
    tonemap(env, &mut r, out);
    adjustments(env, &mut r, out);
    ssao(env, &mut r);
    r
}

/// `ssao_enabled` → the camera's screen-space AO (M21 21.99) with Godot's radius, intensity,
/// power and horizon.
fn ssao(env: &Res<'_>, r: &mut EnvPost) {
    if !env.boolean("ssao_enabled", false) {
        return;
    }
    r.read.extend(SSAO);
    r.post.ambient_occlusion = IxAmbientOcclusion {
        intensity: Some(env.float("ssao_intensity", 2.0).max(0.0)),
        radius: Some(env.float("ssao_radius", 1.0).max(0.01)),
        power: Some(env.float("ssao_power", 1.5).max(0.01)),
        horizon: Some(env.float("ssao_horizon", 0.06).clamp(0.0, 1.0)),
    };
}

fn glow(env: &Res<'_>, r: &mut EnvPost, out: &mut MappedNode) {
    if !env.boolean("glow_enabled", false) {
        r.post.bloom.intensity = Some(0.0);
        r.read.insert("glow_enabled");
        return;
    }
    r.read.extend(GLOW);
    r.read.insert(GLOW_LEVEL_7);
    let blend = usize::try_from(env.int("glow_blend_mode", DEFAULT_BLEND))
        .ok()
        .and_then(|i| BLENDS.get(i).copied())
        .unwrap_or(IxBloomBlend::Screen);
    let intensity = env.float("glow_intensity", 0.3).max(0.0);
    let threshold = env.float("glow_hdr_threshold", 1.0).max(0.0);
    let scale = env.float("glow_hdr_scale", 2.0).max(0.0);
    let b = &mut r.post.bloom;
    b.blend = Some(blend);
    // Godot's glow is the sum of its weighted levels, scaled by glow_intensity before it is
    // blended (M21 21.99); the engine's composite averages its levels, so each weight is × 6.
    // In Mix, glow_mix is the share and glow_intensity scales the glow itself.
    let (share, glow_scale) = match blend {
        IxBloomBlend::Mix => (env.float("glow_mix", 0.05).clamp(0.0, 1.0), intensity),
        _ => (intensity, 1.0),
    };
    b.intensity = Some(share);
    b.level_weights = Some(level_weights(env, glow_scale * ENGINE_LEVELS));
    b.threshold = Some(threshold);
    b.knee = Some(match threshold > 0.0 {
        true => (scale / (2.0 * threshold)).clamp(0.0, 1.0),
        false => 0.5,
    });
    b.luminance_cap = Some(env.float("glow_hdr_luminance_cap", 12.0).max(0.0));
    b.whole_image = Some(env.float("glow_bloom", 0.0).clamp(0.0, 1.0));
    if env.float("glow_strength", 1.0) != 1.0 {
        out.note(
            Severity::Approximated,
            C,
            "environment/glow_strength",
            "environment/glow_strength",
            "the bloom chain's spread is fixed; glow_strength other than 1 is not modelled",
        );
    }
    if env.float(GLOW_LEVEL_7, 0.0) != 0.0 {
        out.note(
            Severity::Approximated,
            C,
            "environment/glow_levels/7",
            "environment/glow_levels/7",
            "the engine's bloom has six levels; Godot's seventh (blurriest) is left out",
        );
    }
    if env.get("glow_map").is_some() {
        r.read.extend(["glow_map", "glow_map_strength"]);
        out.note(
            Severity::Approximated,
            C,
            "environment/glow_map",
            "environment/glow_map",
            "the glow map (a texture tinting the glow) is not modelled",
        );
    }
}

/// `glow_levels/1..=6` (normalised to sum 1 when `glow_normalized`) × `scale`.
fn level_weights(env: &Res<'_>, scale: f64) -> Vec<f64> {
    let levels: Vec<f64> = (1..=6)
        .map(|i| {
            env.float(&format!("glow_levels/{i}"), GODOT_LEVELS[i - 1])
                .max(0.0)
        })
        .collect();
    let sum: f64 = levels.iter().sum();
    let norm = match env.boolean("glow_normalized", false) && sum > 0.0 {
        true => 1.0 / sum,
        false => 1.0,
    };
    levels.iter().map(|w| w * norm * scale).collect()
}

fn tonemap(env: &Res<'_>, r: &mut EnvPost, out: &mut MappedNode) {
    r.read.extend(TONEMAP);
    let white = env.float("tonemap_white", 1.0);
    let (op, exact) = match env.int("tonemap_mode", 0) {
        0 => (IxTonemap::Linear, true),
        2 => (IxTonemap::Filmic { white }, true),
        3 => (IxTonemap::AcesFitted, false),
        4 => (IxTonemap::AgX, true),
        1 => (IxTonemap::KhronosPbrNeutral, false),
        _ => (IxTonemap::AgX, false),
    };
    r.post.tonemap = Some(op);
    if !exact {
        out.note(
            Severity::Approximated,
            C,
            "environment/tonemap_mode",
            "environment/tonemap_mode",
            format!(
                "Godot's tonemapper {} has no exact engine twin; {op:?} is the nearest curve",
                env.int("tonemap_mode", 0)
            ),
        );
    }
    let exposure = env.float("tonemap_exposure", 1.0);
    let stops = if exposure > 0.0 { exposure.log2() } else { 0.0 };
    r.post.exposure.compensation = Some(stops);
    let filmic = matches!(op, IxTonemap::Filmic { .. });
    if env.get("tonemap_white").is_some() && !filmic {
        out.note(
            Severity::Approximated,
            C,
            "environment/tonemap_white",
            "environment/tonemap_white",
            "only the engine's filmic tonemapper has a white point; tonemap_white is not modelled",
        );
    }
}

fn adjustments(env: &Res<'_>, r: &mut EnvPost, out: &mut MappedNode) {
    if !env.boolean("adjustment_enabled", false) {
        return;
    }
    r.read.extend(ADJUSTMENT);
    // Godot adjusts after its tonemapper, on display values: the engine's display adjustment
    // (M21 21.99), not the scene-referred grade.
    let g = &mut r.post.grading;
    g.display_brightness = Some(env.float("adjustment_brightness", 1.0));
    g.display_contrast = Some(env.float("adjustment_contrast", 1.0));
    g.display_saturation = Some(env.float("adjustment_saturation", 1.0));
    lut(env, r, out);
}

fn lut(env: &Res<'_>, r: &mut EnvPost, out: &mut MappedNode) {
    let Some(value) = env.get("adjustment_color_correction") else {
        return;
    };
    let cube = env
        .external_path(value)
        .filter(|p| p.as_str().to_ascii_lowercase().ends_with(".cube"));
    let Some(path) = cube else {
        out.note(
            Severity::NeedsAgent,
            C,
            "environment/adjustment_color_correction",
            "environment/adjustment_color_correction",
            "the colour correction is an image (a strip, a Texture3D or a gradient); the engine's \
             LUTs are .cube files and there is no strip importer yet, so convert it to a .cube \
             and set grading.lut (kept in provenance)",
        );
        return;
    };
    r.read.insert("adjustment_color_correction");
    out.assets.push(file_asset(&path, IxAssetKind::Other));
    r.post.grading.lut = Some(file_id(&path));
}

/// How an `Environment` post property no mapping read is reported, if it is one.
pub(crate) fn judge(key: &str) -> Option<(Severity, String)> {
    if key.starts_with("ssao_") {
        // The screen-space AO maps (M21 21.99); its blur, detail pass and direct-light share don't.
        return Some((
            Severity::Dropped,
            "the engine's screen-space AO has no blur, detail pass or direct-light share; this \
             tuning has no equivalent"
                .to_owned(),
        ));
    }
    let photon = [
        ("ssil_", "indirect light"),
        ("ssr_", "reflections"),
        ("sdfgi_", "global illumination"),
    ];
    if let Some((_, what)) = photon.iter().find(|(p, _)| key.starts_with(p)) {
        return Some(match key.ends_with("_enabled") {
            true => (
                Severity::Approximated,
                format!(
                    "the engine's {what} comes from M9's Photon GI for every scene, not a \
                     screen-space pass"
                ),
            ),
            false => (
                Severity::Dropped,
                format!("M9's Photon GI computes {what} itself; this tuning has no equivalent"),
            ),
        });
    }
    let group = |prefix: &str, flag: &str| {
        key.starts_with(prefix).then(|| {
            (
                Severity::Dropped,
                format!("Godot ignores it while {flag} is off (or its blend mode is unmapped)"),
            )
        })
    };
    group("glow_", "glow_enabled").or_else(|| group("adjustment_", "adjustment_enabled"))
}

/// A `CameraAttributesPractical` or `CameraAttributesPhysical` over `post`.
pub(crate) fn attributes(attr: &Res<'_>, post: &mut IxPost, out: &mut MappedNode) {
    let mut read: BTreeSet<&str> = [
        "exposure_multiplier",
        "exposure_sensitivity",
        "auto_exposure_enabled",
        "auto_exposure_scale",
        "auto_exposure_speed",
    ]
    .into_iter()
    .collect();
    let physical = attr.type_name == "CameraAttributesPhysical";
    exposure_common(attr, physical, post, out);
    match physical {
        true => physical_attributes(attr, post, &mut read, out),
        false => practical_attributes(attr, post, &mut read, out),
    }
    attr.keep_unread(
        &read,
        "camera_attributes",
        C,
        &|_| {
            (
                Severity::Dropped,
                "the engine's camera has no equivalent setting".to_owned(),
            )
        },
        out,
    );
}

/// Multiplier, sensitivity and auto exposure, shared by both kinds.
fn exposure_common(attr: &Res<'_>, physical: bool, post: &mut IxPost, out: &mut MappedNode) {
    let e = &mut post.exposure;
    let mut stops = e.compensation.unwrap_or(0.0);
    let multiplier = attr.float("exposure_multiplier", 1.0);
    if multiplier > 0.0 {
        stops += multiplier.log2();
    }
    let iso = attr.float("exposure_sensitivity", 100.0);
    if !physical && iso > 0.0 {
        stops += (iso / 100.0).log2();
    }
    if attr.boolean("auto_exposure_enabled", false) {
        e.mode = Some(IxExposureMode::Auto);
        // Godot's target is `auto_exposure_scale` around middle grey, carried by the
        // compensation below: the engine's own meter calibration would add to it.
        e.calibration_ev = Some(0.0);
        let speed = attr.float("auto_exposure_speed", 0.5);
        e.speed_up = Some(speed);
        e.speed_down = Some(speed);
        let scale = attr.float("auto_exposure_scale", 0.4);
        if scale > 0.0 {
            stops += (scale / MIDDLE_GREY).log2();
        }
        out.note(
            Severity::Approximated,
            C,
            "camera_attributes/auto_exposure_enabled",
            "camera_attributes/auto_exposure_enabled",
            "Godot adapts at one speed towards auto_exposure_scale; the engine meters a 64-bin \
             histogram with separate up and down speeds (both set to Godot's) and centres on \
             middle grey, so the scale becomes log2(scale / 0.18) stops of compensation",
        );
    } else {
        e.mode = Some(IxExposureMode::Manual);
    }
    e.compensation = Some(stops);
}

/// EV100 of ISO `iso` on the unit camera, which shows a unit sun on white as 1.0 at ISO 100:
/// Practical has no aperture or shutter (M21 21.101).
fn unit_camera_ev100(iso: f64) -> f64 {
    concordia_interchange::unitless_ev100() + (100.0 / iso).log2()
}

fn practical_attributes(
    attr: &Res<'_>,
    post: &mut IxPost,
    read: &mut BTreeSet<&str>,
    out: &mut MappedNode,
) {
    read.extend([
        "auto_exposure_min_sensitivity",
        "auto_exposure_max_sensitivity",
        "dof_blur_far_enabled",
        "dof_blur_far_distance",
        "dof_blur_far_transition",
        "dof_blur_near_enabled",
        "dof_blur_near_distance",
        "dof_blur_near_transition",
        "dof_blur_amount",
    ]);
    if post.exposure.mode == Some(IxExposureMode::Auto) {
        let max_iso = attr.float("auto_exposure_max_sensitivity", 800.0);
        let min_iso = attr.float("auto_exposure_min_sensitivity", 0.0);
        post.exposure.min_ev100 = Some(match max_iso > 0.0 {
            true => unit_camera_ev100(max_iso),
            false => -10.0,
        });
        post.exposure.max_ev100 = Some(match min_iso > 0.0 {
            true => unit_camera_ev100(min_iso),
            false => 30.0,
        });
    }
    let far = attr.boolean("dof_blur_far_enabled", false);
    let near = attr.boolean("dof_blur_near_enabled", false);
    let d = &mut post.depth_of_field;
    d.enabled = Some(far || near);
    if !(far || near) {
        return;
    }
    let far_d = attr.float("dof_blur_far_distance", 10.0);
    let near_d = attr.float("dof_blur_near_distance", 2.0);
    d.focus_distance = Some(match (far, near) {
        (true, true) => 0.5 * (far_d + near_d),
        (true, false) => far_d,
        _ => near_d,
    });
    d.aperture = Some(RAMP_APERTURE);
    let amount = attr.float("dof_blur_amount", GODOT_BLUR_AMOUNT).max(0.0);
    d.max_coc = Some(ENGINE_MAX_COC * amount / GODOT_BLUR_AMOUNT);
    let which = if far { "far" } else { "near" };
    out.note(
        Severity::Approximated,
        C,
        &format!("camera_attributes/dof_blur_{which}_enabled"),
        &format!("camera_attributes/dof_blur_{which}_enabled"),
        format!(
            "Godot blurs by distance ramps (near/far distance and transition); the engine's \
             depth of field is a thin lens, fitted with its focus at the ramps' edge, f/{RAMP_APERTURE} \
             and a largest blur scaled by dof_blur_amount. Godot blurs after the opaque pass \
             without a TAA step (by design)"
        ),
    );
}

fn physical_attributes(
    attr: &Res<'_>,
    post: &mut IxPost,
    read: &mut BTreeSet<&str>,
    out: &mut MappedNode,
) {
    read.extend([
        "exposure_aperture",
        "exposure_shutter_speed",
        "auto_exposure_min_exposure_value",
        "auto_exposure_max_exposure_value",
        "frustum_focus_distance",
        "frustum_focal_length",
        "frustum_near",
        "frustum_far",
    ]);
    let aperture = attr.float("exposure_aperture", 16.0);
    let shutter = attr.float("exposure_shutter_speed", 100.0);
    let e = &mut post.exposure;
    if e.mode == Some(IxExposureMode::Auto) {
        e.min_ev100 = Some(attr.float("auto_exposure_min_exposure_value", -8.0));
        e.max_ev100 = Some(attr.float("auto_exposure_max_exposure_value", 10.0));
    }
    if shutter > 0.0 {
        e.camera = Some(IxPhysicalCamera {
            aperture,
            shutter_s: 1.0 / shutter,
            iso: attr.float("exposure_sensitivity", 100.0),
        });
    }
    let d = &mut post.depth_of_field;
    d.enabled = Some(true);
    d.aperture = Some(aperture);
    d.focus_distance = Some(attr.float("frustum_focus_distance", 10.0));
    out.note(
        Severity::Approximated,
        C,
        "camera_attributes/frustum_focal_length",
        "camera_attributes/frustum_focal_length",
        format!(
            "the focal length ({} mm) and frustum near/far set Godot's field of view; the \
             engine derives the focal length from the camera's own fov_y and sensor height, so \
             the camera keeps its field of view",
            attr.float("frustum_focal_length", 35.0)
        ),
    );
}
