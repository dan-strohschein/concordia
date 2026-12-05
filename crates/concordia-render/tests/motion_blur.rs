//! Motion blur on the GPU (M16 16.5): off and still frames are bit for bit today's, the smear is the
//! motion times the shutter and stops at `max`, a static occluder keeps its edge, particles (zero
//! motion) stay sharp, strafing doesn't flicker, and bad settings name the field. It runs after the
//! temporal resolve and before bloom. Skips without a GPU unless CONCORDIA_REQUIRE_GPU=1.

mod common;

use common::sparx::{Sprites, play, steps};
use common::{Scene, renderer, unlit};
use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use concordia_render::temporal::{Temporal, TemporalBackend, Upscale};
use concordia_render::{Bloom, Camera, Image, MotionBlur, Msaa, Projection, Renderer, Tonemap};

/// The passes, in order.
const PASSES: [&str; 3] = [
    "post.motion_blur_tiles",
    "post.motion_blur_neighbours",
    "post.motion_blur_gather",
];
/// The image's size.
const W: u32 = 128;
const H: u32 = 96;
/// The orthographic view's height in world units: 24 pixels per unit.
const VIEW: f32 = 4.0;

/// World units for `px` pixels.
fn world(px: f32) -> f32 {
    px * VIEW / H as f32
}

/// Motion blur on with a 180° shutter and room for long blurs (half the width).
fn blur_on() -> MotionBlur {
    MotionBlur {
        amount: 0.5,
        max: 0.5,
        target_fps: None,
    }
}

/// An orthographic camera at z = 5 looking down -Z: unlit colours come out as they are.
fn camera(motion_blur: MotionBlur, msaa: Msaa) -> Camera {
    Camera {
        projection: Projection::Orthographic {
            height: VIEW,
            near: 0.1,
            far: 20.0,
        },
        msaa,
        exposure_ev100: (1.0f32 / 1.2).log2(),
        tonemap: Tonemap::Linear,
        clear: [0.0, 0.0, 0.0, 1.0],
        motion_blur,
        ..Camera::reference()
    }
}

/// Sets `camera`'s motion blur.
fn set_blur(scene: &mut Scene, camera: EntityId, blur: MotionBlur) {
    let mut c = scene.world.get::<Camera>(camera).unwrap().clone();
    c.motion_blur = blur;
    scene.world.insert(camera, c).unwrap();
}

/// Moves `entity` to x = `x` (y and z kept).
fn move_x(scene: &mut Scene, entity: EntityId, x: f32) {
    let mut t = *scene
        .world
        .get::<concordia_scene::builtin::Transform>(entity)
        .unwrap();
    t.translation.x = x;
    scene.world.insert(entity, t).unwrap();
}

