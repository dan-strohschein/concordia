//! Post-processing (since 1.6): a scene's highest-priority environment `post` goes onto every
//! camera of the scene under the camera's own, then each camera's settings lower onto its
//! `Camera` component's post stack.

use concordia_assets::AssetRef;
use concordia_render_types::{AutoExposure, Camera, ExposureMode, Tonemap, ev100_from_camera};

use super::super::assets::Assets;
use super::super::ctx::{Ctx, entry, source};
use super::super::flatten::FlatNode;
use crate::model::{
    IxBloomBlend, IxColorCorrection, IxComponent, IxExposure, IxExposureMode, IxPost, IxTonemap,
};
use crate::report::{ReportCategory, Severity, SourceRef};

const C: ReportCategory = ReportCategory::Camera;
const VOLUMES: &str = "blending several post settings by weight waits for the backlog's \
                       post-process volumes";

/// Puts the scene's environment post onto its cameras (each camera's own settings win).
pub(crate) fn scene_post(container: &str, nodes: &mut [FlatNode], ctx: &mut Ctx<'_>) {
    let Some((world, at)) = pick_environment(container, nodes, ctx) else {
        return;
    };
    let mut cameras = 0;
    for n in nodes.iter_mut() {
        for c in &mut n.node.components {
            let IxComponent::Camera(cam) = c else {
                continue;
            };
            let mut post = world.clone();
            if let Some(own) = &cam.post {
                post.overlay(own);
            }
            post.weight = cam.post.as_ref().map_or(1.0, |p| p.weight);
            cam.post = Some(post);
            cameras += 1;
        }
    }
    if cameras == 0 {
        ctx.report(entry(
            Severity::NeedsAgent,
            ReportCategory::Environment,
            at,
            "post_without_camera",
            "the environment's post-processing has no camera in this scene to go on; set it on \
             the camera that views the scene (its values are in this entry's source)",
        ));
    }
}

/// The highest-priority environment post of the scene (first wins ties); others are reported.
fn pick_environment(
    container: &str,
    nodes: &mut [FlatNode],
    ctx: &mut Ctx<'_>,
) -> Option<(IxPost, SourceRef)> {
    let mut found: Vec<(f64, IxPost, SourceRef)> = Vec::new();
    for n in nodes.iter_mut() {
        for (i, c) in n.node.components.iter_mut().enumerate() {
            if let IxComponent::Environment(e) = c
                && let Some(post) = e.post.take()
            {
                let at = source(container, &n.id, &format!("components[{i}]"));
                found.push((e.post_priority, post, at));
            }
        }
    }
    let best = found
        .iter()
        .enumerate()
        .max_by(|(ia, a), (ib, b)| a.0.total_cmp(&b.0).then(ib.cmp(ia)))
        .map(|(i, _)| i)?;
    let (priority, post, at) = found.swap_remove(best);
    for (p, _, other) in found {
        ctx.report(entry(
            Severity::Approximated,
            ReportCategory::Environment,
            other,
            "post_shadowed",
            format!(
                "post-processing of priority {p} is shadowed by {} (priority {priority}); only \
                 the highest-priority settings apply ({VOLUMES})",
                at.object
            ),
        ));
    }
    if post.weight < 1.0 {
        weight_note(post.weight, &at, ctx);
    }
    Some((post, at))
}

fn weight_note(weight: f64, at: &SourceRef, ctx: &mut Ctx<'_>) {
    ctx.report(entry(
        Severity::Approximated,
        C,
        at.clone(),
        "post_weight",
        format!("post settings with blend weight {weight} apply in full; {VOLUMES}"),
    ));
}

