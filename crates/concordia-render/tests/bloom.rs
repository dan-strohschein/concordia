//! Bloom on the GPU (M16 16.1): off is bit for bit today's frame, it follows exposure, stays
//! stable while the camera moves, skips debug views, has a golden, and is timed as `post.bloom`.
//! Skips without a GPU unless CONCORDIA_REQUIRE_GPU=1.

mod common;

use common::{M1, Scene, renderer};
use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use concordia_render::{Bloom, Camera, Image, Msaa, Projection, Renderer, Tonemap, ViewMode};

/// The bloom pass's name (in `render.stats` and per-pass timing).
const PASS: &str = "post.bloom";

/// Bloom off (intensity 0) with its other settings at their defaults: the pre-flip `Bloom`
/// (ADR-0345).
fn bloom_off() -> Bloom {
    Bloom {
        intensity: 0.0,
        ..Bloom::default()
    }
}

/// The bloom used where it is on: a visible mix, no threshold.
fn bloom_on() -> Bloom {
    Bloom {
        intensity: 0.3,
        ..bloom_off()
    }
}

/// A black room with emissive panels (`nits`) and a dim grey floor, at `ev100`.
fn glow_room(nits: f32, ev100: f32, bloom: Bloom) -> (Scene, EntityId) {
    let mut s = Scene::new();
    let floor = s.material(
        "floor",
        M1 {
            base_color: [0.3, 0.3, 0.3, 1.0],
            emissive: [1.0, 1.0, 1.0],
            emissive_strength: nits * 0.002,
            ..M1::default()
        },
    );
    let warm = s.material(
        "warm",
        M1 {
            base_color: [0.0, 0.0, 0.0, 1.0],
            emissive: [1.0, 0.6, 0.3],
            emissive_strength: nits,
            ..M1::default()
        },
    );
    let cool = s.material(
        "cool",
        M1 {
            base_color: [0.0, 0.0, 0.0, 1.0],
            emissive: [0.3, 0.6, 1.0],
            emissive_strength: nits * 0.5,
            ..M1::default()
        },
    );
    s.mesh("plane", floor, Vec3::ZERO, Quat::IDENTITY, Vec3::splat(8.0));
    s.mesh(
        "cube",
        warm,
        Vec3::new(-0.8, 0.6, 0.0),
        Quat::IDENTITY,
        Vec3::new(0.15, 0.6, 0.15),
    );
    s.mesh(
        "cube",
        cool,
        Vec3::new(0.9, 0.35, -0.5),
        Quat::IDENTITY,
        Vec3::splat(0.12),
    );
    let camera = s.camera(
        Vec3::new(0.0, 1.2, 3.0),
        Vec3::new(0.0, 0.4, 0.0),
        Camera {
            exposure_ev100: ev100,
            msaa: Msaa::Off,
            bloom,
            ..Camera::reference()
        },
    );
    (s, camera)
}

/// Sets `camera`'s bloom.
fn set_bloom(scene: &mut Scene, camera: EntityId, bloom: Bloom) {
    let mut c = scene.world.get::<Camera>(camera).unwrap().clone();
    c.bloom = bloom;
    scene.world.insert(camera, c).unwrap();
}

fn has_pass(r: &Renderer) -> bool {
    r.stats().passes.iter().any(|p| p == PASS)
}

/// Writes `image` as `<name>.ppm` under `CONCORDIA_REVIEW_DIR`, when set (before and after pairs
/// for review; never a golden).
fn review(name: &str, image: &Image) {
    let Ok(dir) = std::env::var("CONCORDIA_REVIEW_DIR") else {
        return;
    };
    let dir = std::path::Path::new(&dir);
    std::fs::create_dir_all(dir).unwrap();
    let mut ppm = format!("P6 {} {} 255\n", image.width, image.height).into_bytes();
    image.rgba.chunks(4).for_each(|p| ppm.extend(&p[..3]));
    std::fs::write(dir.join(format!("{name}.ppm")), ppm).unwrap();
}