/// Which of the passes ran last frame.
fn ran(r: &Renderer) -> Vec<String> {
    let passes = &r.stats().passes;
    passes
        .iter()
        .filter(|p| p.starts_with("post.motion_blur"))
        .cloned()
        .collect()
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

/// A white bar 12 pixels wide and 48 tall on black, and the camera.
fn bar_scene(blur: MotionBlur) -> (Scene, EntityId, EntityId) {
    let mut s = Scene::new();
    let white = s.material("white", unlit([1.0; 4]));
    let bar = s.mesh(
        "cube",
        white,
        Vec3::ZERO,
        Quat::IDENTITY,
        Vec3::new(world(12.0), world(48.0), 0.1),
    );
    let camera = s.camera(
        Vec3::new(0.0, 0.0, 5.0),
        Vec3::ZERO,
        camera(blur, Msaa::Off),
    );
    (s, bar, camera)
}

/// The bar's frame after moving `px` pixels right from x = `from` pixels (the first frame gives
/// the motion; the second is returned).
fn bar_frame(r: &mut Renderer, s: &mut Scene, bar: EntityId, (from, px): (f32, f32)) -> Image {
    move_x(s, bar, world(from));
    s.render(r, W, H);
    move_x(s, bar, world(from + px));
    s.render(r, W, H)
}

/// Pixels lit (any channel above black) in row `y`.
fn lit_in_row(image: &Image, y: u32) -> usize {
    (0..W)
        .filter(|&x| common::pixel(image, x, y)[..3].iter().any(|&c| c > 0))
        .count()
}

/// How far the bar smears: lit pixels per row with blur, less without, averaged over the bar's
/// middle rows.
fn smear(sharp: &Image, blurred: &Image) -> f32 {
    let rows = H / 2 - 16..H / 2 + 16;
    let total: f32 = rows
        .clone()
        .map(|y| lit_in_row(blurred, y) as f32 - lit_in_row(sharp, y) as f32)
        .sum();
    total / rows.len() as f32
}

/// With `amount` 0 nothing runs and the frame is byte for byte as before, whatever the other
/// settings; with it on the passes run and the moving bar changes.
#[test]
fn motion_blur_off_is_bitwise_unchanged() {
    let Some(mut r) = renderer() else { return };
    let (mut s, bar, camera) = bar_scene(MotionBlur::default());
    let today = bar_frame(&mut r, &mut s, bar, (-20.0, 16.0));
    assert!(ran(&r).is_empty(), "{:?}", r.stats().passes);
    let off = MotionBlur {
        amount: 0.0,
        max: 0.3,
        target_fps: Some(24.0),
    };
    set_blur(&mut s, camera, off);
    let still_off = bar_frame(&mut r, &mut s, bar, (-20.0, 16.0));
    assert!(ran(&r).is_empty(), "{:?}", r.stats().passes);
    assert!(today.rgba == still_off.rgba, "amount 0 changed the frame");
    set_blur(&mut s, camera, blur_on());
    let on = bar_frame(&mut r, &mut s, bar, (-20.0, 16.0));
    assert_eq!(ran(&r), PASSES, "{:?}", r.stats().passes);
    assert!(
        on.rgba != today.rgba,
        "motion blur on changes a moving frame"
    );
}

/// A frame with nothing moving is bit for bit the frame without motion blur, while the passes run:
/// without the resolve (one sample and 4× MSAA) and after the own TAA.
#[test]
fn still_frame_is_bitwise_unchanged() {
    let cases = [
        ("no temporal", Temporal::default(), Msaa::Off),
        ("no temporal, 4× MSAA", Temporal::default(), Msaa::X4),
        (
            "own TAA",
            Temporal {
                backend: TemporalBackend::own,
                upscale: Upscale::X1,
            },
            Msaa::Off,
        ),
        (
            "own TAA upscaling 2×",
            Temporal {
                backend: TemporalBackend::own,
                upscale: Upscale::X2,
            },
            Msaa::Off,
        ),
    ];
    for (case, temporal, msaa) in cases {
        let frames = |blur: MotionBlur| -> Option<(Image, Vec<String>)> {
            let mut r = renderer()?;
            r.set_temporal(temporal);
            let mut s = Scene::new();
            let white = s.material("white", unlit([1.0; 4]));
            let red = s.material("red", unlit([0.8, 0.1, 0.1, 1.0]));
            s.mesh(
                "cube",
                white,
                Vec3::ZERO,
                Quat::from_rotation_z(0.3),
                Vec3::splat(1.0),
            );
            s.mesh(
                "cube",
                red,
                Vec3::new(1.0, 0.5, -1.0),
                Quat::IDENTITY,
                Vec3::new(2.0, 0.4, 0.2),
            );
            s.camera(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, camera(blur, msaa));
            let mut last = None;
            for _ in 0..3 {
                last = Some(s.render(&mut r, W, H));
            }
            Some((last?, ran(&r)))
        };
        let Some((off, none)) = frames(MotionBlur::default()) else {
            return;
        };
        let (on, passes) = frames(blur_on()).unwrap();
        assert!(none.is_empty(), "{case}: {none:?}");
        assert_eq!(passes, PASSES, "{case}");
        assert!(off.rgba == on.rgba, "{case}: a still frame changed");
    }
}

/// A bar moving `v` pixels a frame smears over `v × amount` pixels (half each side), within
/// [`tolerance`].
#[test]
fn blur_length_matches_velocity_times_shutter() {
    let Some(mut r) = renderer() else { return };
    let (mut s, bar, camera) = bar_scene(MotionBlur::default());
    for (v, amount) in [(16.0, 0.5), (16.0, 1.0), (24.0, 0.5), (10.0, 1.0)] {
        set_blur(&mut s, camera, MotionBlur::default());
        let sharp = bar_frame(&mut r, &mut s, bar, (-20.0, v));
        set_blur(
            &mut s,
            camera,
            MotionBlur {
                amount,
                ..blur_on()
            },
        );
        let blurred = bar_frame(&mut r, &mut s, bar, (-20.0, v));
        let (got, want) = (smear(&sharp, &blurred), v * amount);
        eprintln!("v {v} amount {amount}: smear {got:.2} px, expected {want}");
        assert!(
            (got - want).abs() <= tolerance(want),
            "v {v} × amount {amount}: smear {got} px, expected {want}"
        );
    }
}

/// With `target_fps` the shutter is relative to the target's frame: at the renderer's 1/60 s
/// frames, a 30 fps target doubles the smear and a 120 fps one halves it.
#[test]
fn target_fps_scales_the_smear() {
    let Some(mut r) = renderer() else { return };
    let (mut s, bar, camera) = bar_scene(MotionBlur::default());
    let sharp = bar_frame(&mut r, &mut s, bar, (-20.0, 12.0));
    for (fps, want) in [(30.0, 12.0), (60.0, 6.0), (120.0, 3.0)] {
        set_blur(
            &mut s,
            camera,
            MotionBlur {
                target_fps: Some(fps),
                ..blur_on()
            },
        );
        let blurred = bar_frame(&mut r, &mut s, bar, (-20.0, 12.0));
        let got = smear(&sharp, &blurred);
        eprintln!("target {fps} fps: smear {got:.2} px, expected {want}");
        assert!(
            (got - want).abs() <= tolerance(want),
            "target {fps} fps: smear {got} px, expected {want}"
        );
    }
}

/// Bloom reads the blurred image: with bloom at intensity 1 the frame is all bloom, so a moving
/// bar's frame with motion blur differs from the same frame without it, beyond 8-bit noise.
#[test]
fn bloom_blooms_the_blurred_image() {
    let Some(mut r) = renderer() else { return };
    let (mut s, bar, camera) = bar_scene(MotionBlur::default());
    let all_bloom = Bloom {
        intensity: 1.0,
        ..Bloom::default()
    };
    let mut c = s.world.get::<Camera>(camera).unwrap().clone();
    c.bloom = all_bloom;
    s.world.insert(camera, c).unwrap();
    let sharp = bar_frame(&mut r, &mut s, bar, (-20.0, 32.0));
    set_blur(
        &mut s,
        camera,
        MotionBlur {
            amount: 1.0,
            ..blur_on()
        },
    );
    let blurred = bar_frame(&mut r, &mut s, bar, (-20.0, 32.0));
    let differ = common::differing(&sharp, &blurred, 2);
    assert!(
        differ > 200,
        "bloom of the blurred bar: {differ} pixels differ"
    );
}

/// How far a smear of `want` pixels may be from it: a pixel, plus 8% because the tip's pixels are
/// lit only when one of 7 stratified taps a side lands close enough to give them weight (the cone
/// falls to 0 there). Measured on Vulkan: 7–7.5% short at 16 and 32 pixels, 3.5% at 8.
fn tolerance(want: f32) -> f32 {
    1.0 + 0.08 * want
}

/// A blur longer than `max` of the width stops at it.
#[test]
fn blur_is_clamped_by_max() {
    let Some(mut r) = renderer() else { return };
    let (mut s, bar, camera) = bar_scene(MotionBlur::default());
    let sharp = bar_frame(&mut r, &mut s, bar, (-30.0, 40.0));
    for max in [0.125, 0.25] {
        set_blur(
            &mut s,
            camera,
            MotionBlur {
                amount: 1.0,
                max,
                target_fps: None,
            },
        );
        let blurred = bar_frame(&mut r, &mut s, bar, (-30.0, 40.0));
        let (got, want) = (smear(&sharp, &blurred), max * W as f32);
        eprintln!("max {max}: smear {got:.2} px, expected {want}");
        assert!(
            (got - want).abs() <= tolerance(want),
            "max {max}: smear {got} px, expected {want} (unclamped 40)"
        );
        set_blur(&mut s, camera, MotionBlur::default());
    }
}

/// A static green occluder in front of red and blue bars moving behind it keeps a sharp edge: its
/// pixels don't change and no green leaks onto the moving background, which does blur.
#[test]
fn no_leak_across_static_foreground_edge() {
    let Some(mut r) = renderer() else { return };
    let mut s = Scene::new();
    let green = s.material("green", unlit([0.0, 1.0, 0.0, 1.0]));
    let red = s.material("red", unlit([1.0, 0.0, 0.0, 1.0]));
    let blue = s.material("blue", unlit([0.0, 0.0, 1.0, 1.0]));
    let bars: Vec<(EntityId, f32)> = (0..12)
        .map(|i| {
            let x = world(-66.0 + 12.0 * i as f32);
            let paint = if i % 2 == 0 {
                red.clone()
            } else {
                blue.clone()
            };
            let id = s.mesh(
                "cube",
                paint,
                Vec3::new(x, 0.0, 0.0),
                Quat::IDENTITY,
                Vec3::new(world(6.0), world(80.0), 0.1),
            );
            (id, x)
        })
        .collect();
    s.mesh(
        "cube",
        green,
        Vec3::new(world(3.0), 0.0, 1.0),
        Quat::IDENTITY,
        Vec3::new(world(30.0), world(40.0), 0.1),
    );
    let camera = s.camera(
        Vec3::new(0.0, 0.0, 5.0),
        Vec3::ZERO,
        camera(MotionBlur::default(), Msaa::Off),
    );
    let mut frame = |s: &mut Scene, blur: MotionBlur| {
        set_blur(s, camera, blur);
        for (shift, keep) in [(0.0, false), (world(14.0), true)] {
            for (id, x) in &bars {
                move_x(s, *id, x + shift);
            }
            let image = s.render(&mut r, W, H);
            if keep {
                return image;
            }
        }
        unreachable!()
    };
    let sharp = frame(&mut s, MotionBlur::default());
    let blurred = frame(&mut s, blur_on());
    let (mut occluder, mut leaks, mut changed) = (0, Vec::new(), 0);
    for (i, (a, b)) in sharp.rgba.chunks(4).zip(blurred.rgba.chunks(4)).enumerate() {
        let at = (i as u32 % W, i as u32 / W);
        if a[1] > 0 {
            occluder += 1;
            let worst = a.iter().zip(b).map(|(p, q)| p.abs_diff(*q)).max().unwrap();
            assert!(worst <= 1, "occluder pixel {at:?} changed: {a:?} → {b:?}");
        } else if b[1] > 1 {
            leaks.push((at, b.to_vec()));
        }
        changed += usize::from(a != b);
    }
    assert!(occluder > 500, "an occluder to check: {occluder} pixels");
    assert!(
        leaks.is_empty(),
        "green leaked onto the background: {leaks:?}"
    );
    assert!(
        changed > 500,
        "the background blurs: {changed} pixels changed"
    );
}

/// Particles write zero motion (M11), so they aren't blurred (by design): with a moving bar
/// elsewhere in the frame blurring, the particles' pixels are the same with motion blur on.
#[test]
fn particles_are_not_blurred() {
    let render = |blur: MotionBlur| -> Option<Image> {
        let mut r = renderer()?;
        let mut s = Scene::new();
        let white = s.material("white", unlit([1.0; 4]));
        let bar = s.mesh(
            "cube",
            white.clone(),
            Vec3::new(world(-40.0), 0.0, 0.0),
            Quat::IDENTITY,
            Vec3::new(world(8.0), world(60.0), 0.1),
        );
        let sprites = Sprites {
            count: 4,
            start: Vec3::new(world(16.0), world(-24.0), 0.5),
            step: Vec3::new(0.0, world(16.0), 0.0),
            velocity: Vec3::new(world(16.0) * 60.0, 0.0, 0.0),
            size: [world(6.0), world(6.0)],
            ..Sprites::default()
        };
        let effect = sprites.add(&mut s, &white, "sparks");
        play(
            &mut s,
            &effect,
            Vec3::ZERO,
            common::sparx::fresh_generation(),
        );
        s.camera(
            Vec3::new(0.0, 0.0, 5.0),
            Vec3::ZERO,
            camera(blur, Msaa::Off),
        );
        let mut last = None;
        for f in 0..3u64 {
            move_x(&mut s, bar, world(-40.0 + 12.0 * f as f32));
            steps(&mut r, f + 1, 1);
            last = Some(s.render(&mut r, W, H));
        }
        assert_eq!(ran(&r).is_empty(), !blur.is_on(), "{:?}", r.stats().passes);
        last
    };
    let Some(sharp) = render(MotionBlur::default()) else {
        return;
    };
    let blurred = render(blur_on()).unwrap();
    let right_half = |i: &Image| -> Vec<u8> {
        i.rgba
            .chunks(4 * W as usize)
            .flat_map(|row| row[4 * W as usize / 2..].to_vec())
            .collect()
    };
    let particles = right_half(&sharp).iter().filter(|&&c| c > 0).count();
    assert!(
        particles > 100,
        "particles to check: {particles} channels lit"
    );
    assert!(
        right_half(&sharp) == right_half(&blurred),
        "the particles changed with motion blur on"
    );
    assert!(sharp.rgba != blurred.rgba, "the moving bar blurs");
}

/// Bad settings on the camera fail the frame with an error naming the field.
#[test]
fn bad_motion_blur_settings_are_errors_naming_the_field() {
    let Some(mut r) = renderer() else { return };
    for (field, blur) in [
        (
            "amount",
            MotionBlur {
                amount: 1.5,
                ..blur_on()
            },
        ),
        (
            "max",
            MotionBlur {
                max: -0.1,
                ..blur_on()
            },
        ),
        (
            "target_fps",
            MotionBlur {
                target_fps: Some(0.0),
                ..blur_on()
            },
        ),
    ] {
        let (scene, _, _) = bar_scene(blur);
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
                    view_mode: concordia_render::ViewMode::lit,
                    debug: Vec::new(),
                    rigs: Vec::new(),
                    ui: Default::default(),
                },
            )
            .unwrap_err();
        assert!(err.to_string().contains(field), "{field}: {err}");
    }
}