/// Lowers `post` onto `cam`'s post stack, clamping to the engine's ranges.
pub(crate) fn apply(
    post: &IxPost,
    cam: &mut Camera,
    assets: &Assets<'_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) {
    if post.weight < 1.0 {
        weight_note(post.weight, at, ctx);
    }
    bloom(post, cam, at, ctx);
    exposure(&post.exposure, cam, at, ctx);
    if let Some(t) = post.tonemap {
        cam.tonemap = tonemap(t);
    }
    depth_of_field(post, cam, at, ctx);
    motion_blur(post, cam, at, ctx);
    grading(post, cam, assets, at, ctx);
    lens(post, cam, assets, at, ctx);
    ambient_occlusion(post, cam, at, ctx);
}

/// Screen-space AO (since 1.69), clamped to the engine's ranges.
fn ambient_occlusion(post: &IxPost, cam: &mut Camera, at: &SourceRef, ctx: &mut Ctx<'_>) {
    let a = &post.ambient_occlusion;
    let out = &mut cam.ambient_occlusion;
    let fields = [
        (
            "ambient_occlusion.intensity",
            a.intensity,
            (0.0, 16.0),
            &mut out.intensity,
        ),
        (
            "ambient_occlusion.radius",
            a.radius,
            (0.01, 100.0),
            &mut out.radius,
        ),
        (
            "ambient_occlusion.power",
            a.power,
            (0.01, 16.0),
            &mut out.power,
        ),
        (
            "ambient_occlusion.horizon",
            a.horizon,
            (0.0, 1.0),
            &mut out.horizon,
        ),
    ];
    for (field, v, range, out) in fields {
        set(ctx, at, field, v, range, out);
    }
}

/// Clamps `v` (when set) into `range`, reporting a clamp.
fn set(
    ctx: &mut Ctx<'_>,
    at: &SourceRef,
    field: &str,
    v: Option<f64>,
    range: (f64, f64),
    out: &mut f32,
) {
    if let Some(v) = v {
        *out = ctx.clamp(C, at, field, v, range);
    }
}

fn bloom(post: &IxPost, cam: &mut Camera, at: &SourceRef, ctx: &mut Ctx<'_>) {
    use concordia_render_types::bloom::{BloomBlend, MAX_GLOW_INTENSITY, MAX_LEVEL_WEIGHT};
    let b = &post.bloom;
    let out = &mut cam.bloom;
    if let Some(blend) = b.blend {
        out.blend = match blend {
            IxBloomBlend::Mix => BloomBlend::Mix,
            IxBloomBlend::Additive => BloomBlend::Additive,
            IxBloomBlend::Screen => BloomBlend::Screen,
            IxBloomBlend::Softlight => BloomBlend::Softlight,
            IxBloomBlend::Replace => BloomBlend::Replace,
        };
    }
    let most = match out.blend {
        BloomBlend::Mix => 1.0,
        _ => f64::from(MAX_GLOW_INTENSITY),
    };
    set(
        ctx,
        at,
        "bloom.intensity",
        b.intensity,
        (0.0, most),
        &mut out.intensity,
    );
    for (i, w) in b.level_weights.iter().flatten().enumerate() {
        match out.level_weights.get_mut(i) {
            Some(slot) => {
                let field = format!("bloom.level_weights[{i}]");
                *slot = ctx.clamp(C, at, &field, *w, (0.0, f64::from(MAX_LEVEL_WEIGHT)));
            }
            None => inconsistent(
                at,
                ctx,
                "bloom.level_weights",
                "levels past the sixth dropped",
            ),
        }
    }
    set(
        ctx,
        at,
        "bloom.luminance_cap",
        b.luminance_cap,
        (0.0, 1000.0),
        &mut out.luminance_cap,
    );
    set(
        ctx,
        at,
        "bloom.whole_image",
        b.whole_image,
        (0.0, 1.0),
        &mut out.whole_image,
    );
    set(
        ctx,
        at,
        "bloom.threshold",
        b.threshold,
        (0.0, 64.0),
        &mut out.threshold,
    );
    set(ctx, at, "bloom.knee", b.knee, (0.0, 1.0), &mut out.knee);
}

