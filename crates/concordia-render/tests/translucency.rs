//! The sorted translucent forward pass (M9 9.8a1): blended surfaces drawn back to front over the
//! opaque scene with the material program, lit by the sun (CSM or VSM) and the clustered lights,
//! against the path tracer's glass panel (direct light only); VSM pages are marked where
//! translucent surfaces stand, not only behind them.

mod common;

use std::f32::consts::FRAC_PI_2;

use common::{Scene, device, flip, renderer};
use concordia_assets::{AlphaMode, Material, Slab};
use concordia_core::math::{Quat, Vec3};
use concordia_render::vsm::ShadowTechnique;
use concordia_render::{Camera, DirectionalLight, Image, Msaa, Projection, Renderer, Tonemap};
use concordia_shaders::{SlangToolchain, SlangcCompiler};
use concordia_testkit::golden::{Golden, RgbaImage};

const SIZE: u32 = 128;

/// A slab of `color` and `alpha` (blended when below 1).
fn slab(color: [f32; 3], alpha: f32, roughness: f32) -> Material {
    let mut m = Material::from_slab(Slab {
        base_color: [color[0], color[1], color[2], alpha],
        roughness,
        ..Slab::default()
    });
    if alpha < 1.0 {
        m.alpha_mode = AlphaMode::Blend;
    }
    m
}

/// Facing +Z (the plane mesh faces +Y).
fn facing_z() -> Quat {
    Quat::from_rotation_x(FRAC_PI_2)
}

/// A camera with exposure 1 (pixels are radiance before tone mapping).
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
        ..Camera::default()
    }
}

/// A sun travelling along `travel`, casting shadows.
fn sun(s: &mut Scene, travel: Vec3, lux: f32) {
    let rotation = Quat::from_rotation_arc(Vec3::NEG_Z, travel.normalize());
    let id = s.entity(Vec3::ZERO, rotation, Vec3::ONE);
    s.world
        .insert(
            id,
            DirectionalLight {
                illuminance_lux: lux,
                shadows: Some(Default::default()),
                ..Default::default()
            },
        )
        .unwrap();
}

fn with_shadows(technique: ShadowTechnique) -> Option<Renderer> {
    let mut r = renderer()?;
    r.set_shadows(technique);
    Some(r)
}

/// Three double-sided blended panels (red, green, blue, nearest first from +Z) under a sun,
/// spawned in `order`, seen from `side` (+1: from +Z).
fn three_panels(order: [usize; 3], side: f32) -> Scene {
    let mut s = Scene::new();
    let colors = [[0.9, 0.1, 0.1], [0.1, 0.9, 0.1], [0.1, 0.1, 0.9]];
    for i in order {
        let mut m = slab(colors[i], 0.6, 0.6);
        m.double_sided = true;
        let m = s.material(&format!("panel{i}"), m);
        let z = 0.6 - 0.6 * i as f32;
        s.mesh(
            "plane",
            m,
            Vec3::new(0.0, 1.0, z),
            facing_z(),
            Vec3::splat(1.5),
        );
    }
    sun(&mut s, Vec3::new(0.0, -1.0, -0.6 * side), 3.0);
    s.camera(
        Vec3::new(0.0, 1.0, 5.0 * side),
        Vec3::new(0.0, 1.0, 0.0),
        camera(Msaa::Off),
    );
    s
}

fn mean_rgb(image: &Image, (x0, y0, x1, y1): (u32, u32, u32, u32)) -> [f32; 3] {
    let mut sum = [0.0f32; 3];
    for y in y0..y1 {
        for x in x0..x1 {
            let p = common::pixel(image, x, y);
            (0..3).for_each(|c| sum[c] += f32::from(p[c]));
        }
    }
    sum.map(|v| v / ((x1 - x0) * (y1 - y0)) as f32)
}

