//! Depth of field (M16 16.4, ADR-0343): off is today's frame bit for bit; on, the focus plane stays
//! sharp, the blur follows the thin lens's circle of confusion, depth edges don't halo, TAA keeps it
//! stable, and every depth path (temporal, MSAA, neither) runs it.

mod common;
use common::{Scene, renderer, unlit};
use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use concordia_render::temporal::{Temporal, TemporalBackend, Upscale};
use concordia_render::{Camera, DepthOfField, Image, Msaa, Projection, Renderer, Sensor, Tonemap};

/// The image size.
const SIZE: (u32, u32) = (320, 180);
/// A 20° vertical field of view: a 68 mm lens on the default 24 mm tall sensor.
const FOV: f32 = 20.0;
/// The near post's and the far wall's distances from the camera, in metres.
const POST: f32 = 2.0;
const WALL: f32 = 10.0;
/// The goldens' suite.
const SUITE: &str = "m16_dof";

/// A camera with one sample, linear display (so pixels read back as linear light below 1) and
/// `dof`.
fn camera(dof: DepthOfField) -> Camera {
    Camera {
        projection: Projection::Perspective {
            fov_y: FOV.to_radians(),
            near: 0.1,
            far: 1000.0,
        },
        msaa: Msaa::Off,
        tonemap: Tonemap::Linear,
        depth_of_field: dof,
        ..Camera::reference()
    }
}

/// Depth of field on, focused at `focus` metres with `aperture`.
fn focused(focus: f32, aperture: f32) -> DepthOfField {
    DepthOfField {
        enabled: true,
        aperture,
        focus_distance: focus,
        ..DepthOfField::default()
    }
}

/// The wall: vertical stripes 0.5 m wide (dark and light grey, unlit) filling the view at `WALL`, and in
/// front of it at `POST` a red post 0.08 m wide, left of the centre. Returns the scene and its
/// camera.
fn post_and_wall(dof: DepthOfField) -> (Scene, EntityId) {
    stripes_and_post(FOV, Some((-0.1, POST, 0.08)), dof)
}

/// The striped wall at `WALL` and, when given, a red post at `(x, distance, width)` metres, seen
/// with a `fov`° vertical field of view.
fn stripes_and_post(
    fov: f32,
    post: Option<(f32, f32, f32)>,
    dof: DepthOfField,
) -> (Scene, EntityId) {
    stripes_and_posts(fov, post.as_slice(), dof)
}

/// The striped wall at `WALL` and red posts at `(x, distance, width)` metres, seen with a `fov`°
/// vertical field of view.
fn stripes_and_posts(fov: f32, posts: &[(f32, f32, f32)], dof: DepthOfField) -> (Scene, EntityId) {
    let mut scene = Scene::new();
    let dark = scene.material("dark", unlit([0.05, 0.05, 0.05, 1.0]));
    let light = scene.material("light", unlit([0.6, 0.6, 0.6, 1.0]));
    let red = scene.material("red", unlit([0.8, 0.05, 0.03, 1.0]));
    let one = Quat::IDENTITY;
    for i in -12..12 {
        let paint = if i % 2 == 0 {
            dark.clone()
        } else {
            light.clone()
        };
        let at = Vec3::new(i as f32 * 0.5 + 0.25, 0.0, -WALL);
        scene.mesh("cube", paint, at, one, Vec3::new(0.5, 8.0, 0.05));
    }
    for &(x, z, width) in posts {
        let at = Vec3::new(x, 0.0, -z);
        scene.mesh("cube", red.clone(), at, one, Vec3::new(width, 4.0, width));
    }
    let id = scene.camera(Vec3::ZERO, Vec3::new(0.0, 0.0, -1.0), camera_fov(fov, dof));
    (scene, id)
}

/// [`camera`] with a `fov`° vertical field of view.
fn camera_fov(fov: f32, dof: DepthOfField) -> Camera {
    Camera {
        projection: Projection::Perspective {
            fov_y: fov.to_radians(),
            near: 0.1,
            far: 1000.0,
        },
        ..camera(dof)
    }
}

/// The CPU reference's circle of confusion for `dof` at a `fov`° field of view and [`SIZE`].
fn terms(fov: f32, dof: &DepthOfField) -> concordia_render_types::dof::CocTerms {
    dof.lens(fov.to_radians())
        .unwrap()
        .terms(SIZE.0, SIZE.1)
        .unwrap()
}

