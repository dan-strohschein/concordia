//! Auto-exposure in the renderer (M16 16.2, ADR-0341): Manual is bit for bit, the loop converges
//! without overshoot, priming converges the first frame, and an exposure step stays smooth with
//! TAA and Photon on.

mod common;
use common::{Scene, renderer};
use concordia_assets::{Material, Slab};
use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use concordia_render::gi::{Gi, GiTechnique};
use concordia_render::temporal::{Temporal, TemporalBackend, Upscale};
use concordia_render::{
    AutoExposure, Camera, DirectionalLight, Exposure, ExposureMode, Image, Metering, Msaa, Renderer,
};
use concordia_testkit::flicker::temporal_flicker;

const SIZE: (u32, u32) = (96, 64);
/// The histogram pass's name.
const PASS: &str = "post.exposure_histogram";
/// Captures adapt in fixed steps of 1/60 s.
const DT: f32 = 1.0 / 60.0;
/// How far two meterings of one scene may differ (fp16 rounding moves a few pixels a bin).
const METER_TOLERANCE: f32 = 0.02;

/// A grey floor filling the view under a sun of `lux`, some blocks on it, seen by `camera`.
fn yard(lux: f32, camera: Camera) -> (Scene, EntityId, EntityId) {
    let mut s = Scene::new();
    let grey = s.material(
        "grey",
        Material::from_slab(Slab {
            base_color: [0.5, 0.5, 0.5, 1.0],
            roughness: 1.0,
            ..Slab::default()
        }),
    );
    let white = s.material(
        "white",
        Material::from_slab(Slab {
            base_color: [0.9, 0.9, 0.9, 1.0],
            roughness: 0.6,
            ..Slab::default()
        }),
    );
    s.mesh(
        "cube",
        grey,
        Vec3::new(0.0, -0.5, 0.0),
        Quat::IDENTITY,
        Vec3::new(60.0, 1.0, 60.0),
    );
    for (x, z) in [(-1.5, -1.0), (1.0, 0.5), (0.0, -3.0)] {
        s.mesh(
            "cube",
            white.clone(),
            Vec3::new(x, 0.5, z),
            Quat::from_rotation_y(0.4),
            Vec3::ONE,
        );
    }
    let sun = s.sun(Vec3::new(-0.4, -1.0, -0.3), lux);
    let cam = s.camera(Vec3::new(0.0, 6.0, 6.0), Vec3::new(0.0, 0.0, -0.5), camera);
    (s, sun, cam)
}

/// A camera auto-exposed with `settings`, the meter uncalibrated (`calibration_ev` 0, M16 16.8):
/// these tests check the metering and adaptation against analytic EVs; the calibration's shift
/// is `concordia-render-types`' `calibration_brightens_the_auto_target`.
fn auto(settings: AutoExposure) -> Camera {
    Camera {
        msaa: Msaa::Off,
        exposure: Exposure {
            mode: ExposureMode::Auto(AutoExposure {
                calibration_ev: 0.0,
                ..settings
            }),
            compensation: 0.0,
        },
        ..Camera::reference()
    }
}

fn set_lux(scene: &mut Scene, sun: EntityId, lux: f32) {
    let mut light: DirectionalLight = scene.world.get::<DirectionalLight>(sun).unwrap().clone();
    light.illuminance_lux = lux;
    scene.world.insert(sun, light).unwrap();
}

fn has_pass(r: &Renderer) -> bool {
    r.stats().passes.iter().any(|p| p == PASS)
}

fn own() -> Temporal {
    Temporal {
        backend: TemporalBackend::own,
        upscale: Upscale::X1,
    }
}

