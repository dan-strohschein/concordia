//! SceneColor and SceneDepth (M21 21.15): a translucent material reads the lit opaque scene behind
//! it (a copy made after the opaque draws, only when a visible material reads it) and the opaque
//! depth (the prepass's), as the CPU path tracer's oracle traces them.

mod common;

use common::{Scene, pixel, renderer, screenshot};
use concordia_assets::{AlphaMode, Material, read_material};
use concordia_core::math::{Quat, Vec3};
use concordia_render::{Camera, Image, Msaa, Projection, Renderer, Tonemap};

/// The image is square, so a screen offset of 0.08 is 8 pixels.
const SIZE: u32 = 100;
const EYE: Vec3 = Vec3::new(0.0, 0.0, 5.0);
/// The translucent quad's z (4 m from the camera).
const QUAD_Z: f32 = 1.0;
/// SceneColor's offset: 8 pixels right, 5 up.
const OFFSET: [f32; 2] = [0.08, -0.05];

/// Exposure 1 and a linear tone map, so pixels are the radiance.
fn camera(msaa: Msaa) -> Camera {
    Camera {
        projection: Projection::Perspective {
            fov_y: 0.6,
            near: 0.1,
            far: 100.0,
        },
        msaa,
        exposure_ev100: (1.0f32 / 1.2).log2(),
        tonemap: Tonemap::Linear,
        clear: [0.0, 0.0, 0.0, 1.0],
        ..Camera::reference()
    }
}

/// An unlit material whose graph (`nodes`) gives the colour at node `out`, drawn as `mode`.
fn unlit(nodes: &str, mode: AlphaMode) -> Material {
    read_material(&format!(
        r#"(
    nodes: {{ "surface": Slab((base_color: (1.0, 1.0, 1.0, 1.0))) }},
    root: "surface",
    alpha_mode: {mode:?},
    unlit: true,
    shader: (
        nodes: {{ {nodes} }},
        drives: {{ "surface.base_color": Link("out", "out") }},
    ),
)"#
    ))
    .expect("a material")
}

/// The backdrop: a colour ramp over world x and y.
fn ramp() -> Material {
    unlit(
        r#""p": (op: "input.position"),
           "k": (op: "math.mul", inputs: {"a": Link("p", "out"), "b": Value(Vec3((0.25, 0.25, 0.0)))}),
           "out": (op: "math.add", inputs: {"a": Link("k", "out"), "b": Value(Vec3((0.5, 0.5, 0.3)))}),"#,
        AlphaMode::Opaque,
    )
}

/// What is behind, moved by [`OFFSET`] (refraction).
fn refracting() -> Material {
    unlit(
        &format!(
            r#""out": (op: "scene.color", inputs: {{"offset": Value(Vec2(({:?}, {:?})))}}),"#,
            OFFSET[0], OFFSET[1]
        ),
        AlphaMode::Blend,
    )
}

/// Grey from the gap to the opaque scene behind: 0 where it meets it, 1 two metres in front.
fn fading() -> Material {
    unlit(
        // Three wide, so the colour drive gets alpha 1 (one number would splat into alpha too).
        r#""f": (op: "scene.depth_fade", inputs: {"distance": Value(Float(2.0))}),
           "out": (op: "math.add", inputs: {"a": Link("f", "out"), "b": Value(Vec3((0.0, 0.0, 0.0)))}),"#,
        AlphaMode::Blend,
    )
}

/// The ramp filling the view at z = 0, turned `tilt` about y; `quad` (if any) in front at
/// [`QUAD_Z`], 1.2 m wide.
fn scene(tilt: f32, quad: Option<Material>, msaa: Msaa) -> Scene {
    let mut s = Scene::new();
    let facing = Quat::from_rotation_x(std::f32::consts::FRAC_PI_2);
    let back = s.material("ramp", ramp());
    let turn = Quat::from_rotation_y(tilt) * facing;
    s.mesh("plane", back, Vec3::ZERO, turn, Vec3::splat(8.0));
    if let Some(m) = quad {
        let m = s.material("quad", m);
        s.mesh("plane", m, Vec3::Z * QUAD_Z, facing, Vec3::splat(1.2));
    }
    s.camera(EYE, Vec3::ZERO, camera(msaa));
    s
}

/// The CPU path tracer's image of `s`: its oracle of the scene reads.
fn traced(s: &mut Scene) -> Image {
    use concordia_pathtrace::{Backend, LightPaths, Settings, View, render, scene_from_world_at};
    let scene = scene_from_world_at(
        &s.world,
        &mut s.assets,
        &View::Camera(None),
        Some([SIZE, SIZE]),
    )
    .unwrap();
    assert!(scene.reads_scene(), "the quad's material reads the scene");
    let settings = Settings {
        width: SIZE,
        height: SIZE,
        spp: 16,
        seed: 5,
        max_bounces: 1,
        threads: None,
        firefly_cap: None,
        light: LightPaths::All,
    };
    let hdr = render(&scene, &settings, &Backend::Cpu).unwrap();
    Image {
        width: SIZE,
        height: SIZE,
        rgba: hdr.to_rgba8(Tonemap::Linear),
    }
}