fn exposure(e: &IxExposure, cam: &mut Camera, at: &SourceRef, ctx: &mut Ctx<'_>) {
    let manual = match e.camera {
        Some(p) => physical_ev100(p.aperture, p.shutter_s, p.iso, at, ctx),
        None => e.ev100,
    };
    set(
        ctx,
        at,
        "exposure_ev100",
        manual,
        (-10.0, 30.0),
        &mut cam.exposure_ev100,
    );
    set(
        ctx,
        at,
        "exposure.compensation",
        e.compensation,
        (-15.0, 15.0),
        &mut cam.exposure.compensation,
    );
    let mode = e.mode.or(match cam.exposure.mode {
        ExposureMode::Manual => None,
        ExposureMode::Auto(_) => Some(IxExposureMode::Auto),
    });
    cam.exposure.mode = match mode {
        Some(IxExposureMode::Auto) => ExposureMode::Auto(auto(e, cam, at, ctx)),
        Some(IxExposureMode::Manual) | None => ExposureMode::Manual,
    };
}

fn physical_ev100(
    aperture: f64,
    shutter_s: f64,
    iso: f64,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Option<f64> {
    match ev100_from_camera(aperture as f32, shutter_s as f32, iso as f32) {
        Ok(ev) => Some(f64::from(ev)),
        Err(e) => {
            ctx.report(entry(
                Severity::Dropped,
                C,
                at.clone(),
                "physical_exposure",
                format!("the physical camera's exposure can't be computed ({e}); it is not set"),
            ));
            None
        }
    }
}

fn auto(e: &IxExposure, cam: &Camera, at: &SourceRef, ctx: &mut Ctx<'_>) -> AutoExposure {
    let mut a = cam.exposure.auto().copied().unwrap_or_default();
    set(
        ctx,
        at,
        "exposure.min_ev100",
        e.min_ev100,
        (-10.0, 30.0),
        &mut a.min_ev100,
    );
    set(
        ctx,
        at,
        "exposure.max_ev100",
        e.max_ev100,
        (-10.0, 30.0),
        &mut a.max_ev100,
    );
    set(
        ctx,
        at,
        "exposure.calibration_ev",
        e.calibration_ev,
        (-15.0, 15.0),
        &mut a.calibration_ev,
    );
    set(
        ctx,
        at,
        "exposure.speed_up",
        e.speed_up,
        (0.01, 100.0),
        &mut a.speed_up,
    );
    set(
        ctx,
        at,
        "exposure.speed_down",
        e.speed_down,
        (0.01, 100.0),
        &mut a.speed_down,
    );
    set(
        ctx,
        at,
        "exposure.low_percent",
        e.low_percent,
        (0.0, 100.0),
        &mut a.low_percent,
    );
    set(
        ctx,
        at,
        "exposure.high_percent",
        e.high_percent,
        (0.0, 100.0),
        &mut a.high_percent,
    );
    if a.min_ev100 > a.max_ev100 {
        a.max_ev100 = a.min_ev100;
        inconsistent(at, ctx, "exposure.max_ev100", "raised to min_ev100");
    }
    if a.low_percent >= a.high_percent {
        a.low_percent = (a.high_percent - 1.0).max(0.0);
        a.high_percent = a.high_percent.max(a.low_percent + 1.0);
        inconsistent(at, ctx, "exposure.low_percent", "kept below high_percent");
    }
    a
}

fn inconsistent(at: &SourceRef, ctx: &mut Ctx<'_>, field: &str, what: &str) {
    ctx.report(entry(
        Severity::Approximated,
        C,
        at.clone(),
        "clamped",
        format!("{field} was inconsistent with its pair; {what}"),
    ));
}

fn tonemap(t: IxTonemap) -> Tonemap {
    match t {
        IxTonemap::AgX => Tonemap::AgX,
        IxTonemap::KhronosPbrNeutral => Tonemap::KhronosPbrNeutral,
        IxTonemap::AcesFitted => Tonemap::AcesFitted,
        IxTonemap::Linear => Tonemap::Linear,
        IxTonemap::Filmic { white } => Tonemap::Filmic {
            white: concordia_render_types::tonemap::filmic_white(white as f32),
        },
    }
}

fn depth_of_field(post: &IxPost, cam: &mut Camera, at: &SourceRef, ctx: &mut Ctx<'_>) {
    let d = &post.depth_of_field;
    let out = &mut cam.depth_of_field;
    if let Some(on) = d.enabled {
        out.enabled = on;
    }
    set(
        ctx,
        at,
        "depth_of_field.aperture",
        d.aperture,
        (0.7, 64.0),
        &mut out.aperture,
    );
    set(
        ctx,
        at,
        "depth_of_field.focus_distance",
        d.focus_distance,
        (0.01, 100_000.0),
        &mut out.focus_distance,
    );
    set(
        ctx,
        at,
        "depth_of_field.sensor.width",
        d.sensor_width,
        (1.0, 100.0),
        &mut out.sensor.width,
    );
    set(
        ctx,
        at,
        "depth_of_field.sensor.height",
        d.sensor_height,
        (1.0, 100.0),
        &mut out.sensor.height,
    );
    set(
        ctx,
        at,
        "depth_of_field.max_coc",
        d.max_coc,
        (0.001, 0.1),
        &mut out.max_coc,
    );
}

fn motion_blur(post: &IxPost, cam: &mut Camera, at: &SourceRef, ctx: &mut Ctx<'_>) {
    let m = &post.motion_blur;
    let out = &mut cam.motion_blur;
    set(
        ctx,
        at,
        "motion_blur.amount",
        m.amount,
        (0.0, 1.0),
        &mut out.amount,
    );
    set(ctx, at, "motion_blur.max", m.max, (0.0, 1.0), &mut out.max);
    match m.target_fps {
        Some(fps) if fps > 0.0 => {
            out.target_fps = Some(ctx.clamp(C, at, "motion_blur.target_fps", fps, (1.0, 1000.0)));
        }
        Some(_) => out.target_fps = None,
        None => {}
    }
}

fn grading(
    post: &IxPost,
    cam: &mut Camera,
    assets: &Assets<'_>,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) {
    let g = &post.grading;
    let out = &mut cam.grading;
    set(
        ctx,
        at,
        "grading.white_balance.temperature",
        g.temperature,
        (1667.0, 25000.0),
        &mut out.white_balance.temperature,
    );
    set(
        ctx,
        at,
        "grading.white_balance.tint",
        g.tint,
        (-1.0, 1.0),
        &mut out.white_balance.tint,
    );
    correction(&g.global, &mut out.global, "grading.global", at, ctx);
    correction(&g.shadows, &mut out.shadows, "grading.shadows", at, ctx);
    correction(&g.midtones, &mut out.midtones, "grading.midtones", at, ctx);
    correction(
        &g.highlights,
        &mut out.highlights,
        "grading.highlights",
        at,
        ctx,
    );
    set(
        ctx,
        at,
        "grading.shadows_max",
        g.shadows_max,
        (0.001, 1.0),
        &mut out.shadows_max,
    );
    set(
        ctx,
        at,
        "grading.highlights_min",
        g.highlights_min,
        (0.001, 0.999),
        &mut out.highlights_min,
    );
    if out.shadows_max > out.highlights_min {
        out.shadows_max = out.highlights_min;
        inconsistent(at, ctx, "grading.shadows_max", "lowered to highlights_min");
    }
    set(
        ctx,
        at,
        "grading.lut_intensity",
        g.lut_intensity,
        (0.0, 1.0),
        &mut out.lut_intensity,
    );
    if let Some(lut) = &g.lut {
        out.lut = asset(assets, lut.as_str(), "grading.lut", at, ctx);
    }
    let d = &mut out.display;
    let display = [
        (
            "grading.display_brightness",
            g.display_brightness,
            &mut d.brightness,
        ),
        (
            "grading.display_contrast",
            g.display_contrast,
            &mut d.contrast,
        ),
        (
            "grading.display_saturation",
            g.display_saturation,
            &mut d.saturation,
        ),
    ];
    for (field, v, out) in display {
        set(ctx, at, field, v, (0.0, 8.0), out);
    }
}

/// One correction field: its name, source, target and range.
type Field<'a> = (&'a str, &'a Option<[f64; 4]>, &'a mut [f32; 4], (f64, f64));

