//! Sky occlusion (M9 9.8b2): the sky lights Photon's surfaces only where it can reach them, so a
//! room open to the sky through a hole in its roof is lit as the path tracer lights it, not by the
//! unoccluded environment. On both tracing paths: hardware ray queries (tier high, traced
//! reflections) and ray tracing masked (tier medium, the distance field, the environment's
//! reflections).

mod common;

use common::{Scene, device, renderer, renderer_masked};
use concordia_assets::{Material, Slab, TextureData, TextureFormat};
use concordia_core::math::{Quat, Vec3};
use concordia_render::gi::{Gi, GiTechnique, GiTier};
use concordia_render::{Camera, Environment, Image, Msaa, Projection, Renderer, Tonemap};
use concordia_rhi::CapsMask;

const SIZE: u32 = 128;
/// The sky's radiance (nits), uniform.
const SKY: f32 = 10.0;
const ALBEDO: f32 = 0.5;
const WALL: f32 = 0.2;
/// Frames Photon settles for (as the M9 quality gate).
const FRAMES: u32 = 64;

/// A uniform sky of radiance 1 (scaled by the environment's intensity).
fn uniform_sky() -> TextureData {
    let (w, h) = (64u32, 32u32);
    let one = half::f16::from_f32(1.0).to_le_bytes();
    let texel: Vec<u8> = (0..4).flat_map(|_| one).collect();
    TextureData {
        width: w,
        height: h,
        format: TextureFormat::Rgba16Float,
        mips: vec![texel.repeat((w * h) as usize)],
    }
}

/// A camera with exposure 1 (pixels are radiance before tone mapping).
fn camera() -> Camera {
    Camera {
        projection: Projection::Perspective {
            fov_y: 1.0,
            near: 0.05,
            far: 200.0,
        },
        msaa: Msaa::Off,
        exposure_ev100: (1.0f32 / 1.2).log2(),
        tonemap: Tonemap::Linear,
        clear: [0.0, 0.0, 0.0, 1.0],
        ..Camera::reference()
    }
}

/// A 6 × 3 × 6 m grey room whose roof has a 1.5 m square hole in its middle, under a uniform sky
/// (not drawn); the camera stands inside by one wall, looking down across the floor to the far
/// corner, the hole out of view.
fn room() -> Scene {
    let mut s = Scene::new();
    let grey = s.material(
        "grey",
        Material::from_slab(Slab {
            base_color: [ALBEDO, ALBEDO, ALBEDO, 1.0],
            roughness: 1.0,
            ..Slab::default()
        }),
    );
    let half = 3.0;
    let hole = 0.75;
    let span = 2.0 * (half + WALL);
    let block = |s: &mut Scene, at: Vec3, size: Vec3| {
        s.mesh("cube", grey.clone(), at, Quat::IDENTITY, size);
    };
    block(
        &mut s,
        Vec3::new(0.0, -WALL / 2.0, 0.0),
        Vec3::new(span, WALL, span),
    );
    for sign in [-1.0, 1.0] {
        let x = sign * (half + WALL / 2.0);
        block(&mut s, Vec3::new(x, 1.5, 0.0), Vec3::new(WALL, 3.0, span));
        block(&mut s, Vec3::new(0.0, 1.5, x), Vec3::new(span, 3.0, WALL));
        // The roof round the hole: two long slabs, two short ones between them.
        let long = (half + WALL) - hole;
        let mid = sign * (hole + long / 2.0);
        let y = 3.0 + WALL / 2.0;
        block(&mut s, Vec3::new(mid, y, 0.0), Vec3::new(long, WALL, span));
        block(
            &mut s,
            Vec3::new(0.0, y, mid),
            Vec3::new(2.0 * hole, WALL, long),
        );
    }
    let id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    let map = s.assets.insert_texture("sky", uniform_sky());
    s.world
        .insert(
            id,
            Environment {
                map,
                intensity: SKY,
                skybox: false,
                material: None,
                background: None,
                ambient: Default::default(),
            },
        )
        .unwrap();
    s.camera(
        Vec3::new(-2.6, 1.6, 2.6),
        Vec3::new(1.5, 0.4, -1.5),
        camera(),
    );
    s
}

fn decode(c: u8) -> f32 {
    let v = f32::from(c) / 255.0;
    match v <= 0.04045 {
        true => v / 12.92,
        false => ((v + 0.055) / 1.055).powf(2.4),
    }
}

/// The mean linear green of `image` over rows `rows` (the whole width).
fn band(image: &Image, rows: std::ops::Range<u32>) -> f32 {
    let mut sum = 0.0;
    for y in rows.clone() {
        for x in 0..image.width {
            sum += decode(common::pixel(image, x, y)[1]);
        }
    }
    sum / (rows.len() as u32 * image.width) as f32
}

/// The path tracer's image of `s` (all light, every bounce), tone mapped as the renderer does.
fn traced(s: &mut Scene) -> Image {
    let device = device().expect("checked by the caller");
    let compiler = concordia_testkit::shaders::shader_compiler();
    let backend = concordia_pathtrace::Backend::auto(Some((device, std::sync::Arc::new(compiler))));
    let view = concordia_pathtrace::View::Camera(None);
    let scene = concordia_pathtrace::scene_from_world(&s.world, &mut s.assets, &view).unwrap();
    let settings = concordia_pathtrace::Settings {
        width: SIZE,
        height: SIZE,
        spp: 1024,
        seed: 5,
        max_bounces: 6,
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

/// Photon at `tier` settled on the room.
fn photon(mut r: Renderer, tier: GiTier) -> Image {
    r.set_gi(Gi {
        technique: GiTechnique::photon,
        tier: Some(tier),
        ..Gi::default()
    })
    .unwrap();
    let mut s = room();
    let mut image = s.render(&mut r, SIZE, SIZE);
    for _ in 1..FRAMES {
        image = s.render(&mut r, SIZE, SIZE);
    }
    image
}

/// The room's floor (the image's lower half) and far walls (its upper half), as the path tracer
/// and Photon light them on both tracing paths: each within 15% of the path tracer's, and the
/// floor a fraction of what the unoccluded sky would give it (albedo × the sky's radiance).
#[test]
fn sky_occlusion_darkens_interiors() {
    if device().is_none() {
        return;
    }
    let reference = traced(&mut room());
    let (floor, walls) = (
        band(&reference, SIZE / 2..SIZE),
        band(&reference, 8..SIZE / 2),
    );
    let open = ALBEDO * SKY;
    eprintln!("traced: floor {floor:.4}, walls {walls:.4}; the unoccluded floor {open}");
    assert!(floor < 0.25 * open, "the room darkens its floor: {floor}");
    let masked = CapsMask {
        ray_tracing: true,
        ..CapsMask::default()
    };
    let runs = [
        ("hardware RT, high", renderer(), GiTier::high),
        (
            "RT masked, medium",
            renderer_masked(&masked),
            GiTier::medium,
        ),
    ];
    let mut failures = Vec::new();
    for (path, r, tier) in runs {
        let Some(r) = r else {
            return;
        };
        let image = photon(r, tier);
        let (f, w) = (band(&image, SIZE / 2..SIZE), band(&image, 8..SIZE / 2));
        eprintln!(
            "{path}: floor {f:.4} ({:+.1}%), walls {w:.4} ({:+.1}%)",
            100.0 * (f / floor - 1.0),
            100.0 * (w / walls - 1.0)
        );
        for (what, got, want) in [("floor", f, floor), ("walls", w, walls)] {
            if (got - want).abs() > 0.15 * want {
                failures.push(format!("{path}: the {what} {got}, traced {want}"));
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
}
