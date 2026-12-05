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
    AutoExposure, Camera, DirectionalLight, Exposure, ExposureMode, Image, Msaa, Renderer,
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

fn auto(settings: AutoExposure) -> Camera {
    Camera {
        msaa: Msaa::Off,
        exposure: Exposure {
            mode: ExposureMode::Auto(settings),
            compensation: 0.0,
        },
        ..Camera::default()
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
        ..Camera::default()
    };
    assert_eq!(manual_camera.exposure, Exposure::default());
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