/// Blended surfaces are drawn back to front whatever their spawn order, under CSM and VSM, so the
/// nearest panel's color dominates; from the other side the order (and the dominant color) flips.
#[test]
fn translucent_surfaces_sort_back_to_front() {
    for technique in [ShadowTechnique::csm, ShadowTechnique::vsm] {
        let Some(mut r) = with_shadows(technique) else {
            return;
        };
        let centre = (SIZE / 2 - 8, SIZE / 2 - 8, SIZE / 2 + 8, SIZE / 2 + 8);
        for side in [1.0, -1.0] {
            let first = three_panels([0, 1, 2], side).render(&mut r, SIZE, SIZE);
            for order in [[2, 1, 0], [1, 2, 0], [0, 2, 1]] {
                let again = three_panels(order, side).render(&mut r, SIZE, SIZE);
                assert_eq!(
                    first.rgba, again.rgba,
                    "{technique:?}, side {side}: spawn order {order:?} changes the image"
                );
            }
            let [red, _, blue] = mean_rgb(&first, centre);
            match side > 0.0 {
                true => assert!(
                    red > 1.5 * blue,
                    "{technique:?}: red in front: {red} {blue}"
                ),
                false => assert!(
                    blue > 1.5 * red,
                    "{technique:?}: blue in front: {red} {blue}"
                ),
            }
        }
    }
}

/// A glass panel in front of a wall and a floor, lit by a low sun from the side (the panel's
/// shadow falls out of view, since the renderer's shadow maps hold opaque casters only).
fn glass_scene(panel: bool) -> Scene {
    let mut s = Scene::new();
    let wall = s.material("wall", slab([0.25, 0.22, 0.2], 1.0, 0.8));
    let floor = s.material("floor", slab([0.35, 0.4, 0.3], 1.0, 0.7));
    s.mesh(
        "plane",
        wall,
        Vec3::new(0.0, 2.5, -1.5),
        facing_z(),
        Vec3::new(8.0, 1.0, 5.0),
    );
    s.mesh(
        "plane",
        floor,
        Vec3::ZERO,
        Quat::IDENTITY,
        Vec3::new(8.0, 1.0, 8.0),
    );
    if panel {
        let glass = s.material("glass", slab([0.85, 0.92, 1.0], 0.35, 0.25));
        s.mesh(
            "plane",
            glass,
            Vec3::new(0.0, 1.2, 0.5),
            facing_z(),
            Vec3::new(1.2, 1.0, 1.2),
        );
    }
    sun(&mut s, Vec3::new(-3.0, -0.8, -0.7), 3.0);
    s.camera(
        Vec3::new(0.0, 1.2, 4.0),
        Vec3::new(0.0, 1.0, 0.0),
        camera(Msaa::X4),
    );
    s
}

/// The path tracer's image of `s`, direct light only, tone mapped as the renderer does.
fn traced(s: &mut Scene) -> Image {
    let device = device().expect("checked by the caller");
    let compiler = SlangcCompiler::new(SlangToolchain::locate().expect("run `just slang-fetch`"));
    let backend = concordia_pathtrace::Backend::auto(Some((device, &compiler)));
    let view = concordia_pathtrace::View::Camera(None);
    let scene = concordia_pathtrace::scene_from_world(&s.world, &mut s.assets, &view).unwrap();
    let settings = concordia_pathtrace::Settings {
        width: SIZE,
        height: SIZE,
        spp: 512,
        seed: 3,
        max_bounces: 1,
        threads: None,
        firefly_cap: None,
        light: concordia_pathtrace::LightPaths::All,
    };
    let hdr = concordia_pathtrace::render(&scene, &settings, &backend).unwrap();
    Image {
        width: SIZE,
        height: SIZE,
        rgba: hdr.to_rgba8(Tonemap::Linear),
    }
}

/// Writes the traced and rendered images and their FLIP map for review when
/// `CONCORDIA_GOLDEN_KEEP=1`.
fn keep(name: &str, reference: &Image, image: &Image) {
    if std::env::var("CONCORDIA_GOLDEN_KEEP").as_deref() != Ok("1") {
        return;
    }
    let rgba = |i: &Image| RgbaImage::new(i.width, i.height, i.rgba.clone()).unwrap();
    let at = Golden::from_env()
        .write_comparison("translucency", name, &rgba(reference), &rgba(image))
        .unwrap();
    eprintln!("review: {at}");
}