fn correction(
    c: &IxColorCorrection,
    out: &mut concordia_render_types::ColorCorrection,
    path: &str,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) {
    let fields: [Field<'_>; 5] = [
        ("saturation", &c.saturation, &mut out.saturation, (0.0, 2.0)),
        ("contrast", &c.contrast, &mut out.contrast, (0.01, 2.0)),
        ("gamma", &c.gamma, &mut out.gamma, (0.01, 2.0)),
        ("gain", &c.gain, &mut out.gain, (0.0, 2.0)),
        ("offset", &c.offset, &mut out.offset, (-1.0, 1.0)),
    ];
    for (name, value, target, range) in fields {
        if let Some(v) = value {
            for (k, (src, dst)) in v.iter().zip(target.iter_mut()).enumerate() {
                *dst = ctx.clamp(C, at, &format!("{path}.{name}[{k}]"), *src, range);
            }
        }
    }
}

fn lens(post: &IxPost, cam: &mut Camera, assets: &Assets<'_>, at: &SourceRef, ctx: &mut Ctx<'_>) {
    let l = &post.lens;
    let out = &mut cam.lens;
    set(
        ctx,
        at,
        "lens.vignette.intensity",
        l.vignette,
        (0.0, 1.0),
        &mut out.vignette.intensity,
    );
    set(
        ctx,
        at,
        "lens.chromatic_aberration.intensity",
        l.chromatic_aberration,
        (0.0, 5.0),
        &mut out.chromatic_aberration.intensity,
    );
    set(
        ctx,
        at,
        "lens.chromatic_aberration.start_offset",
        l.chromatic_aberration_start,
        (0.0, 1.0),
        &mut out.chromatic_aberration.start_offset,
    );
    set(
        ctx,
        at,
        "lens.grain.intensity",
        l.grain,
        (0.0, 1.0),
        &mut out.grain.intensity,
    );
    set(
        ctx,
        at,
        "lens.grain.response",
        l.grain_response,
        (0.0, 1.0),
        &mut out.grain.response,
    );
    if let Some(size) = l.grain_size {
        let whole = ctx.clamp(C, at, "lens.grain.size", size.round(), (1.0, 8.0));
        out.grain.size = whole as u32;
    }
    set(
        ctx,
        at,
        "lens.dirt.intensity",
        l.dirt_intensity,
        (0.0, 16.0),
        &mut out.dirt.intensity,
    );
    if let Some(dirt) = &l.dirt {
        out.dirt.texture = asset(assets, dirt.as_str(), "lens.dirt.texture", at, ctx);
    }
}

/// A document asset as an engine reference; a missing one is reported and left unset.
fn asset(
    assets: &Assets<'_>,
    id: &str,
    field: &str,
    at: &SourceRef,
    ctx: &mut Ctx<'_>,
) -> Option<AssetRef> {
    let found = assets.plain(ctx, id);
    if found.is_none() {
        ctx.report(entry(
            Severity::Dropped,
            C,
            at.clone(),
            field,
            format!("{field} names {id}, which the document doesn't hold; it is not set"),
        ));
    }
    found.map(|id| AssetRef::Asset { id, sub: None })
}