/// Bloom at intensity 0 runs no pass and leaves the frame byte for byte as it was, whatever its
/// other settings; turning it on does change the frame (so the comparison means something).
#[test]
fn bloom_off_is_bitwise_unchanged() {
    let Some(mut r) = renderer() else { return };
    let (mut scene, camera) = glow_room(40.0, 4.0, bloom_off());
    let today = scene.render(&mut r, 160, 120);
    assert!(!has_pass(&r), "{:?}", r.stats().passes);
    set_bloom(
        &mut scene,
        camera,
        Bloom {
            intensity: 0.0,
            threshold: 2.0,
            knee: 0.25,
            radius: 3.0,
            ..Bloom::default()
        },
    );
    let off = scene.render(&mut r, 160, 120);
    assert!(!has_pass(&r), "{:?}", r.stats().passes);
    assert!(today.rgba == off.rgba, "intensity 0 changed the frame");
    set_bloom(&mut scene, camera, bloom_on());
    let on = scene.render(&mut r, 160, 120);
    assert!(has_pass(&r), "{:?}", r.stats().passes);
    assert!(on.rgba != today.rgba, "bloom on changes the frame");
}

/// The input is pre-exposed: one stop more exposure and twice the emission give the same image.
#[test]
fn bloom_follows_exposure() {
    let Some(mut r) = renderer() else { return };
    let (mut a, _) = glow_room(40.0, 4.0, bloom_on());
    let (mut b, _) = glow_room(80.0, 5.0, bloom_on());
    let (ia, ib) = (a.render(&mut r, 160, 120), b.render(&mut r, 160, 120));
    let worst = ia
        .rgba
        .iter()
        .zip(&ib.rgba)
        .map(|(x, y)| x.abs_diff(*y))
        .max()
        .unwrap();
    assert!(
        worst <= 1,
        "EV and emission scaled together differ by {worst}"
    );
}

/// Views that show data as is (not tonemapped) skip bloom: no pass, the same bytes as with it off.
#[test]
fn debug_view_modes_skip_bloom() {
    let Some(mut r) = renderer() else { return };
    for mode in [
        ViewMode::normals,
        ViewMode::albedo,
        ViewMode::unlit,
        ViewMode::overdraw,
    ] {
        let (mut off, _) = glow_room(40.0, 4.0, bloom_off());
        let (mut on, _) = glow_room(40.0, 4.0, bloom_on());
        let a = off.render_mode(&mut r, 96, 72, mode);
        let b = on.render_mode(&mut r, 96, 72, mode);
        assert!(!has_pass(&r), "{mode:?}: {:?}", r.stats().passes);
        assert!(a.rgba == b.rgba, "{mode:?} changed with bloom");
    }
    let (mut lit, _) = glow_room(40.0, 4.0, bloom_on());
    lit.render_mode(&mut r, 96, 72, ViewMode::lit);
    assert!(has_pass(&r), "the lit view blooms");
}

/// Bad settings on the camera fail the frame with an error naming the field.
#[test]
fn bad_bloom_settings_are_errors_naming_the_field() {
    let Some(mut r) = renderer() else { return };
    let (scene, _) = glow_room(
        40.0,
        4.0,
        Bloom {
            radius: -1.0,
            ..bloom_on()
        },
    );
    let rw = concordia_render::RenderWorld::extract(&scene.world);
    let mut assets = scene.assets;
    let err = r
        .render(
            &rw,
            &mut assets,
            &concordia_render::RenderRequest {
                camera: None,
                view: None,
                width: 32,
                height: 32,
                overlays: None,
                view_mode: ViewMode::lit,
                debug: Vec::new(),
                rigs: Vec::new(),
                ui: Default::default(),
            },
        )
        .unwrap_err();
    assert!(err.to_string().contains("radius"), "{err}");
}