/// Red minus the mean of green and blue at (x, y), in linear light.
fn red_excess(image: &Image, x: u32, y: u32) -> f32 {
    let p = common::pixel(image, x, y).map(srgb_decode);
    p[0] - 0.5 * (p[1] + p[2])
}

/// The wall alone: dark left of x = 0 and light right of it, at `WALL`.
fn edge_wall(dof: DepthOfField) -> Scene {
    let mut scene = Scene::new();
    let dark = scene.material("dark", unlit([0.05, 0.05, 0.05, 1.0]));
    let light = scene.material("light", unlit([0.8, 0.8, 0.8, 1.0]));
    let one = Quat::IDENTITY;
    let size = Vec3::new(8.0, 8.0, 0.05);
    scene.mesh("cube", dark, Vec3::new(-4.0, 0.0, -WALL), one, size);
    scene.mesh("cube", light, Vec3::new(4.0, 0.0, -WALL), one, size);
    scene.camera(Vec3::ZERO, Vec3::new(0.0, 0.0, -1.0), camera(dof));
    scene
}

fn set_dof(scene: &mut Scene, id: EntityId, dof: DepthOfField) {
    let mut c: Camera = scene.world.get::<Camera>(id).unwrap().clone();
    c.depth_of_field = dof;
    scene.world.insert(id, c).unwrap();
}

fn set_msaa(scene: &mut Scene, id: EntityId, msaa: Msaa) {
    let mut c: Camera = scene.world.get::<Camera>(id).unwrap().clone();
    c.msaa = msaa;
    scene.world.insert(id, c).unwrap();
}

fn render(r: &mut Renderer, scene: &mut Scene) -> Image {
    scene.render(r, SIZE.0, SIZE.1)
}