/// The passes run after the temporal resolve and before bloom, so bloom blooms the blurred image;
/// debug views skip them.
#[test]
fn motion_blur_runs_after_the_resolve_and_before_bloom() {
    let Some(mut r) = renderer() else { return };
    r.set_temporal(Temporal {
        backend: TemporalBackend::own,
        upscale: Upscale::X1,
    });
    let (mut s, bar, camera) = bar_scene(blur_on());
    let mut c = s.world.get::<Camera>(camera).unwrap().clone();
    c.bloom = Bloom {
        intensity: 0.2,
        ..Bloom::default()
    };
    s.world.insert(camera, c).unwrap();
    bar_frame(&mut r, &mut s, bar, (-20.0, 16.0));
    let passes = r.stats().passes;
    let at = |n: &str| passes.iter().position(|p| p == n);
    let (resolve, tiles, gather, bloom) = (
        at("temporal.resolve"),
        at(PASSES[0]),
        at(PASSES[2]),
        at("post.bloom"),
    );
    assert!(
        resolve.is_some() && resolve < tiles && tiles < gather && gather < bloom,
        "{passes:?}"
    );
    s.render_mode(&mut r, W, H, concordia_render::ViewMode::normals);
    assert!(ran(&r).is_empty(), "debug views show data as is");
    r.set_temporal(Temporal::default());
}