/// `concordia_tests::known_gap` (the tests crate isn't a dependency): the halo flicker's gap.
#[path = "../../../tests/src/known_gap.rs"]
#[allow(dead_code)]
mod known_gap;

/// The halo's flicker against bar `halo_flicker` and its known gaps on this backend
/// (`tests/golden/m4_reference/m16_bloom_gaps.ron`): `Ok` with a line for the log, or why it fails.
fn judge_flicker(case: &str, flicker: f32) -> Result<String, String> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/golden/m4_reference/m16_bloom_gaps.ron"
    );
    let gaps = known_gap::GateGaps::from_text(&std::fs::read_to_string(path).unwrap())?;
    let bar = gaps.bar("halo_flicker")?;
    let gap = bar.on_backend(&common::backend().to_string()).get(case);
    known_gap::judge(case, flicker, bar.limit, gap, gaps.margin)
}

/// The halo (pixels black without bloom in every frame) stays steady while the camera strafes a
/// fifth of a pixel per frame, with the temporal resolve off and on: its flicker within the bar
/// (0.05, the halo of a linear chain, measured in the As built, plus margin) or its known gap
/// (without TAA the Karis-weighted first level follows the emitters' aliased edges).
#[test]
fn bloom_is_stable_under_camera_motion() {
    let Some(mut r) = renderer() else { return };
    let cases = [
        (
            "temporal_off",
            concordia_render::temporal::Temporal::default(),
        ),
        (
            "temporal_own",
            concordia_render::temporal::Temporal {
                backend: concordia_render::temporal::TemporalBackend::own,
                ..Default::default()
            },
        ),
    ];
    let mut failed = Vec::new();
    for (case, temporal) in cases {
        r.set_temporal(temporal);
        let flicker = halo_flicker(&mut r);
        match judge_flicker(case, flicker) {
            Ok(note) => eprintln!("halo_flicker {note}"),
            Err(e) => failed.push(e),
        }
    }
    r.set_temporal(Default::default());
    assert!(failed.is_empty(), "halo_flicker: {failed:#?}");
}

/// Strafes over small emissive cubes on black and measures the halo's flicker.
fn halo_flicker(r: &mut Renderer) -> f32 {
    let (w, h) = (128u32, 96u32);
    let mut s = Scene::new();
    let glow = s.material(
        "glow",
        M1 {
            base_color: [0.0, 0.0, 0.0, 1.0],
            emissive: [1.0, 0.8, 0.6],
            emissive_strength: 400.0,
            ..M1::default()
        },
    );
    for (x, y) in [(-1.2, 0.3), (0.1, -0.4), (1.0, 0.5)] {
        s.mesh(
            "cube",
            glow.clone(),
            Vec3::new(x, y, 0.0),
            Quat::from_rotation_z(0.4),
            // About 5 pixels: lamps, not single-pixel fireflies (which the Karis average keeps
            // from blooming, so they leave no halo to measure).
            Vec3::splat(0.2),
        );
    }
    // 4 world units over 96 pixels: a fifth of a pixel is 4 / 96 / 5.
    let step = 4.0 / h as f32 / 5.0;
    let camera = s.camera(
        Vec3::new(0.0, 0.0, 5.0),
        Vec3::ZERO,
        Camera {
            projection: Projection::Orthographic {
                height: 4.0,
                near: 0.1,
                far: 20.0,
            },
            exposure_ev100: 4.0,
            msaa: Msaa::Off,
            tonemap: Tonemap::Linear,
            ..Camera::reference()
        },
    );
    let frames = 24;
    let mut lit = Vec::new();
    let mut plain = Vec::new();
    for f in 0..frames + 8 {
        let x = step * f as f32;
        s.aim(camera, Vec3::new(x, 0.0, 5.0), Vec3::new(x, 0.0, 0.0));
        set_bloom(&mut s, camera, bloom_off());
        let off = s.render(r, w, h);
        set_bloom(&mut s, camera, bloom_on());
        let on = s.render(r, w, h);
        // The first 8 frames let the temporal history settle.
        if f >= 8 {
            plain.push(off);
            lit.push(on);
        }
    }
    let luma = |i: &Image, p: usize| {
        let c = &i.rgba[p * 4..p * 4 + 3];
        0.2126 * f32::from(c[0]) + 0.7152 * f32::from(c[1]) + 0.0722 * f32::from(c[2])
    };
    let tracks: Vec<Vec<f32>> = (0..(w * h) as usize)
        .filter(|&p| plain.iter().all(|i| luma(i, p) == 0.0))
        .map(|p| lit.iter().map(|i| luma(i, p)).collect::<Vec<f32>>())
        .filter(|t| t.iter().all(|v| *v >= 8.0))
        .collect();
    assert!(
        tracks.len() > 100,
        "a halo to measure: {} pixels",
        tracks.len()
    );
    concordia_testkit::flicker::temporal_flicker(&tracks).unwrap()
}