/// The renderer's glass panel matches the path tracer's (direct light only), under CSM and VSM:
/// the panel adds no more FLIP than the scene without it has, and the panel's pixels agree in
/// brightness per channel.
#[test]
fn translucent_pass_matches_path_traced_glass_panel() {
    if device().is_none() {
        return;
    }
    let reference = traced(&mut glass_scene(true));
    let bare_reference = traced(&mut glass_scene(false));
    let panel = (52, 40, 76, 64);
    for technique in [ShadowTechnique::csm, ShadowTechnique::vsm] {
        let Some(mut r) = with_shadows(technique) else {
            return;
        };
        let image = glass_scene(true).render(&mut r, SIZE, SIZE);
        let bare = glass_scene(false).render(&mut r, SIZE, SIZE);
        let (with, without) = (flip(&reference, &image), flip(&bare_reference, &bare));
        let (got, want) = (mean_rgb(&image, panel), mean_rgb(&reference, panel));
        eprintln!(
            "{technique:?}: FLIP with the panel {:.4} (p99 {:.4}), without {:.4}; panel {got:?} vs {want:?}",
            with.mean, with.p99, without.mean
        );
        keep(&format!("glass_panel_{technique:?}"), &reference, &image);
        assert!(
            with.mean <= without.mean + 0.01,
            "{technique:?}: the panel adds FLIP {} over {}",
            with.mean,
            without.mean
        );
        for c in 0..3 {
            assert!(
                (got[c] - want[c]).abs() <= 0.03 * want[c] + 1.0,
                "{technique:?}: the panel's pixels {got:?}, traced {want:?}"
            );
        }
    }
}

/// A blended panel in front of nothing but the sky, half in the shadow of an opaque slab above
/// the view: VSM shades it as CSM does (its pages are marked where it stands, though no opaque
/// surface is drawn behind it).
#[test]
fn translucent_surfaces_receive_vsm_shadows() {
    let scene = || {
        let mut s = Scene::new();
        let glass = s.material("glass", slab([0.9, 0.9, 0.9], 0.5, 0.6));
        let roof = s.material("roof", slab([0.5, 0.5, 0.5], 1.0, 0.8));
        s.mesh(
            "plane",
            glass,
            Vec3::new(0.0, 1.0, 0.0),
            facing_z(),
            Vec3::splat(2.0),
        );
        // Over the panel's left half, out of the camera's view.
        s.mesh(
            "cube",
            roof,
            Vec3::new(-1.0, 6.0, 1.5),
            Quat::IDENTITY,
            Vec3::new(2.0, 0.2, 3.0),
        );
        sun(&mut s, Vec3::new(0.0, -1.0, -0.3), 3.0);
        s.camera(
            Vec3::new(0.0, 1.0, 3.0),
            Vec3::new(0.0, 1.0, 0.0),
            camera(Msaa::Off),
        );
        s
    };
    let shaded = |technique| {
        let mut r = with_shadows(technique)?;
        let image = scene().render(&mut r, SIZE, SIZE);
        let left = mean_rgb(&image, (34, 54, 54, 74));
        let right = mean_rgb(&image, (74, 54, 94, 74));
        Some((left[1], right[1]))
    };
    let Some(csm) = shaded(ShadowTechnique::csm) else {
        return;
    };
    let vsm = shaded(ShadowTechnique::vsm).unwrap();
    eprintln!("left (shadowed) and right (lit): csm {csm:?}, vsm {vsm:?}");
    assert!(csm.0 < 0.6 * csm.1, "CSM shadows the left half: {csm:?}");
    assert!(
        vsm.0 < 0.6 * vsm.1,
        "VSM shadows the left half too: {vsm:?}"
    );
    assert!(
        (vsm.1 - csm.1).abs() <= 0.05 * csm.1 + 1.0,
        "lit halves agree: {vsm:?} vs {csm:?}"
    );
}