/// Manual exposure never meters; auto with min = max = the manual EV100 meters but renders the
/// manual image bit for bit (the pass only reads the image), and so does a fixed-exposure frame
/// long after.
#[test]
fn manual_exposure_is_bitwise_unchanged() {
    let Some(mut r) = renderer() else { return };
    r.set_temporal(Temporal::default());
    let manual_camera = Camera {
        msaa: Msaa::Off,
        exposure_ev100: 12.0,
        ..Camera::reference()
    };
    assert_eq!(manual_camera.exposure, Camera::reference().exposure);
    let (mut manual, _, _) = yard(5_000.0, manual_camera);
    let image = manual.render(&mut r, SIZE.0, SIZE.1);
    assert!(
        !has_pass(&r),
        "manual exposure meters nothing: {:?}",
        r.stats().passes
    );
    assert_eq!(r.adapted_ev100(), None);

    let Some(mut fixed_r) = renderer() else {
        return;
    };
    fixed_r.set_temporal(Temporal::default());
    let fixed = AutoExposure {
        min_ev100: 12.0,
        max_ev100: 12.0,
        ..AutoExposure::default()
    };
    let (mut auto_scene, _, _) = yard(5_000.0, auto(fixed));
    for frame in 0..3 {
        let metered = auto_scene.render(&mut fixed_r, SIZE.0, SIZE.1);
        assert!(has_pass(&fixed_r), "auto meters");
        assert_eq!(fixed_r.adapted_ev100(), Some(12.0));
        assert!(
            metered == image,
            "frame {frame}: min = max = 12 renders the manual image"
        );
    }
}

/// From a converged dark scene, a step of Δ stops brighter converges in N = 1 + ⌈Δ / (speed · dt)⌉
/// frames (one frame of readback latency, then linear steps), never passing the target.
#[test]
fn dark_to_bright_step_converges_within_n_frames_without_overshoot() {
    let Some(mut r) = renderer() else { return };
    r.set_temporal(Temporal::default());
    let settings = AutoExposure {
        speed_up: 30.0,
        speed_down: 30.0,
        ..AutoExposure::default()
    };
    let (dark_lux, bright_lux) = (40.0, 40.0 * 256.0);
    let (mut scene, sun, _) = yard(dark_lux, auto(settings));
    let _ = scene.render(&mut r, SIZE.0, SIZE.1);
    let dark = r.adapted_ev100().expect("auto reports its EV");
    set_lux(&mut scene, sun, bright_lux);
    let mut evs = Vec::new();
    for _ in 0..80 {
        let _ = scene.render(&mut r, SIZE.0, SIZE.1);
        evs.push(r.adapted_ev100().unwrap());
    }
    let bright = *evs.last().unwrap();
    let step = bright - dark;
    assert!(
        (step - 8.0).abs() < 0.3,
        "256× the light is 8 stops: {dark} → {bright}"
    );
    let n = 1 + (step / (settings.speed_up * DT)).ceil() as usize;
    eprintln!("dark {dark}, bright {bright}, N {n}, evs {evs:?}");
    assert!(
        (evs[0] - dark).abs() <= METER_TOLERANCE,
        "the step's first frame still renders at the old EV (latency): {}",
        evs[0]
    );
    assert!(
        (evs[n - 1] - bright).abs() <= METER_TOLERANCE,
        "converged by frame {n}: {}",
        evs[n - 1]
    );
    assert!(
        (evs[n - 2] - bright).abs() > METER_TOLERANCE,
        "not converged before frame {n}: {}",
        evs[n - 2]
    );
    for w in evs.windows(2) {
        assert!(w[1] >= w[0] - 1e-4, "monotonic: {w:?}");
        assert!(
            w[1] - w[0] <= settings.speed_up * DT + 1e-4,
            "at most the speed: {w:?}"
        );
    }
    assert!(
        evs.iter().all(|&ev| ev <= bright + METER_TOLERANCE),
        "no overshoot past {bright}"
    );
}