/// The emissive room with bloom on (fixed exposure; GI is off in these tests). Before and after
/// images go to `CONCORDIA_REVIEW_DIR` for review.
#[test]
fn bloom_emissive_golden() {
    let Some(mut r) = renderer() else { return };
    let (mut scene, camera) = glow_room(40.0, 4.0, bloom_off());
    let before = scene.render(&mut r, 256, 192);
    set_bloom(&mut scene, camera, bloom_on());
    let after = scene.render(&mut r, 256, 192);
    review("bloom_emissive_off", &before);
    review("bloom_emissive_on", &after);
    common::golden("bloom_emissive", &after);
}

/// The `bloom` view (M16 16.7a) shows the chain alone, whatever the intensity: the pass runs even
/// with bloom off, the image is the same at intensity 0 and 0.3, and it isn't the lit frame.
#[test]
fn bloom_view_shows_the_chain_whatever_the_intensity() {
    let Some(mut r) = renderer() else { return };
    let (mut scene, camera) = glow_room(40.0, 4.0, bloom_off());
    let lit = scene.render(&mut r, 160, 120);
    let off = scene.render_mode(&mut r, 160, 120, ViewMode::bloom);
    assert!(
        has_pass(&r),
        "the view runs the chain: {:?}",
        r.stats().passes
    );
    set_bloom(&mut scene, camera, bloom_on());
    let on = scene.render_mode(&mut r, 160, 120, ViewMode::bloom);
    assert_eq!(
        off.rgba, on.rgba,
        "the view doesn't depend on the intensity"
    );
    assert!(
        common::differing(&lit, &on, 8) > 160 * 120 / 4,
        "the view is the bloom, not the frame"
    );
    review("bloom_view", &on);
}

/// The bloom view's halo is brightest at the emitter and falls off away from it, and the view
/// follows the threshold: with one above every pixel it is black.
#[test]
fn bloom_view_follows_the_threshold() {
    let Some(mut r) = renderer() else { return };
    let (mut scene, camera) = glow_room(40.0, 4.0, bloom_off());
    let all = scene.render_mode(&mut r, 160, 120, ViewMode::bloom);
    assert!(all.rgba.chunks(4).any(|p| p[0] > 32), "something blooms");
    set_bloom(
        &mut scene,
        camera,
        Bloom {
            threshold: 64.0,
            knee: 0.0,
            ..bloom_off()
        },
    );
    let none = scene.render_mode(&mut r, 160, 120, ViewMode::bloom);
    let lit = none.rgba.chunks(4).filter(|p| p[..3] != [0, 0, 0]).count();
    assert_eq!(lit, 0, "nothing passes a threshold of 64");
}