fn srgb_decode(v: u8) -> f32 {
    let v = f32::from(v) / 255.0;
    if v <= 0.040_45 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

/// The linear luminance of pixel (x, y).
fn luma(image: &Image, x: u32, y: u32) -> f32 {
    let p = common::pixel(image, x, y);
    0.2126 * srgb_decode(p[0]) + 0.7152 * srgb_decode(p[1]) + 0.0722 * srgb_decode(p[2])
}

/// The post's columns in the sharp frame: pixels whose red clearly beats their green.
fn post_columns(sharp: &Image) -> (u32, u32) {
    let y = SIZE.1 / 2;
    let red: Vec<u32> = (0..SIZE.0)
        .filter(|&x| {
            let p = common::pixel(sharp, x, y);
            p[0] > 120 && p[1] < 80
        })
        .collect();
    assert!(!red.is_empty(), "the post is visible");
    (red[0], red[red.len() - 1])
}

/// Names of the frame's DoF passes.
fn dof_passes(r: &Renderer) -> Vec<String> {
    r.stats()
        .passes
        .into_iter()
        .filter(|p| p.starts_with("post.dof"))
        .collect()
}

/// With depth of field off, the frame is today's bit for bit whatever its other settings, and no
/// DoF pass runs; on any path (plain, MSAA, temporal).
#[test]
fn dof_off_is_bitwise_unchanged() {
    let Some(mut r) = renderer() else { return };
    let off = DepthOfField {
        enabled: false,
        aperture: 1.4,
        focus_distance: 0.5,
        max_coc: 0.1,
        sensor: Sensor {
            width: 50.0,
            height: 30.0,
        },
    };
    for (msaa, temporal) in [
        (Msaa::Off, Temporal::default()),
        (Msaa::X4, Temporal::default()),
        (Msaa::Off, own()),
    ] {
        r.set_temporal(temporal);
        r.reset_motion_history();
        let (mut scene, id) = post_and_wall(DepthOfField::default());
        set_msaa(&mut scene, id, msaa);
        let before = render(&mut r, &mut scene);
        let passes_before = r.stats().passes;
        r.reset_motion_history();
        set_dof(&mut scene, id, off);
        let after = render(&mut r, &mut scene);
        assert_eq!(before, after, "{msaa:?} {temporal:?}: off is today's frame");
        assert_eq!(r.stats().passes, passes_before, "{msaa:?}: the same passes");
        assert!(dof_passes(&r).is_empty(), "{:?}", r.stats().passes);
    }
}

/// Focused on the wall, the wall away from the blurred post renders exactly as without DoF, and
/// the post (1.6 m in front, a 10 px circle) blurs past its edges.
#[test]
fn in_focus_plane_stays_sharp() {
    let Some(mut r) = renderer() else { return };
    let (mut scene, id) = post_and_wall(DepthOfField::default());
    let sharp = render(&mut r, &mut scene);
    set_dof(&mut scene, id, focused(WALL, 1.4));
    let blurred = render(&mut r, &mut scene);
    assert!(!dof_passes(&r).is_empty(), "{:?}", r.stats().passes);
    let (left, right) = post_columns(&sharp);
    // The post's blur reaches at most the largest radius (max_coc of the width) past its edges.
    let reach = (0.025 * SIZE.0 as f32).ceil() as u32 + 2;
    let mut checked = 0;
    for y in 0..SIZE.1 {
        for x in (0..SIZE.0).filter(|&x| x + reach < left || x > right + reach) {
            assert_eq!(
                common::pixel(&sharp, x, y),
                common::pixel(&blurred, x, y),
                "in-focus pixel ({x}, {y})"
            );
            checked += 1;
        }
    }
    assert!(checked > (SIZE.0 * SIZE.1) as usize / 2, "{checked}");
    assert!(spreads(&sharp, &blurred, left), "the post's edge blurs");
}

/// Whether the post's red spreads past its left edge `left` (2 pixels out) from `sharp` to
/// `blurred`: its 10 px circle reaches that far, its 20 px width keeps its centre solid.
fn spreads(sharp: &Image, blurred: &Image, left: u32) -> bool {
    let y = SIZE.1 / 2;
    let excess = |image: &Image| {
        let p = common::pixel(image, left - 2, y).map(srgb_decode);
        p[0] - 0.5 * (p[1] + p[2])
    };
    excess(blurred) > excess(sharp) + 0.05
}

/// The 10 %–90 % width in pixels of the edge in row `y` (dark left, light right), interpolated.
fn edge_width(image: &Image, y: u32) -> f32 {
    let row: Vec<f32> = (0..image.width).map(|x| luma(image, x, y)).collect();
    let (lo, hi) = (row[0], row[row.len() - 1]);
    assert!(hi > lo + 0.3, "an edge: {lo} → {hi}");
    let crossing = |t: f32| {
        let level = lo + t * (hi - lo);
        let i = row
            .windows(2)
            .position(|w| w[0] < level && w[1] >= level)
            .unwrap();
        i as f32 + (level - row[i]) / (row[i + 1] - row[i])
    };
    crossing(0.9) - crossing(0.1)
}

/// The 10 %–90 % width of an edge blurred by a uniform disc of diameter `d` pixels: the disc's
/// area left of x is `(θ − sin θ) / 2π` of it for the chord at angle θ (`x = r · cos(θ / 2)`).
fn disc_edge_width(d: f32) -> f32 {
    let r = d / 2.0;
    let fraction = |x: f32| {
        let c = (x / r).clamp(-1.0, 1.0);
        let theta = 2.0 * c.acos();
        1.0 - (theta - theta.sin()) / (2.0 * std::f32::consts::PI)
    };
    let solve = |t: f32| {
        let (mut a, mut b) = (-r, r);
        for _ in 0..60 {
            let m = 0.5 * (a + b);
            if fraction(m) < t { a = m } else { b = m }
        }
        0.5 * (a + b)
    };
    solve(0.9) - solve(0.1)
}

/// Focused at 2 m, the wall's edge at 10 m widens with the aperture as the analytic circle of
/// confusion says: each stop doubles the circle, and the measured edge matches a disc of that
/// diameter (within a pixel and a quarter, for the half-resolution gather and the pixel grid).
#[test]
fn blur_grows_with_analytic_coc() {
    let Some(mut r) = renderer() else { return };
    let y = SIZE.1 / 2;
    let sharp = edge_width(&render(&mut r, &mut edge_wall(DepthOfField::default())), y);
    let mut last = sharp;
    for aperture in [8.0f32, 4.0, 2.0, 1.4] {
        let dof = focused(POST, aperture);
        let lens = dof.lens(FOV.to_radians()).unwrap();
        let diameter = lens.terms(SIZE.0, SIZE.1).unwrap().diameter(WALL);
        let image = render(&mut r, &mut edge_wall(dof));
        let width = edge_width(&image, y);
        let want = disc_edge_width(diameter).hypot(sharp);
        eprintln!("f/{aperture}: CoC {diameter:.2} px, edge {width:.2} px, disc {want:.2} px");
        assert!(width > last, "f/{aperture}: {width} after {last}");
        assert!(
            (width - want).abs() <= 1.25 + 0.25 * want,
            "f/{aperture}: edge {width} px, a {diameter} px disc gives {want} px"
        );
        last = width;
    }
}

/// Mean red excess (red minus the mean of green and blue) of the wall pixels within `band` of the
/// post's columns, on either side.
fn red_beside(image: &Image, (left, right): (u32, u32), band: u32) -> f32 {
    let (mut sum, mut n) = (0.0, 0.0);
    for y in SIZE.1 / 4..3 * SIZE.1 / 4 {
        for x in (left.saturating_sub(band)..left).chain(right + 1..(right + 1 + band).min(SIZE.0))
        {
            let p = common::pixel(image, x, y).map(srgb_decode);
            sum += p[0] - 0.5 * (p[1] + p[2]);
            n += 1.0;
        }
    }
    sum / n
}

/// A sharp post in front of a blurred far wall keeps its colour off the wall (no halo: the wall's
/// blur gathers only the wall), and the post itself stays as it was; a blurred post in front of a
/// sharp wall spreads over it without a dark or bright ring (every pixel stays between the wall's
/// and the post's values). Both are goldens for review.
#[test]
fn no_halo_at_depth_edges() {
    let Some(mut r) = renderer() else { return };
    let (mut scene, id) = post_and_wall(DepthOfField::default());
    let sharp = render(&mut r, &mut scene);
    let columns = post_columns(&sharp);
    set_dof(&mut scene, id, focused(POST, 1.4));
    let sharp_post = render(&mut r, &mut scene);
    let leak = red_beside(&sharp_post, columns, 3) - red_beside(&sharp, columns, 3);
    assert!(
        leak <= 0.01,
        "the post's red leaks onto the blurred wall: {leak}"
    );
    let y = SIZE.1 / 2;
    for x in columns.0 + 1..columns.1 {
        assert_eq!(
            common::pixel(&sharp, x, y),
            common::pixel(&sharp_post, x, y),
            "the in-focus post at ({x}, {y})"
        );
    }
    set_dof(&mut scene, id, focused(WALL, 1.4));
    let blurred_post = render(&mut r, &mut scene);
    // Around the post the result is a mix of the post and the wall stripes behind it.
    let (lo, hi) = (0..SIZE.0).fold((f32::MAX, f32::MIN), |(lo, hi), x| {
        let l = luma(&sharp, x, y);
        (lo.min(l), hi.max(l))
    });
    for x in 0..SIZE.0 {
        let l = luma(&blurred_post, x, y);
        assert!(
            l >= lo - 0.01 && l <= hi + 0.01,
            "a ring at ({x}, {y}): {l} outside {lo}..{hi}"
        );
    }
    common::assert_goldens_in(
        SUITE,
        &[
            ("sharp_post_far_wall", &sharp_post),
            ("blurred_post_sharp_wall", &blurred_post),
        ],
    );
}

fn own() -> Temporal {
    Temporal {
        backend: TemporalBackend::own,
        upscale: Upscale::X1,
    }
}

/// The frame-to-frame flicker (testkit's metric over each pixel's luminance) of `frames` frames of
/// the post and wall strafing 1 cm a frame under the own TAA, after 16 frames to converge.
fn strafing_flicker(r: &mut Renderer, dof: DepthOfField, frames: u32) -> f32 {
    let (mut scene, id) = post_and_wall(dof);
    r.set_temporal(own());
    r.reset_motion_history();
    let step = Vec3::new(0.01, 0.0, 0.0);
    let mut images = Vec::new();
    for f in 0..16 + frames {
        let eye = step * f as f32;
        scene.aim(id, eye, eye + Vec3::new(0.0, 0.0, -1.0));
        let image = render(r, &mut scene);
        if f >= 16 {
            images.push(image);
        }
    }
    r.set_temporal(Temporal::default());
    let tracks: Vec<Vec<f32>> = (0..SIZE.0 * SIZE.1)
        .map(|i| {
            let (x, y) = (i % SIZE.0, i / SIZE.0);
            images.iter().map(|image| luma(image, x, y)).collect()
        })
        .collect();
    concordia_testkit::flicker::temporal_flicker(&tracks).unwrap()
}

/// Under the own TAA with the camera strafing, depth of field adds no flicker: the gather is
/// fixed (no per-frame pattern) and a blur only lowers contrast, so the bound is the flicker of
/// the same strafe without DoF (plus 5 % for the jittered gather's half-resolution grid).
#[test]
fn dof_is_stable_under_taa() {
    let Some(mut r) = renderer() else { return };
    let without = strafing_flicker(&mut r, DepthOfField::default(), 12);
    let with = strafing_flicker(&mut r, focused(WALL, 1.4), 12);
    eprintln!("strafing flicker: without DoF {without:.5}, with {with:.5}");
    assert!(
        with <= 1.05 * without,
        "DoF flickers under TAA: {with} against {without} without"
    );
}

/// Depth of field runs on each depth path: one sample without temporal (the forward depth kept
/// sampleable), MSAA without temporal (the depth resolved with min), and the temporal resolve's
/// depth; each blurs the post focused on the wall and names its passes `post.dof_*`.
#[test]
fn dof_with_msaa_and_without_temporal_works() {
    let Some(mut r) = renderer() else { return };
    for (msaa, temporal) in [
        (Msaa::Off, Temporal::default()),
        (Msaa::X4, Temporal::default()),
        (Msaa::Off, own()),
    ] {
        r.set_temporal(temporal);
        r.reset_motion_history();
        let (mut scene, id) = post_and_wall(DepthOfField::default());
        set_msaa(&mut scene, id, msaa);
        let sharp = render(&mut r, &mut scene);
        let (left, _) = post_columns(&sharp);
        r.reset_motion_history();
        set_dof(&mut scene, id, focused(WALL, 1.4));
        let blurred = render(&mut r, &mut scene);
        let passes = dof_passes(&r);
        assert!(
            passes.len() >= 3 && passes.iter().any(|p| p == "post.dof_composite"),
            "{msaa:?} {temporal:?}: {passes:?}"
        );
        assert!(
            spreads(&sharp, &blurred, left),
            "{msaa:?} {temporal:?}: the post blurs past its edge"
        );
    }
    r.set_temporal(Temporal::default());
}

/// Bad settings on an enabled camera fail the frame with an error naming the field; an
/// orthographic camera or a debug view renders without DoF.
#[test]
fn renderer_refuses_bad_dof_settings() {
    let Some(mut r) = renderer() else { return };
    let (mut scene, id) = post_and_wall(DepthOfField::default());
    set_dof(
        &mut scene,
        id,
        DepthOfField {
            aperture: 0.1,
            ..focused(WALL, 2.0)
        },
    );
    let rw = concordia_render::RenderWorld::extract(&scene.world);
    let err = r
        .render(
            &rw,
            &mut scene.assets,
            &concordia_render::RenderRequest {
                camera: None,
                view: None,
                width: SIZE.0,
                height: SIZE.1,
                overlays: None,
                view_mode: concordia_render::ViewMode::lit,
                debug: Vec::new(),
                rigs: Vec::new(),
                ui: Default::default(),
            },
        )
        .expect_err("aperture 0.1 is refused");
    assert!(err.to_string().contains("depth_of_field.aperture"), "{err}");
    set_dof(&mut scene, id, focused(WALL, 2.0));
    let _ = scene.render_mode(&mut r, SIZE.0, SIZE.1, concordia_render::ViewMode::albedo);
    assert!(dof_passes(&r).is_empty(), "debug views show raw data");
    let mut c: Camera = scene.world.get::<Camera>(id).unwrap().clone();
    c.projection = Projection::Orthographic {
        height: 4.0,
        near: 0.1,
        far: 100.0,
    };
    scene.world.insert(id, c).unwrap();
    let _ = render(&mut r, &mut scene);
    assert!(
        dof_passes(&r).is_empty(),
        "no thin lens for an orthographic camera"
    );
}

// ---- Mutant follow-up (16.4): the gather's thresholds and limits, each in a small scene.

/// A surface within half a pixel of focus (a CoC radius of 0.3–0.45 px), behind or in front of
/// it, renders exactly as without DoF: nothing below half a pixel is defocused.
#[test]
fn surfaces_within_half_a_pixel_of_focus_stay_sharp() {
    let Some(mut r) = renderer() else { return };
    let (mut scene, id) = stripes_and_post(FOV, None, DepthOfField::default());
    let sharp = render(&mut r, &mut scene);
    for side in [-1.0f32, 1.0] {
        let dof = (1..600)
            .map(|i| focused(WALL + side * i as f32 * 0.01, 1.4))
            .find(|dof| (0.3..0.45).contains(&(terms(FOV, dof).diameter(WALL).abs() / 2.0)))
            .expect("a focus half a pixel off the wall");
        set_dof(&mut scene, id, dof);
        let image = render(&mut r, &mut scene);
        assert!(!dof_passes(&r).is_empty(), "DoF ran");
        assert_eq!(
            common::differing(&sharp, &image, 0),
            0,
            "focus {} m: the wall is under half a pixel out",
            dof.focus_distance
        );
    }
}

/// A near circle wider than a 16 px tile (the post 1 m away, focused at 10 m, `max_coc` 0.1: a
/// radius of about 32 px) reaches a pixel 20 px past the post, in a tile with no near surface.
#[test]
fn near_circles_cross_tiles() {
    let Some(mut r) = renderer() else { return };
    let fov = 10.0;
    let dof = DepthOfField {
        max_coc: 0.1,
        ..focused(WALL, 1.4)
    };
    let radius = -terms(fov, &dof).diameter(1.0) / 2.0;
    assert!(radius > 30.0, "a circle wider than a tile: {radius}");
    let (mut scene, id) = stripes_and_post(fov, Some((-0.1, 1.0, 0.02)), DepthOfField::default());
    let sharp = render(&mut r, &mut scene);
    let (left, _) = post_columns(&sharp);
    assert!(left >= 24, "room left of the post: {left}");
    set_dof(&mut scene, id, dof);
    let blurred = render(&mut r, &mut scene);
    let y = SIZE.1 / 2;
    let (before, after) = (
        red_excess(&sharp, left - 20, y),
        red_excess(&blurred, left - 20, y),
    );
    assert!(
        after > before + 0.03,
        "20 px past the post: red excess {before} → {after}"
    );
}

/// A red panel at 3 m in front of a blue background at 100 m, at the camera `fov` with `dof`.
fn panel_scene(fov: f32, dof: DepthOfField) -> (Scene, EntityId) {
    let mut scene = Scene::new();
    let red = scene.material("red", unlit([0.8, 0.05, 0.03, 1.0]));
    let blue = scene.material("blue", unlit([0.03, 0.05, 0.8, 1.0]));
    let one = Quat::IDENTITY;
    let back = Vec3::new(0.0, 0.0, -100.0);
    scene.mesh("cube", blue, back, one, Vec3::new(80.0, 80.0, 0.1));
    let panel = Vec3::new(-1.0, 0.0, -3.0);
    scene.mesh("cube", red, panel, one, Vec3::new(2.0, 4.0, 0.05));
    let id = scene.camera(Vec3::ZERO, Vec3::new(0.0, 0.0, -1.0), camera_fov(fov, dof));
    (scene, id)
}

/// Both behind the focus (2 m): the panel at 3 m has a 9 px circle, the background at 100 m a
/// 26 px one. Inside the panel's edge the background shows as much as the panel's own circle
/// uncovers: 3.5 px in, a 9 px disc's edge fraction is 0.26 (its wider circle's weight alone would
/// give about 0.04); 12 px in, past the panel's circle, it doesn't show.
#[test]
fn far_background_spreads_only_within_the_nearer_circle() {
    let Some(mut r) = renderer() else { return };
    let fov = 10.0;
    let dof = DepthOfField {
        max_coc: 0.1,
        ..focused(POST, 1.4)
    };
    let t = terms(fov, &dof);
    let (panel, back) = (t.diameter(3.0) / 2.0, t.diameter(100.0) / 2.0);
    assert!(
        (8.0..10.0).contains(&panel) && back > 24.0,
        "{panel} {back}"
    );
    let (mut scene, id) = panel_scene(fov, DepthOfField::default());
    let sharp = render(&mut r, &mut scene);
    set_dof(&mut scene, id, dof);
    let blurred = render(&mut r, &mut scene);
    let y = SIZE.1 / 2;
    let blue = |image: &Image, x: u32| srgb_decode(common::pixel(image, x, y)[2]);
    let edge = (0..SIZE.0)
        .rev()
        .find(|&x| {
            let p = common::pixel(&sharp, x, y);
            p[0] > p[2]
        })
        .expect("the panel is on the left");
    assert!((40..SIZE.0 - 40).contains(&edge), "{edge}");
    let (a, b) = (blue(&sharp, edge - 20), blue(&sharp, edge + 20));
    let share = |x: u32| (blue(&blurred, x) - a) / (b - a);
    let inside = share(edge - 3);
    assert!(
        (0.12..=0.45).contains(&inside),
        "3.5 px inside the panel the background's share is {inside}, a 9 px disc gives 0.26"
    );
    let deep = share(edge - 12);
    assert!(
        deep <= 0.03,
        "12 px inside, past the panel's circle: {deep}"
    );
}

/// A near circle of 1.5–3.5 px radius (the post 3.3 m away, focused at 10 m) is gathered: the
/// post spreads a pixel past its edge.
#[test]
fn small_near_circles_are_gathered() {
    let Some(mut r) = renderer() else { return };
    let dof = focused(WALL, 1.4);
    let radius = -terms(FOV, &dof).diameter(3.3) / 2.0;
    assert!((1.5..3.5).contains(&radius), "{radius}");
    let (mut scene, id) = stripes_and_post(FOV, Some((-0.1, 3.3, 0.08)), DepthOfField::default());
    let sharp = render(&mut r, &mut scene);
    let (left, _) = post_columns(&sharp);
    set_dof(&mut scene, id, dof);
    let blurred = render(&mut r, &mut scene);
    let y = SIZE.1 / 2;
    let (before, after) = (
        red_excess(&sharp, left - 1, y),
        red_excess(&blurred, left - 1, y),
    );
    assert!(
        after > before + 0.02,
        "a pixel past the post: red excess {before} → {after}"
    );
}

/// A near circle that can't reach a tile leaves that tile's gather alone: a 10 px circle (a
/// 5 cm post 1.11 m away, `max_coc` 0.1 so the dilation looks 2 tiles out) two tiles left of a
/// small post's tile (a 1.75 px circle at 4.17 m) changes none of the pixels from that tile on.
#[test]
fn near_circles_dont_widen_gathers_they_cannot_reach() {
    let Some(mut r) = renderer() else { return };
    let dof = DepthOfField {
        max_coc: 0.1,
        ..focused(WALL, 1.4)
    };
    let t = terms(FOV, &dof);
    let (big, small) = (-t.diameter(1.11) / 2.0, -t.diameter(4.17) / 2.0);
    assert!(
        (8.0..14.0).contains(&big) && (1.0..2.5).contains(&small),
        "{big} {small}"
    );
    let small_post = (-0.1, 4.17, 0.08);
    let alone = {
        let (mut scene, _) = stripes_and_posts(FOV, &[small_post], dof);
        render(&mut r, &mut scene)
    };
    let (mut scene, id) = stripes_and_posts(FOV, &[small_post, (-0.1467, 1.11, 0.05)], dof);
    let both = render(&mut r, &mut scene);
    set_dof(&mut scene, id, DepthOfField::default());
    let sharp = render(&mut r, &mut scene);
    // From the sharp frame: the big post's right edge in tile 6 (pixels 96–111, short of its
    // last half texel), the small post's left edge in tile 8 or later.
    let y = SIZE.1 / 2;
    let red = |x: u32| {
        let p = common::pixel(&sharp, x, y);
        p[0] > 120 && p[1] < 80
    };
    let big_right = (1..SIZE.0)
        .find(|&x| red(x - 1) && !red(x))
        .expect("the big post")
        - 1;
    let small_left = (big_right + 1..SIZE.0)
        .find(|&x| red(x))
        .expect("the small post");
    assert!((96..=109).contains(&big_right), "{big_right}");
    assert!(small_left >= 130, "{small_left}");
    for yy in 0..SIZE.1 {
        for x in 128..SIZE.0 {
            assert_eq!(
                common::pixel(&alone, x, yy),
                common::pixel(&both, x, yy),
                "({x}, {yy}): a circle two tiles away changed the gather"
            );
        }
    }
}

/// The `coc` view (M16 16.7a) shows the signed circle of confusion: focused between the post and
/// the wall, the post (near) is orange and the wall (far) blue; focused on the wall, the wall is
/// black. It needs no `enabled` (the view is for choosing the focus), runs only the CoC pass, and
/// isn't resolved or tonemapped.
#[test]
fn coc_view_shows_near_and_far_in_two_colours() {
    let Some(mut r) = renderer() else { return };
    let (mut scene, id) = post_and_wall(DepthOfField::default());
    let (left, right) = post_columns(&render(&mut r, &mut scene));
    let post = ((left + right) / 2, SIZE.1 / 2);
    let wall = (SIZE.0 - 20, SIZE.1 / 2);
    let mut view = |scene: &mut Scene, dof| {
        set_dof(scene, id, dof);
        scene.render_mode(&mut r, SIZE.0, SIZE.1, concordia_render::ViewMode::coc)
    };
    let between = DepthOfField {
        enabled: false,
        ..focused(4.0, 1.4)
    };
    let image = view(&mut scene, between);
    let [pr, _, pb, _] = common::pixel(&image, post.0, post.1);
    let [wr, _, wb, _] = common::pixel(&image, wall.0, wall.1);
    assert!(pr > 64 && pr > pb, "the near post is orange: {pr} {pb}");
    assert!(wb > 64 && wb > wr, "the far wall is blue: {wr} {wb}");
    let on_wall = view(&mut scene, focused(WALL, 1.4));
    let w = common::pixel(&on_wall, wall.0, wall.1);
    assert!(w[..3].iter().all(|&c| c < 8), "the wall is in focus: {w:?}");
    assert!(
        dof_passes(&r).iter().all(|p| p == "post.dof_coc"),
        "only the CoC pass runs: {:?}",
        r.stats().passes
    );
    assert!(!dof_passes(&r).is_empty(), "{:?}", r.stats().passes);
}

/// The `coc` view's colour is the hue times the circle's share of the largest circle (twice
/// `max_radius`): at the wall (far) and the post (near), each channel reads back as the CPU
/// reference's diameter over that limit.
#[test]
fn coc_view_colour_is_the_share_of_the_largest_circle() {
    let Some(mut r) = renderer() else { return };
    let (mut scene, id) = post_and_wall(DepthOfField::default());
    let (left, right) = post_columns(&render(&mut r, &mut scene));
    let dof = DepthOfField {
        enabled: false,
        ..focused(4.0, 1.4)
    };
    set_dof(&mut scene, id, dof);
    let image = scene.render_mode(&mut r, SIZE.0, SIZE.1, concordia_render::ViewMode::coc);
    let t = terms(FOV, &dof);
    let share = |z: f32| t.diameter(z).abs() / (2.0 * t.max_radius);
    let check = |(x, y): (u32, u32), hue: [f32; 3], z: f32| {
        let s = share(z);
        assert!(
            s > 0.1 && s < 0.5,
            "a share that halving the limit would change: {s}"
        );
        let p = common::pixel(&image, x, y);
        for (i, h) in hue.iter().enumerate() {
            let (got, want) = (srgb_decode(p[i]), h * s);
            assert!(
                (got - want).abs() < 0.01 + 0.03 * want,
                "({x}, {y}) channel {i}: {got} want {want} ({p:?})"
            );
        }
    };
    check((SIZE.0 - 20, SIZE.1 / 2), [0.1, 0.4, 1.0], WALL);
    check(((left + right) / 2, SIZE.1 / 2), [1.0, 0.45, 0.05], POST);
}

/// With temporal on, the `coc` view still shows this frame's raw circle (no resolve runs).
#[test]
fn coc_view_is_not_resolved() {
    let Some(mut r) = renderer() else { return };
    r.set_temporal(own());
    let (mut scene, id) = post_and_wall(focused(4.0, 1.4));
    let _ = id;
    scene.render_mode(&mut r, SIZE.0, SIZE.1, concordia_render::ViewMode::coc);
    let passes = r.stats().passes;
    assert!(
        !passes.iter().any(|p| p.starts_with("temporal")),
        "{passes:?}"
    );
    assert!(passes.iter().any(|p| p == "post.dof_coc"), "{passes:?}");
}

/// Without min depth resolves (lavapipe), MSAA's sampled depth resolves with sample zero: depth of
/// field still blurs instead of failing the frame.
#[test]
fn dof_with_msaa_works_without_min_depth_resolves() {
    let mask = concordia_rhi::CapsMask {
        depth_resolve_min: true,
        ..Default::default()
    };
    let Some(mut r) = common::renderer_masked(&mask) else {
        return;
    };
    let (mut scene, id) = post_and_wall(DepthOfField::default());
    set_msaa(&mut scene, id, Msaa::X4);
    let sharp = render(&mut r, &mut scene);
    let (left, _) = post_columns(&sharp);
    set_dof(&mut scene, id, focused(WALL, 1.4));
    let blurred = render(&mut r, &mut scene);
    assert!(
        spreads(&sharp, &blurred, left),
        "the post blurs past its edge"
    );
}