/// `concordia_tests::known_gap` (the tests crate isn't a dependency): the strafe's flicker gaps.
#[path = "../../../tests/src/known_gap.rs"]
#[allow(dead_code)]
mod known_gap;

/// The strafe's flicker against bar `strafe_flicker` and its known gaps on this backend
/// (`tests/golden/m4_reference/m16_motion_blur_gaps.ron`): `Ok` with a line, or why it fails.
fn judge_flicker(case: &str, flicker: f32) -> Result<String, String> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/golden/m4_reference/m16_motion_blur_gaps.ron"
    );
    let gaps = known_gap::GateGaps::from_text(&std::fs::read_to_string(path).unwrap())?;
    let bar = gaps.bar("strafe_flicker")?;
    let gap = bar.on_backend(&common::backend().to_string()).get(case);
    known_gap::judge(case, flicker, bar.limit, gap, gaps.margin)
}

/// A camera strafing 8.6 pixels a frame over cubes: the blurred frames flicker no more than the
/// sharp ones and than the bar in the gaps file (measured and justified there), with the temporal
/// resolve off and on.
/// The before and after images go to `CONCORDIA_REVIEW_DIR`.
#[test]
fn motion_blur_stays_under_flicker_bound_while_strafing() {
    let cases = [
        ("temporal_off", Temporal::default()),
        (
            "temporal_own",
            Temporal {
                backend: TemporalBackend::own,
                upscale: Upscale::X1,
            },
        ),
    ];
    let mut failed = Vec::new();
    for (case, temporal) in cases {
        let Some(sharp) = strafe(temporal, MotionBlur::default()) else {
            return;
        };
        let blurred = strafe(temporal, blur_on()).unwrap();
        review(
            &format!("motion_blur_strafe_{case}_off"),
            sharp.last().unwrap(),
        );
        review(
            &format!("motion_blur_strafe_{case}_on"),
            blurred.last().unwrap(),
        );
        let (off, on) = (flicker(&sharp), flicker(&blurred));
        eprintln!("{case}: strafe flicker {on:.4} with motion blur, {off:.4} without");
        if on > off {
            failed.push(format!(
                "{case}: {on} flickers more than without motion blur ({off})"
            ));
        }
        match judge_flicker(case, on) {
            Ok(note) => eprintln!("strafe_flicker {note}"),
            Err(e) => failed.push(e),
        }
    }
    assert!(failed.is_empty(), "strafe_flicker: {failed:#?}");
}