/// Drawing the bloom view leaves the lit frame byte for byte as it was before.
#[test]
fn bloom_view_leaves_the_lit_frame_unchanged() {
    let Some(mut r) = renderer() else { return };
    let (mut scene, _) = glow_room(40.0, 4.0, bloom_off());
    let before = scene.render(&mut r, 160, 120);
    scene.render_mode(&mut r, 160, 120, ViewMode::bloom);
    let after = scene.render(&mut r, 160, 120);
    assert_eq!(before.rgba, after.rgba);
    assert!(!has_pass(&r), "lit with bloom off runs no chain");
}

/// A flat unlit grey (`grey` linear) filling an orthographic view, seen at unit exposure through
/// the linear display, with `bloom` and `grading`: every pixel is the same radiance. Returns the
/// scene and its camera.
fn flat_field(grey: f32, bloom: Bloom, grading: concordia_render::Grading) -> (Scene, EntityId) {
    let mut s = Scene::new();
    let flat = s.material("flat", common::unlit([grey, grey, grey, 1.0]));
    s.mesh(
        "cube",
        flat,
        Vec3::ZERO,
        Quat::IDENTITY,
        Vec3::new(40.0, 40.0, 0.1),
    );
    let camera = s.camera(
        Vec3::new(0.0, 0.0, 5.0),
        Vec3::ZERO,
        Camera {
            projection: Projection::Orthographic {
                height: 4.0,
                near: 0.1,
                far: 20.0,
            },
            msaa: Msaa::Off,
            exposure_ev100: (1.0f32 / 1.2).log2(),
            tonemap: Tonemap::Linear,
            bloom,
            grading,
            ..Camera::reference()
        },
    );
    (s, camera)
}