/// The pixels well inside the quad (it spans about 30 to 70 at 1.2 m wide, 4 m away).
fn inside() -> impl Iterator<Item = (u32, u32)> {
    (36..64).flat_map(|y| (36..64).map(move |x| (x, y)))
}

/// The largest channel difference between `a` at `(x, y)` and `b` at `(x + dx, y + dy)` over
/// [`inside`].
fn worst(a: &Image, b: &Image, (dx, dy): (i32, i32)) -> u8 {
    inside()
        .map(|(x, y)| {
            let p = pixel(a, x, y);
            let q = pixel(b, x.saturating_add_signed(dx), y.saturating_add_signed(dy));
            (0..3).map(|c| p[c].abs_diff(q[c])).max().unwrap()
        })
        .max()
        .unwrap()
}

/// The quad shows the backdrop 8 pixels right and 5 up, with and without MSAA, and the path
/// tracer's oracle shows the same.
#[test]
fn scene_color_with_an_offset_matches_the_oracle() {
    let Some(mut r) = renderer() else { return };
    let mut back = scene(0.0, None, Msaa::Off);
    let backdrop = back.render(&mut r, SIZE, SIZE);
    for msaa in [Msaa::Off, Msaa::X4] {
        let mut s = scene(0.0, Some(refracting()), msaa);
        let image = s.render(&mut r, SIZE, SIZE);
        screenshot("21.15", &format!("scene_color_{msaa:?}"), &image);
        let shift = (
            (OFFSET[0] * SIZE as f32) as i32,
            (OFFSET[1] * SIZE as f32) as i32,
        );
        let moved = worst(&image, &backdrop, shift);
        assert!(
            moved <= 2,
            "{msaa:?}: the backdrop moved by the offset: {moved}"
        );
        let unmoved = worst(&image, &backdrop, (0, 0));
        assert!(unmoved > 10, "{msaa:?}: the offset shows: {unmoved}");
        let oracle = traced(&mut s);
        screenshot("21.15", &format!("scene_color_{msaa:?}_traced"), &oracle);
        let off = worst(&image, &oracle, (0, 0));
        assert!(off <= 3, "{msaa:?}: the oracle differs by {off}");
    }
}

/// Depth fade over a tilted backdrop: the quad greys with the gap behind it, as the oracle's
/// first opaque hit gives it.
#[test]
fn depth_fade_matches_the_oracle() {
    let Some(mut r) = renderer() else { return };
    let mut s = scene(0.5, Some(fading()), Msaa::Off);
    let image = s.render(&mut r, SIZE, SIZE);
    screenshot("21.15", "depth_fade", &image);
    let (left, right) = (pixel(&image, 38, 50)[0], pixel(&image, 62, 50)[0]);
    assert!(
        left.abs_diff(right) > 20,
        "the gap varies across the tilted backdrop: {left} vs {right}"
    );
    let oracle = traced(&mut s);
    screenshot("21.15", "depth_fade_traced", &oracle);
    let off = worst(&image, &oracle, (0, 0));
    assert!(off <= 3, "the oracle differs by {off}");
}

/// The passes `r` ran for `s`'s frame.
fn passes(r: &mut Renderer, s: &mut Scene) -> Vec<String> {
    r.set_perf_mode(true);
    let _ = s.render(r, SIZE, SIZE);
    r.set_perf_mode(false);
    r.stats().timed_passes
}

/// The copy is made only when a visible material reads the scene colour: after the opaque part,
/// before the translucent draws. A translucent quad that reads nothing, or a reader out of view,
/// makes none.
#[test]
fn only_frames_with_a_visible_reader_copy_the_scene() {
    let Some(mut r) = renderer() else { return };
    let plain = unlit(
        r#""out": (op: "math.add", inputs: {"a": Value(Vec3((0.2, 0.4, 0.6))), "b": Value(Float(0.0))}),"#,
        AlphaMode::Blend,
    );
    let names = passes(&mut r, &mut scene(0.0, Some(plain), Msaa::Off));
    assert!(names.iter().any(|p| p == "forward"), "{names:?}");
    for copy in ["forward.scene_color", "forward.translucent"] {
        assert!(
            !names.iter().any(|p| p == copy),
            "no reader, no {copy}: {names:?}"
        );
    }
    let mut hidden = scene(0.0, None, Msaa::Off);
    let m = hidden.material("quad", refracting());
    let behind = std::f32::consts::FRAC_PI_2;
    hidden.mesh(
        "plane",
        m,
        Vec3::Z * 50.0,
        Quat::from_rotation_x(behind),
        Vec3::ONE,
    );
    let names = passes(&mut r, &mut hidden);
    assert!(
        !names.iter().any(|p| p == "forward.scene_color"),
        "a reader out of view: {names:?}"
    );
    let names = passes(&mut r, &mut scene(0.0, Some(refracting()), Msaa::Off));
    let at = |n: &str| names.iter().position(|p| p == n);
    let order = [
        at("forward"),
        at("forward.scene_color"),
        at("forward.translucent"),
    ];
    assert!(
        order.iter().all(Option::is_some) && order.windows(2).all(|w| w[0] < w[1]),
        "forward, the copy, then the translucent draws: {names:?}"
    );
}
