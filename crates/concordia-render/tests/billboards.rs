//! Billboards and 3D text on the GPU (M21 21.19, ADR-0444): each facing mode draws the quad the
//! CPU placement (`concordia_render_types::sprite`) and the path tracer see, the depth test hides
//! or shows them behind nearer geometry, blended sprites sort with each other, and `TextRender`
//! draws the coverage of the UI's own text layout.

mod common;

use std::sync::Arc;

use common::{Scene, pixel, renderer, screenshot};
use concordia_assets::AlphaMode;
use concordia_core::math::{Mat4, Quat, Vec3, Vec4};
use concordia_render::{
    Billboard, Camera, Facing, HorizontalAlign, Image, Msaa, Projection, TextRender, Tonemap,
};
use concordia_render_types::sprite::{Placement, SpriteView, TextLayout, sprite_matrix};

const STEP: &str = "21.19";
const W: u32 = 96;
const H: u32 = 96;
const EYE: Vec3 = Vec3::new(2.0, 4.0, 3.0);
const TARGET: Vec3 = Vec3::new(0.0, 0.3, 0.0);
const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
/// The facing tests' quad (about 42 × 29 pixels from `EYE`).
const SIZE: [f32; 2] = [2.0, 1.4];

fn perspective() -> Camera {
    Camera {
        projection: Projection::Perspective {
            fov_y: 0.8,
            near: 0.1,
            far: 100.0,
        },
        msaa: Msaa::Off,
        tonemap: Tonemap::Linear,
        exposure_ev100: (1.0f32 / 1.2).log2(),
        clear: [0.0, 0.0, 0.0, 1.0],
        ..Camera::reference()
    }
}

fn orthographic(height: f32) -> Camera {
    Camera {
        projection: Projection::Orthographic {
            height,
            near: 0.1,
            far: 100.0,
        },
        ..perspective()
    }
}

/// An unlit, opaque red billboard of `SIZE` on an entity turned about Y.
fn red_billboard(facing: Facing) -> Billboard {
    Billboard {
        size: SIZE,
        facing,
        tint: RED,
        alpha_mode: AlphaMode::Opaque,
        ..Billboard::default()
    }
}

const OWN: f32 = 0.9;

fn facing_scene(facing: Facing) -> Scene {
    let mut s = Scene::new();
    let id = s.entity(TARGET, Quat::from_rotation_y(OWN), Vec3::ONE);
    s.world.insert(id, red_billboard(facing)).unwrap();
    s.camera(EYE, TARGET, perspective());
    s
}

/// Whether `p` shows the red billboard.
fn is_red(p: [u8; 4]) -> bool {
    p[0] > 128 && p[1] < 64 && p[2] < 64
}

/// The CPU oracle: for each pixel, `Some(inside)` where its centre is more than a pixel from the
/// quad's edges, else `None` (rasterization rules may go either way there).
fn oracle(facing: Facing) -> Vec<Option<bool>> {
    let camera_world = Mat4::from_rotation_translation(common::look_rotation(EYE, TARGET), EYE);
    let view = SpriteView {
        camera: camera_world,
        perspective: true,
    };
    let entity = Mat4::from_rotation_translation(Quat::from_rotation_y(OWN), TARGET);
    let placement = Placement {
        facing,
        fixed_size: false,
        pivot: [0.5, 0.5],
        offset: [0.0, 0.0],
    };
    let quad = sprite_matrix(&entity, SIZE, &placement, &view);
    let projection = perspective()
        .projection
        .matrix(W as f32 / H as f32)
        .unwrap();
    let clip = projection * concordia_render_types::view_matrix(&camera_world) * quad;
    let corners: Vec<[f32; 2]> = [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]]
        .iter()
        .map(|[x, y]| {
            let c = clip * Vec4::new(*x, *y, 0.0, 1.0);
            let ndc = c.truncate() / c.w;
            [
                (ndc.x + 1.0) * 0.5 * W as f32,
                (1.0 - ndc.y) * 0.5 * H as f32,
            ]
        })
        .collect();
    let mut out = Vec::new();
    for y in 0..H {
        for x in 0..W {
            let p = [x as f32 + 0.5, y as f32 + 0.5];
            out.push(classify(&corners, p));
        }
    }
    out
}