/// The frames of a fresh renderer's camera strafing over lit cubes (the first 8 dropped while the
/// history settles).
fn strafe(temporal: Temporal, blur: MotionBlur) -> Option<Vec<Image>> {
    let mut r = renderer()?;
    r.set_temporal(temporal);
    let mut s = Scene::new();
    let paints = [
        s.material("a", unlit([0.9, 0.7, 0.2, 1.0])),
        s.material("b", unlit([0.2, 0.5, 0.9, 1.0])),
        s.material("floor", unlit([0.15, 0.15, 0.15, 1.0])),
    ];
    s.mesh(
        "cube",
        paints[2].clone(),
        Vec3::new(0.0, 0.0, -1.0),
        Quat::IDENTITY,
        Vec3::new(40.0, 40.0, 0.1),
    );
    for i in 0..16 {
        let (x, y) = (-6.0 + 0.9 * i as f32, if i % 2 == 0 { -0.6 } else { 0.7 });
        s.mesh(
            "cube",
            paints[i % 2].clone(),
            Vec3::new(x, y, 0.0),
            Quat::from_rotation_z(0.35 * i as f32),
            Vec3::splat(0.5),
        );
    }
    let camera = s.camera(
        Vec3::new(0.0, 0.0, 5.0),
        Vec3::ZERO,
        camera(blur, Msaa::Off),
    );
    let step = world(8.6);
    let mut frames = Vec::new();
    for f in 0..32 {
        let x = -2.0 + step * f as f32;
        s.aim(camera, Vec3::new(x, 0.0, 5.0), Vec3::new(x, 0.0, 0.0));
        let image = s.render(&mut r, W, H);
        if f >= 8 {
            frames.push(image);
        }
    }
    Some(frames)
}