/// An 8-bit sRGB channel as linear.
fn decode(v: u8) -> f32 {
    let v = f32::from(v) / 255.0;
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// The bloom view's level matches bloom's CPU reference: over a flat field with no threshold the
/// glow (the levels' sum over the level count) is the field itself, so the view at the centre
/// reads back as the lit frame's radiance times the reference's glow ratio.
#[test]
fn bloom_view_level_matches_the_cpu_reference_glow() {
    use concordia_render_types::bloom::{HdrImage, composite};
    use std::num::NonZeroU32;
    let Some(mut r) = renderer() else { return };
    let (w, h) = (160u32, 120u32);
    let open = Bloom {
        threshold: 0.0,
        ..bloom_off()
    };
    let (mut scene, _) = flat_field(0.2, open, Default::default());
    let lit = scene.render(&mut r, w, h);
    let view = scene.render_mode(&mut r, w, h, ViewMode::bloom);
    let field = HdrImage::new(
        NonZeroU32::new(w).unwrap(),
        NonZeroU32::new(h).unwrap(),
        vec![[1.0; 3]; (w * h) as usize],
    )
    .unwrap();
    // At intensity 1 the composite is the frame minus its prefiltered self plus the glow: the
    // glow alone here (threshold 0).
    let whole = Bloom {
        intensity: 1.0,
        ..open
    };
    let glow = composite(&field, &whole).at(i64::from(w / 2), i64::from(h / 2))[1];
    let (x, y) = (w / 2, h / 2);
    let want = decode(common::pixel(&lit, x, y)[1]) * glow;
    let got = decode(common::pixel(&view, x, y)[1]);
    assert!(
        want > 0.1 && (got - want).abs() < 0.02 * want.max(0.05) + 0.004,
        "view {got}, CPU reference glow {glow} x lit {want}"
    );
}

/// The bloom view shows the chain, not the picture: a grade that changes the lit frame leaves
/// the view byte for byte as it is ungraded.
#[test]
fn bloom_view_is_not_graded() {
    let Some(mut r) = renderer() else { return };
    let open = Bloom {
        threshold: 0.0,
        ..bloom_off()
    };
    let mut grade = concordia_render::Grading::default();
    grade.global.gain = [0.5, 0.8, 1.0, 1.0];
    let (mut plain, _) = flat_field(0.2, open, Default::default());
    let (mut graded, _) = flat_field(0.2, open, grade);
    let lit = plain.render(&mut r, 160, 120);
    let lit_graded = graded.render(&mut r, 160, 120);
    assert_ne!(lit.rgba, lit_graded.rgba, "the grade changes the lit frame");
    let view = plain.render_mode(&mut r, 160, 120, ViewMode::bloom);
    let view_graded = graded.render_mode(&mut r, 160, 120, ViewMode::bloom);
    assert_eq!(view.rgba, view_graded.rgba, "the bloom view is ungraded");
}

/// Nor do the lens effects (M16 16.6) touch the bloom view: a vignette that darkens the lit
/// frame's corners leaves the view byte for byte.
#[test]
fn bloom_view_has_no_lens_effects() {
    let Some(mut r) = renderer() else { return };
    let open = Bloom {
        threshold: 0.0,
        ..bloom_off()
    };
    let (mut plain, _) = flat_field(0.2, open, Default::default());
    let (mut lensed, camera) = flat_field(0.2, open, Default::default());
    let mut c = lensed.world.get::<Camera>(camera).unwrap().clone();
    c.lens.vignette.intensity = 0.8;
    lensed.world.insert(camera, c).unwrap();
    let lit = plain.render(&mut r, 160, 120);
    let lit_lensed = lensed.render(&mut r, 160, 120);
    assert_ne!(
        lit.rgba, lit_lensed.rgba,
        "the vignette changes the lit frame"
    );
    let view = plain.render_mode(&mut r, 160, 120, ViewMode::bloom);
    let view_lensed = lensed.render_mode(&mut r, 160, 120, ViewMode::bloom);
    assert_eq!(
        view.rgba, view_lensed.rgba,
        "the bloom view has no lens effects"
    );
}

/// With perf mode on, bloom is timed as its own pass, just before the tonemap.
#[test]
fn bloom_is_timed_as_post_bloom() {
    let Some(mut r) = renderer() else { return };
    r.set_perf_mode(true);
    let (mut scene, _) = glow_room(40.0, 4.0, bloom_on());
    let (_, timing) = common::render_timed(&mut r, &mut scene, (160, 120));
    let names = r.stats().timed_passes;
    let at = |n: &str| names.iter().position(|p| p == n);
    let (bloom, tonemap) = (at(PASS), at("tonemap"));
    assert!(bloom.is_some() && bloom < tonemap, "{names:?}");
    let times = concordia_render::perf::pass_times(&names, &timing);
    assert!(times.iter().any(|t| t.name == PASS), "{times:?}");
}

/// Reports (never asserts) `post.bloom` and the tonemap's median GPU time at 1920 × 1080 against
/// M4's 0.8 ms `post` line. A measurement: run on an idle machine, in release, with
/// `cargo nextest run -p concordia-render --release --test bloom --run-ignored only --no-capture
/// -E 'test(bloom_post_line_is_reported)'`.
#[test]
#[ignore = "a measurement: run by hand on an idle machine with --run-ignored only --no-capture"]
fn bloom_post_line_is_reported() {
    let Some(mut r) = renderer() else { return };
    r.set_perf_mode(true);
    let (mut scene, _) = glow_room(40.0, 4.0, bloom_on());
    let times = common::median_pass_times(&mut r, &mut scene, (1920, 1080), 60);
    let ms = |n: &str| times.get(n).copied().unwrap_or(f64::NAN);
    let (bloom, tonemap) = (ms(PASS), ms("tonemap"));
    eprintln!(
        "post at 1920 × 1080 ({:?}, {}): {PASS} {bloom:.3} ms + tonemap {tonemap:.3} ms = {:.3} ms against the 0.8 ms post line; frame {:.3} ms",
        common::backend(),
        if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        bloom + tonemap,
        ms("frame"),
    );
}