/// Inside / outside a convex polygon by its signed edge distances, `None` within a pixel.
fn classify(corners: &[[f32; 2]], p: [f32; 2]) -> Option<bool> {
    let n = corners.len();
    let area: f32 = (0..n)
        .map(|i| {
            let (a, b) = (corners[i], corners[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum();
    let sign = area.signum();
    let mut nearest = f32::MAX;
    let mut inside = true;
    for i in 0..n {
        let (a, b) = (corners[i], corners[(i + 1) % n]);
        let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
        let d = sign * (ex * (p[1] - a[1]) - ey * (p[0] - a[0])) / (ex * ex + ey * ey).sqrt();
        inside &= d > 0.0;
        nearest = nearest.min(d.abs());
    }
    (nearest > 1.0).then_some(inside)
}

/// Pixels whose coverage disagrees with the oracle's certain ones, and the oracle's inside count.
fn disagreements(image: &Image, oracle: &[Option<bool>]) -> (usize, usize) {
    let mut wrong = 0;
    let mut inside = 0;
    for y in 0..H {
        for x in 0..W {
            let Some(want) = oracle[(y * W + x) as usize] else {
                continue;
            };
            inside += usize::from(want);
            wrong += usize::from(is_red(pixel(image, x, y)) != want);
        }
    }
    (wrong, inside)
}

fn traced(s: &mut Scene, backend: &concordia_pathtrace::Backend) -> Image {
    let view = concordia_pathtrace::View::Camera(None);
    let scene = concordia_pathtrace::scene_from_world(&s.world, &mut s.assets, &view).unwrap();
    let settings = concordia_pathtrace::Settings {
        width: W,
        height: H,
        spp: 16,
        seed: 3,
        max_bounces: 1,
        threads: None,
        firefly_cap: None,
        light: concordia_pathtrace::LightPaths::All,
    };
    let hdr = concordia_pathtrace::render(&scene, &settings, backend).unwrap();
    Image {
        width: W,
        height: H,
        rgba: hdr.to_rgba8(Tonemap::Linear),
    }
}

#[test]
fn each_facing_mode_matches_the_cpu_oracle_and_the_path_tracer() {
    let Some(mut r) = renderer() else { return };
    let modes = [
        ("camera", Facing::Camera),
        ("axis_y", Facing::AxisY),
        ("fixed", Facing::Fixed),
    ];
    let oracles: Vec<_> = modes.iter().map(|(_, f)| oracle(*f)).collect();
    // The modes really differ here, so each check sees its own quad.
    for i in 0..modes.len() {
        for j in i + 1..modes.len() {
            let differ = oracles[i]
                .iter()
                .zip(&oracles[j])
                .filter(|(a, b)| matches!((a, b), (Some(x), Some(y)) if x != y))
                .count();
            assert!(differ > 40, "{} and {} draw alike", modes[i].0, modes[j].0);
        }
    }
    let device = common::device().expect("checked above");
    let compiler = concordia_testkit::shaders::shader_compiler();
    let gpu_tracer = concordia_pathtrace::Backend::auto(Some((device, Arc::new(compiler))));
    for ((name, facing), oracle) in modes.iter().zip(&oracles) {
        let image = facing_scene(*facing).render(&mut r, W, H);
        screenshot(STEP, &format!("billboard_{name}"), &image);
        let (wrong, inside) = disagreements(&image, oracle);
        assert!(inside > 300, "{name}: the quad covers {inside} pixels");
        assert!(
            wrong <= 2,
            "{name}: GPU disagrees with the oracle on {wrong} pixels"
        );
        for (tracer, backend) in [
            ("cpu", concordia_pathtrace::Backend::Cpu),
            ("gpu", gpu_tracer.clone()),
        ] {
            let traced = traced(&mut facing_scene(*facing), &backend);
            screenshot(STEP, &format!("billboard_{name}_{tracer}_tracer"), &traced);
            let (wrong, _) = disagreements(&traced, oracle);
            assert!(
                wrong <= 2,
                "{name}: the {tracer} tracer disagrees with the oracle on {wrong} pixels"
            );
        }
    }
}

/// A blended red billboard behind an opaque blue cube, depth-tested or not.
fn occluded(depth_test: bool) -> Scene {
    let mut s = Scene::new();
    let blue = s.material("blue", common::unlit([0.0, 0.0, 1.0, 1.0]));
    s.mesh(
        "cube",
        blue,
        Vec3::new(0.0, 0.0, 1.0),
        Quat::IDENTITY,
        Vec3::splat(0.5),
    );
    let id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    let billboard = Billboard {
        size: [2.0, 2.0],
        tint: RED,
        depth_test,
        ..Billboard::default()
    };
    s.world.insert(id, billboard).unwrap();
    s.camera(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, orthographic(3.0));
    s
}

#[test]
fn depth_test_hides_billboards_behind_geometry_unless_turned_off() {
    let Some(mut r) = renderer() else { return };
    let on = occluded(true).render(&mut r, W, H);
    let off = occluded(false).render(&mut r, W, H);
    screenshot(STEP, "depth_test_on", &on);
    screenshot(STEP, "depth_test_off", &off);
    let centre = |i: &Image| pixel(i, W / 2, H / 2);
    let edge = |i: &Image| pixel(i, W / 4, H / 2);
    assert!(
        centre(&on)[2] > 200 && centre(&on)[0] < 40,
        "{:?}",
        centre(&on)
    );
    assert!(
        is_red(centre(&off)),
        "drawn over the cube: {:?}",
        centre(&off)
    );
    assert!(
        is_red(edge(&on)) && is_red(edge(&off)),
        "beside the cube both show it"
    );
}

/// Two half-transparent billboards: red behind, green in front, overlapping in the middle.
fn crossing(red_first: bool) -> Scene {
    let mut s = Scene::new();
    let add = |s: &mut Scene, z: f32, x: f32, tint: [f32; 4]| {
        let id = s.entity(Vec3::new(x, 0.0, z), Quat::IDENTITY, Vec3::ONE);
        let billboard = Billboard {
            size: [1.5, 1.5],
            tint,
            ..Billboard::default()
        };
        s.world.insert(id, billboard).unwrap();
    };
    let red = |s: &mut Scene| add(s, 0.0, -0.4, [1.0, 0.0, 0.0, 0.5]);
    match red_first {
        true => {
            red(&mut s);
            add(&mut s, 1.0, 0.4, [0.0, 1.0, 0.0, 0.5]);
        }
        false => {
            add(&mut s, 1.0, 0.4, [0.0, 1.0, 0.0, 0.5]);
            red(&mut s);
        }
    }
    s.camera(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, orthographic(3.0));
    s
}

#[test]
fn blended_billboards_sort_back_to_front() {
    let Some(mut r) = renderer() else { return };
    for red_first in [true, false] {
        let image = crossing(red_first).render(&mut r, W, H);
        screenshot(STEP, &format!("sorted_{red_first}"), &image);
        // Green over red: green (0.5) beats red (0.25); the wrong order gives the reverse.
        let p = pixel(&image, W / 2, H / 2);
        assert!(
            p[1] > p[0] + 30,
            "spawned red first: {red_first}: the overlap is {p:?}"
        );
    }
}

fn srgb8(c: f32) -> f32 {
    let c = c.clamp(0.0, 1.0);
    let e = match c <= 0.003_130_8 {
        true => 12.92 * c,
        false => 1.055 * c.powf(1.0 / 2.4) - 0.055,
    };
    e * 255.0
}

/// Bilinear alpha of an RGBA8 page at `uv`, rows from the top.
fn coverage(page: &concordia_assets::TextureData, [u, v]: [f32; 2]) -> f32 {
    let (w, h) = (page.width as i32, page.height as i32);
    let texels = &page.mips[0];
    let at = |x: i32, y: i32| {
        let (x, y) = (x.clamp(0, w - 1), y.clamp(0, h - 1));
        f32::from(texels[((y * w + x) * 4 + 3) as usize]) / 255.0
    };
    let (x, y) = (u * w as f32 - 0.5, v * h as f32 - 0.5);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let (x0, y0) = (x0 as i32, y0 as i32);
    let top = at(x0, y0) * (1.0 - fx) + at(x0 + 1, y0) * fx;
    let bottom = at(x0, y0 + 1) * (1.0 - fx) + at(x0 + 1, y0 + 1) * fx;
    top * (1.0 - fy) + bottom * fy
}

#[test]
fn text_render_draws_the_ui_layouts_coverage() {
    let Some(mut r) = renderer() else { return };
    const TW: u32 = 192;
    const TH: u32 = 64;
    // 32 px per em at 0.32 units: one text pixel per screen pixel.
    let (resolution, size, text) = (32.0, 0.32, "Concordia 21");
    let k = size / resolution;
    r.set_text_layout(Arc::new(concordia_ui::WorldText::new()));
    let mut s = Scene::new();
    let id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    let label = TextRender {
        text: text.into(),
        size,
        resolution,
        align: HorizontalAlign::Center,
        facing: Facing::Fixed,
        ..TextRender::default()
    };
    s.world.insert(id, label).unwrap();
    s.camera(
        Vec3::new(0.0, 0.0, 10.0),
        Vec3::ZERO,
        orthographic(TH as f32 * k),
    );
    let image = s.render(&mut r, TW, TH);
    screenshot(STEP, "text_render", &image);

    // The oracle: the same layout from the UI, its glyphs' coverage at each pixel centre.
    let glyphs = concordia_ui::WorldText::new()
        .layout(text, resolution, HorizontalAlign::Center, 0.0)
        .unwrap();
    assert!(glyphs.glyphs.len() >= 10, "{} glyphs", glyphs.glyphs.len());
    let (ax, ay) = (glyphs.width / 2.0, glyphs.height / 2.0);
    let (mut want_ink, mut got_ink, mut diff) = (0.0, 0.0, 0.0);
    for y in 0..TH {
        for x in 0..TW {
            let wx = (x as f32 + 0.5 - TW as f32 / 2.0) * k;
            let wy = -(y as f32 + 0.5 - TH as f32 / 2.0) * k;
            let (tx, ty) = (wx / k + ax, ay - wy / k);
            let c = glyphs
                .glyphs
                .iter()
                .find(|g| {
                    let [gx, gy, gw, gh] = g.rect;
                    tx >= gx && tx < gx + gw && ty >= gy && ty < gy + gh
                })
                .map_or(0.0, |g| {
                    let [gx, gy, gw, gh] = g.rect;
                    let [u0, v0, u1, v1] = g.uv;
                    let (fu, fv) = ((tx - gx) / gw, (ty - gy) / gh);
                    let page = glyphs.pages.iter().find(|p| p.page == g.page).unwrap();
                    coverage(&page.texture, [u0 + (u1 - u0) * fu, v0 + (v1 - v0) * fv])
                });
            let want = srgb8(c);
            let got = f32::from(pixel(&image, x, y)[0]);
            want_ink += want;
            got_ink += got;
            diff += (want - got).abs();
        }
    }
    let pixels = (TW * TH) as f32;
    eprintln!(
        "ink: want {want_ink}, got {got_ink}; mean difference {}",
        diff / pixels
    );
    assert!(want_ink > 255.0 * 200.0, "the oracle has ink: {want_ink}");
    assert!(
        (got_ink - want_ink).abs() < 0.05 * want_ink,
        "ink {got_ink} vs the layout's {want_ink}"
    );
    assert!(diff / pixels < 4.0, "mean difference {}", diff / pixels);
}

#[test]
fn text_without_a_layout_draws_nothing() {
    let Some(mut r) = renderer() else { return };
    let mut s = Scene::new();
    let id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    let label = TextRender {
        text: "hidden".into(),
        size: 1.0,
        ..TextRender::default()
    };
    s.world.insert(id, label).unwrap();
    s.camera(Vec3::new(0.0, 0.0, 10.0), Vec3::ZERO, orthographic(3.0));
    let image = s.render(&mut r, W, H);
    assert!(image.rgba.chunks(4).all(|p| p[0] < 8), "nothing drawn");
}