/// `temporal_flicker` over every pixel's 8-bit luma.
fn flicker(frames: &[Image]) -> f32 {
    let luma = |i: &Image, p: usize| {
        let c = &i.rgba[p * 4..p * 4 + 3];
        0.2126 * f32::from(c[0]) + 0.7152 * f32::from(c[1]) + 0.0722 * f32::from(c[2])
    };
    let tracks: Vec<Vec<f32>> = (0..(W * H) as usize)
        .map(|p| frames.iter().map(|i| luma(i, p)).collect())
        .collect();
    concordia_testkit::flicker::temporal_flicker(&tracks).unwrap()
}

/// Post views (M16 16.7a): `bloom` and `exposure_histogram` show the lit image, so it blurs as
/// under `lit`; `coc` shows data (the circle of confusion), so no motion blur pass runs.
#[test]
fn post_views_blur_the_lit_image_but_not_the_coc() {
    use concordia_render::ViewMode;
    let Some(mut r) = renderer() else { return };
    let (mut s, bar, _) = bar_scene(blur_on());
    for (mode, blurs) in [
        (ViewMode::bloom, true),
        (ViewMode::exposure_histogram, true),
        (ViewMode::coc, false),
    ] {
        move_x(&mut s, bar, world(-20.0));
        s.render_mode(&mut r, W, H, mode);
        move_x(&mut s, bar, world(-4.0));
        s.render_mode(&mut r, W, H, mode);
        let want: Vec<&str> = if blurs { PASSES.to_vec() } else { vec![] };
        assert_eq!(ran(&r), want, "{mode:?}: {:?}", r.stats().passes);
    }
}