/// A fresh view meters once before its first frame: that frame renders at the converged EV and
/// equals frames rendered long after; a cut (forgotten history) primes again.
#[test]
fn primed_first_frame_is_converged() {
    let Some(mut r) = renderer() else { return };
    r.set_temporal(Temporal::default());
    let settings = AutoExposure::default();
    let (mut scene, sun, _) = yard(20_000.0, auto(settings));
    let first = scene.render(&mut r, SIZE.0, SIZE.1);
    let primed = r.adapted_ev100().unwrap();
    assert!(
        (primed - settings.start_ev100()).abs() > 2.0,
        "the sunny yard is far from the start EV {}: {primed}",
        settings.start_ev100()
    );
    let mut last = first.clone();
    for _ in 0..90 {
        last = scene.render(&mut r, SIZE.0, SIZE.1);
    }
    let settled = r.adapted_ev100().unwrap();
    assert!(
        (primed - settled).abs() <= METER_TOLERANCE,
        "primed {primed}, settled {settled}"
    );
    let worst = first
        .rgba
        .iter()
        .zip(&last.rgba)
        .map(|(a, b)| a.abs_diff(*b))
        .max()
        .unwrap();
    assert!(
        worst <= 2,
        "the first frame is the settled one (worst {worst} steps)"
    );

    let Some(mut again) = renderer() else { return };
    again.set_temporal(Temporal::default());
    assert!(
        scene.render(&mut again, SIZE.0, SIZE.1) == first,
        "priming is deterministic"
    );

    // A cut: the light drops 6 stops and the view starts over, so its first frame primes.
    set_lux(&mut scene, sun, 20_000.0 / 64.0);
    r.forget_history(0);
    let _ = scene.render(&mut r, SIZE.0, SIZE.1);
    let cut = r.adapted_ev100().unwrap();
    assert!(
        (settled - cut - 6.0).abs() < 0.3,
        "primed again after the cut: {settled} → {cut}"
    );
}

/// The display luminance of pixel `(x, y)` (sRGB decoded, Rec. 709 weights).
fn luma(image: &Image, x: u32, y: u32) -> f32 {
    let i = ((y * image.width + x) * 4) as usize;
    let decode = |v: u8| {
        let v = f32::from(v) / 255.0;
        match v <= 0.04045 {
            true => v / 12.92,
            false => ((v + 0.055) / 1.055).powf(2.4),
        }
    };
    let [r, g, b] = [0, 1, 2].map(|c| decode(image.rgba[i + c]));
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// The flicker bound while auto-exposure adapts through a step, with TAA and Photon on: measured
/// 0.0085 on Vulkan (16.2's As built), bounded at 0.02. A smooth 3 f-stops/s ramp changes the
/// display 3.4 % a frame with almost no second difference; a single frame popping a whole stop
/// would add about 0.07 over these 60 frames, so the bound catches any flash or pumping.
const FLICKER_BOUND: f32 = 0.02;

/// After a 4-stop brightening, the frames while auto-exposure adapts back (TAA and Photon on)
/// stay under the flicker bound: the exposure ramps, it doesn't pump or flash.
#[test]
fn exposure_step_stays_under_flicker_bound() {
    let Some(mut r) = renderer() else { return };
    r.set_temporal(own());
    r.set_gi(Gi {
        technique: GiTechnique::photon,
        ..Gi::default()
    })
    .unwrap();
    let (mut scene, sun, _) = yard(2_000.0, auto(AutoExposure::default()));
    for _ in 0..30 {
        let _ = scene.render(&mut r, SIZE.0, SIZE.1);
    }
    set_lux(&mut scene, sun, 2_000.0 * 16.0);
    // The step's own frame changes the scene; the tracks start after it, while the EV adapts.
    let _ = scene.render(&mut r, SIZE.0, SIZE.1);
    let points: Vec<(u32, u32)> = (1..4)
        .flat_map(|j| (1..6).map(move |i| (i * SIZE.0 / 6, j * SIZE.1 / 4)))
        .collect();
    let mut tracks = vec![Vec::new(); points.len()];
    let mut evs = Vec::new();
    for _ in 0..60 {
        let image = scene.render(&mut r, SIZE.0, SIZE.1);
        evs.push(r.adapted_ev100().unwrap());
        for (track, &(x, y)) in tracks.iter_mut().zip(&points) {
            track.push(luma(&image, x, y));
        }
    }
    assert!(
        evs[59] - evs[0] > 2.5,
        "the EV adapted through the step: {evs:?}"
    );
    let flicker = temporal_flicker(&tracks).unwrap();
    eprintln!("exposure step flicker {flicker} (bound {FLICKER_BOUND}); evs {evs:?}");
    assert!(
        flicker <= FLICKER_BOUND,
        "flicker {flicker} over the bound {FLICKER_BOUND}"
    );
}

/// A dark floor (albedo 0.05) under a sun of `lux` with a white cube where the camera aims.
fn pedestal(camera: Camera) -> Scene {
    let mut s = Scene::new();
    let dark = s.material(
        "dark",
        Material::from_slab(Slab {
            base_color: [0.05, 0.05, 0.05, 1.0],
            roughness: 1.0,
            ..Slab::default()
        }),
    );
    let white = s.material(
        "white",
        Material::from_slab(Slab {
            base_color: [0.9, 0.9, 0.9, 1.0],
            roughness: 1.0,
            ..Slab::default()
        }),
    );
    s.mesh(
        "cube",
        dark,
        Vec3::new(0.0, -0.5, 0.0),
        Quat::IDENTITY,
        Vec3::new(60.0, 1.0, 60.0),
    );
    s.mesh(
        "cube",
        white,
        Vec3::new(0.0, 0.5, 0.0),
        Quat::IDENTITY,
        Vec3::splat(1.2),
    );
    s.sun(Vec3::new(0.0, -1.0, -0.2), 10_000.0);
    s.camera(Vec3::new(0.0, 4.0, 5.0), Vec3::new(0.0, 0.5, 0.0), camera);
    s
}

/// The renderer meters with the camera's mode: a spot on the white cube meters brighter than
/// the average over the dark floor, and centre-weighting falls between.
#[test]
fn renderer_meters_with_the_camera_metering_mode() {
    let ev = |metering| {
        let mut r = renderer()?;
        let mut scene = pedestal(auto(AutoExposure {
            metering,
            ..AutoExposure::default()
        }));
        let _ = scene.render(&mut r, SIZE.0, SIZE.1);
        r.adapted_ev100()
    };
    let (Some(average), Some(centre), Some(spot)) = (
        ev(Metering::Average),
        ev(Metering::CenterWeighted),
        ev(Metering::Spot),
    ) else {
        return;
    };
    eprintln!("average {average}, centre-weighted {centre}, spot {spot}");
    assert!(spot > average + 1.0, "spot {spot} vs average {average}");
    assert!(
        average < centre && centre < spot,
        "{average} < {centre} < {spot}"
    );
}

/// A debug view neither meters nor primes: it renders at the start EV until the lit view has
/// metered, then keeps the adapted EV.
#[test]
fn debug_views_neither_meter_nor_prime() {
    let Some(mut r) = renderer() else { return };
    let settings = AutoExposure::default();
    let (mut scene, _, _) = yard(20_000.0, auto(settings));
    let debug = concordia_render::ViewMode::shadow_cascades;
    let _ = scene.render_mode(&mut r, SIZE.0, SIZE.1, debug);
    assert!(!has_pass(&r), "a debug view doesn't meter");
    assert_eq!(r.frames(), 1, "nor prime");
    assert_eq!(r.adapted_ev100(), Some(settings.start_ev100()));
    let _ = scene.render(&mut r, SIZE.0, SIZE.1);
    let lit = r.adapted_ev100().unwrap();
    assert!(
        (lit - settings.start_ev100()).abs() > 2.0,
        "the lit view primed: {lit}"
    );
    let _ = scene.render_mode(&mut r, SIZE.0, SIZE.1, concordia_render::ViewMode::normals);
    assert!(!has_pass(&r));
    assert_eq!(
        r.adapted_ev100(),
        Some(lit),
        "the debug view keeps the adapted EV"
    );
}

/// `render` refuses a camera whose exposure settings are invalid, naming the field.
#[test]
fn invalid_exposure_settings_are_refused_by_render() {
    let Some(mut r) = renderer() else { return };
    let (mut scene, _, _) = yard(
        1_000.0,
        auto(AutoExposure {
            speed_up: 0.0,
            ..AutoExposure::default()
        }),
    );
    let world = concordia_render::RenderWorld::extract(&scene.world);
    let err = r
        .render(&world, &mut scene.assets, &request())
        .expect_err("speed_up 0 is refused");
    assert!(
        matches!(&err, concordia_render::RenderError::InvalidCamera(m) if m.contains("speed_up")),
        "{err}"
    );
}

fn request() -> concordia_render::RenderRequest {
    concordia_render::RenderRequest {
        camera: None,
        view: None,
        width: SIZE.0,
        height: SIZE.1,
        overlays: None,
        view_mode: concordia_render::ViewMode::lit,
        debug: Vec::new(),
        rigs: Vec::new(),
        ui: Default::default(),
    }
}

/// Switching a camera from Auto back to Manual stops metering and reports no adapted EV.
#[test]
fn manual_after_auto_reports_no_adapted_ev() {
    let Some(mut r) = renderer() else { return };
    let (mut scene, _, camera) = yard(5_000.0, auto(AutoExposure::default()));
    let _ = scene.render(&mut r, SIZE.0, SIZE.1);
    assert!(r.adapted_ev100().is_some());
    let mut c: Camera = scene.world.get::<Camera>(camera).unwrap().clone();
    c.exposure = Camera::reference().exposure;
    scene.world.insert(camera, c).unwrap();
    let _ = scene.render(&mut r, SIZE.0, SIZE.1);
    assert_eq!(r.adapted_ev100(), None);
    assert!(!has_pass(&r));
}

/// Priming is a counted frame of its own, and the first real frame starts temporal history
/// afresh (the priming frame's history, made at the start EV, is dropped).
#[test]
fn priming_counts_its_frame_and_resets_temporal_history() {
    let Some(mut r) = renderer() else { return };
    r.set_temporal(own());
    let (mut scene, _, _) = yard(20_000.0, auto(AutoExposure::default()));
    let _ = scene.render(&mut r, SIZE.0, SIZE.1);
    assert_eq!(r.frames(), 2, "the priming frame and the real one");
    let t = r.stats().temporal;
    assert!(
        t.reset && t.phase == 0,
        "the first real frame starts history: {t:?}"
    );
    let _ = scene.render(&mut r, SIZE.0, SIZE.1);
    assert_eq!(r.frames(), 3, "no priming after");
    assert!(!r.stats().temporal.reset, "then history accumulates");
}

/// Priming sets the caller's particle steps and callbacks aside and gives them back: the steps
/// stay queued, and the real frame reports its GPU time.
#[test]
fn priming_keeps_particle_steps_and_callbacks() {
    let Some(mut r) = renderer() else { return };
    let (mut scene, _, _) = yard(20_000.0, auto(AutoExposure::default()));
    common::sparx::steps(&mut r, 1, 3);
    let queued = r.queued_particle_steps();
    assert!(queued > 0);
    let (tx, rx) = std::sync::mpsc::channel();
    let world = concordia_render::RenderWorld::extract(&scene.world);
    let callbacks = concordia_render::FrameCallbacks {
        gpu_time: Some(Box::new(move |t| tx.send(t).unwrap())),
        ..Default::default()
    };
    let _ = r
        .render_with(&world, &mut scene.assets, &request(), callbacks)
        .unwrap();
    assert_eq!(r.frames(), 2, "the frame primed");
    assert_eq!(
        r.queued_particle_steps(),
        queued,
        "a world without effects keeps its steps"
    );
    let _ = scene.render(&mut r, SIZE.0, SIZE.1);
    assert!(
        rx.recv_timeout(std::time::Duration::from_secs(10)).is_ok(),
        "the real frame's GPU time arrives"
    );
}

/// A view left idle long enough is freed with its exposure ring (`ReadbackRing` asserts, when
/// dropped, that it holds no buffers).
#[test]
fn idle_views_free_their_exposure_rings() {
    let Some(mut r) = renderer() else { return };
    let (mut scene, _, camera) = yard(5_000.0, auto(AutoExposure::default()));
    r.select_history(7);
    let _ = scene.render(&mut r, 16, 16);
    let mut c: Camera = scene.world.get::<Camera>(camera).unwrap().clone();
    c.exposure = Camera::reference().exposure;
    scene.world.insert(camera, c).unwrap();
    r.select_history(0);
    for _ in 0..125 {
        let _ = scene.render(&mut r, 16, 16);
    }
    drop(r);
}

/// The `exposure_histogram` view (M16 16.7a) is the lit frame with the metering panel along the
/// bottom: above the panel it is the lit frame byte for byte (fresh renderers, so both prime the
/// same), the panel changes the bottom, and no second histogram pass runs.
#[test]
fn exposure_histogram_view_draws_over_the_lit_frame() {
    let fresh = || renderer();
    let (Some(mut a), Some(mut b)) = (fresh(), fresh()) else {
        return;
    };
    let camera = auto(AutoExposure::default());
    let (mut lit_scene, _, _) = yard(20_000.0, camera.clone());
    let (mut view_scene, _, _) = yard(20_000.0, camera);
    let lit = lit_scene.render(&mut a, SIZE.0, SIZE.1);
    let view = view_scene.render_mode(
        &mut b,
        SIZE.0,
        SIZE.1,
        concordia_render::ViewMode::exposure_histogram,
    );
    let row = (SIZE.0 * 4) as usize;
    let top = (SIZE.1 / 2) as usize * row;
    assert_eq!(
        lit.rgba[..top],
        view.rgba[..top],
        "the frame above the panel"
    );
    assert_ne!(lit.rgba[top..], view.rgba[top..], "the panel is drawn");
    let histograms = b.stats().passes.iter().filter(|p| *p == PASS).count();
    assert_eq!(histograms, 1, "{:?}", b.stats().passes);
}

/// A lone white cube under a sun over empty background (no sky), seen by `camera`.
fn lone_cube(camera: Camera) -> Scene {
    let mut s = Scene::new();
    let white = s.material(
        "white",
        Material::from_slab(Slab {
            base_color: [0.9, 0.9, 0.9, 1.0],
            roughness: 1.0,
            ..Slab::default()
        }),
    );
    s.mesh(
        "cube",
        white,
        Vec3::ZERO,
        Quat::from_rotation_y(0.5),
        Vec3::splat(0.4),
    );
    s.sun(Vec3::new(-0.3, -1.0, -0.4), 10_000.0);
    s.camera(Vec3::new(0.0, 1.0, 5.0), Vec3::ZERO, camera);
    s
}

/// The default auto camera without MSAA.
fn default_auto() -> Camera {
    Camera {
        msaa: Msaa::Off,
        ..Camera::default()
    }
}

/// Empty background is not metered (M21 21.5's open bug): a small cube filling 3 % of the view
/// meters as itself, not as the void around it, so the exposure isn't pinned to its brightest
/// limit and the cube isn't clipped white.
#[test]
fn a_lone_object_over_empty_background_meters_the_object() {
    let Some(mut r) = renderer() else { return };
    let mut scene = lone_cube(default_auto());
    let auto = AutoExposure::default();
    let image = scene.render(&mut r, SIZE.0, SIZE.1);
    let ev = r.adapted_ev100().unwrap();
    assert!(
        ev > auto.min_ev100 + 4.0,
        "EV {ev} is pinned near the brightest limit {}",
        auto.min_ev100
    );
    let centre = luma(&image, SIZE.0 / 2, SIZE.1 / 2);
    assert!(
        (0.05..0.95).contains(&centre),
        "the cube shows, unclipped: luma {centre}"
    );
}

/// A frame with nothing lit meters nothing: it keeps the start exposure, frame after frame.
#[test]
fn an_empty_frame_keeps_the_start_exposure() {
    let Some(mut r) = renderer() else { return };
    let mut s = Scene::new();
    s.camera(Vec3::new(0.0, 1.0, 5.0), Vec3::ZERO, default_auto());
    let start = AutoExposure::default().start_ev100();
    for frame in 0..4 {
        s.render(&mut r, SIZE.0, SIZE.1);
        assert_eq!(
            r.adapted_ev100(),
            Some(start),
            "frame {frame} keeps the start EV"
        );
    }
}

/// The calibration shifts the target once: a calibrated camera's primed first frame and the
/// frames after it render at one EV (before, each later frame subtracted it again, so the
/// exposure drifted between captures).
#[test]
fn a_calibrated_exposure_holds_after_priming() {
    let Some(mut r) = renderer() else { return };
    r.set_temporal(own());
    let camera = Camera {
        msaa: Msaa::Off,
        exposure: Exposure {
            mode: ExposureMode::Auto(AutoExposure::default()),
            compensation: 0.0,
        },
        ..Camera::reference()
    };
    let (mut scene, _, _) = yard(5_000.0, camera);
    scene.render(&mut r, SIZE.0, SIZE.1);
    let primed = r.adapted_ev100().unwrap();
    for frame in 1..8 {
        scene.render(&mut r, SIZE.0, SIZE.1);
        let ev = r.adapted_ev100().unwrap();
        assert!(
            (ev - primed).abs() <= METER_TOLERANCE,
            "frame {frame}: EV {ev}, primed {primed}"
        );
    }
}
