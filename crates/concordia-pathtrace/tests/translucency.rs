//! Translucent surfaces (M9 9.8a1), on every backend and both GPU traversals: a blended surface
//! covers by its alpha (what the renderer's premultiplied blending draws), and shadow rays pass
//! through blended surfaces by their hue × (1 − alpha) (M10 10.3) and through cut-outs below their
//! cutoff. Additive and premultiplied surfaces (M21 21.12) composite as the rasterizer blends them.

mod common;

use std::sync::Arc;

use common::{backends, compiler};

use concordia_assets::{AlphaMode, Material, MeshData, Slab};
use concordia_core::math::{Mat4, Vec3};
use concordia_pathtrace::{Backend, GpuTracer, SceneBuilder, Settings, Traversal, render};
use concordia_render_types::{Camera, DirectionalLight, Projection, Tonemap};

/// Every backend, plus the GPU's software traversal where its default is the hardware one.
fn all_backends() -> Vec<(&'static str, Backend)> {
    let mut all = backends();
    if let Ok(device) = common::device()
        && device.caps().ray_tracing
        && device.caps().hw_ray_tracing
    {
        let soft = GpuTracer::with_traversal(device, compiler(), Traversal::Software).unwrap();
        all.push(("gpu-software", Backend::Gpu(Arc::new(soft))));
    }
    all
}

/// A square in the XZ plane facing +Y, `size` wide, centred at the origin.
fn quad(size: f32) -> MeshData {
    let h = size / 2.0;
    MeshData {
        positions: vec![[-h, 0.0, -h], [h, 0.0, -h], [h, 0.0, h], [-h, 0.0, h]],
        normals: vec![[0.0, 1.0, 0.0]; 4],
        uv0: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        indices: vec![0, 2, 1, 0, 3, 2],
        ..MeshData::default()
    }
}

/// A grey slab of base alpha `alpha` under `mode`.
fn panel(alpha: f32, mode: AlphaMode, unlit: bool) -> Material {
    let mut m = Material::from_slab(Slab {
        base_color: [0.8, 0.6, 0.4, alpha],
        roughness: 0.5,
        ..Slab::default()
    });
    m.alpha_mode = mode;
    m.unlit = unlit;
    m
}

/// An orthographic camera `height` wide at height `eye_y` looking straight down at the origin.
fn camera_above(eye_y: f32, height: f32) -> (Mat4, Camera) {
    let world = Mat4::from_cols(
        Vec3::X.extend(0.0),
        Vec3::NEG_Z.extend(0.0),
        Vec3::Y.extend(0.0),
        Vec3::new(0.0, eye_y, 0.0).extend(1.0),
    );
    let camera = Camera {
        projection: Projection::Orthographic {
            height,
            near: 0.01,
            far: 100.0,
        },
        exposure_ev100: (1.0f32 / 1.2).log2(),
        tonemap: Tonemap::Linear,
        ..Camera::default()
    };
    (world, camera)
}

fn sun() -> DirectionalLight {
    DirectionalLight {
        illuminance_lux: 10.0,
        shadows: None,
        ..Default::default()
    }
}

fn settings(spp: u32) -> Settings {
    Settings {
        width: 16,
        height: 16,
        spp,
        seed: 11,
        max_bounces: 1,
        threads: None,
        firefly_cap: None,
        light: concordia_pathtrace::LightPaths::All,
    }
}

fn mean(backend: &Backend, b: SceneBuilder, spp: u32) -> Vec3 {
    let image = render(&b.build().unwrap(), &settings(spp), backend).unwrap();
    let sum: Vec3 = image.pixels.iter().map(|p| Vec3::from_array(*p)).sum();
    sum / image.pixels.len() as f32
}

/// One panel over the camera's clear color (black), lit by a sun.
fn lone_panel(backend: &Backend, material: &Material) -> Vec3 {
    let mut b = SceneBuilder::new();
    let mesh = b.mesh(&quad(100.0)).unwrap();
    let m = b.material(material).unwrap();
    b.instance(mesh, Mat4::IDENTITY, m);
    b.sun(Vec3::new(0.0, -1.0, -0.3).normalize(), &sun());
    let (world, camera) = camera_above(5.0, 1.0);
    b.camera(world, &camera);
    mean(backend, b, 256)
}

/// A blended surface is seen by its alpha: alpha × the same surface opaque, over black (what
/// premultiplied blending draws), lit or unlit.
#[test]
fn a_blended_surface_covers_by_its_alpha() {
    for (name, backend) in all_backends() {
        for unlit in [false, true] {
            let opaque = lone_panel(&backend, &panel(0.4, AlphaMode::Opaque, unlit));
            let blended = lone_panel(&backend, &panel(0.4, AlphaMode::Blend, unlit));
            assert!(opaque.min_element() > 0.05, "{name}: lit {opaque}");
            for c in 0..3 {
                let want = 0.4 * opaque[c];
                assert!(
                    (blended[c] - want).abs() <= 0.02 * want,
                    "{name} (unlit {unlit}): blended {blended}, want 0.4 × {opaque}"
                );
            }
        }
    }
}

/// Additive and premultiplied surfaces (M21 21.12), over black: an additive one shows alpha × the
/// surface (its shading is scaled, nothing behind is dimmed), a premultiplied one the surface
/// unscaled, as the rasterizer's blending draws them; the same on every backend.
#[test]
fn additive_and_premultiplied_surfaces_show_as_blended() {
    for (name, backend) in all_backends() {
        for unlit in [false, true] {
            let opaque = lone_panel(&backend, &panel(0.4, AlphaMode::Opaque, unlit));
            let additive = lone_panel(&backend, &panel(0.4, AlphaMode::Additive, unlit));
            let premul = lone_panel(&backend, &panel(0.4, AlphaMode::Premultiplied, unlit));
            for c in 0..3 {
                let want = 0.4 * opaque[c];
                assert!(
                    (additive[c] - want).abs() <= 0.03 * want,
                    "{name} (unlit {unlit}): additive {additive}, want 0.4 × {opaque}"
                );
                assert!(
                    (premul[c] - opaque[c]).abs() <= 0.03 * opaque[c],
                    "{name} (unlit {unlit}): premultiplied {premul}, want {opaque}"
                );
            }
        }
    }
}

/// A modulating surface (M21) multiplies what is behind it by `lerp(1, unlit colour, alpha)`, as
/// the rasterizer's multiply blend draws it, lit or not, on every backend; it casts no shadow.
#[test]
fn a_modulating_surface_tints_what_is_behind() {
    let behind = |backend: &Backend, front: Option<Material>| {
        let mut b = SceneBuilder::new();
        let mesh = b.mesh(&quad(100.0)).unwrap();
        let white = b
            .material(&Material::from_slab(Slab {
                base_color: [1.0; 4],
                specular: 0.0,
                roughness: 1.0,
                ..Slab::default()
            }))
            .unwrap();
        b.instance(mesh, Mat4::IDENTITY, white);
        if let Some(material) = front {
            let m = b.material(&material).unwrap();
            b.instance(mesh, Mat4::from_translation(Vec3::Y * 2.0), m);
        }
        b.sun(Vec3::new(0.0, -1.0, -0.3).normalize(), &sun());
        let (world, camera) = camera_above(5.0, 0.5);
        b.camera(world, &camera);
        mean(backend, b, 16)
    };
    let tint = Vec3::new(0.9, 0.8, 0.7);
    for (name, backend) in all_backends() {
        let open = behind(&backend, None);
        assert!(open.min_element() > 0.5, "{name}: the floor is lit: {open}");
        for unlit in [false, true] {
            let got = behind(&backend, Some(panel(0.5, AlphaMode::Modulate, unlit)));
            for c in 0..3 {
                let want = tint[c] * open[c];
                assert!(
                    (got[c] - want).abs() <= 0.02 * want,
                    "{name} (unlit {unlit}): {got}, want {tint} × {open}"
                );
            }
        }
    }
}

/// A white floor in the sun under `panels` (height, material), held above the camera so camera
/// rays never meet them: only shadow rays do.
fn shaded_floor(backend: &Backend, panels: &[(f32, Material)]) -> Vec3 {
    let mut b = SceneBuilder::new();
    let mesh = b.mesh(&quad(100.0)).unwrap();
    let white = b
        .material(&Material::from_slab(Slab {
            base_color: [1.0; 4],
            specular: 0.0,
            roughness: 1.0,
            ..Slab::default()
        }))
        .unwrap();
    b.instance(mesh, Mat4::IDENTITY, white);
    for (height, material) in panels {
        let m = b.material(material).unwrap();
        b.instance(mesh, Mat4::from_translation(Vec3::Y * *height), m);
    }
    b.sun(Vec3::new(0.0, -1.0, -0.3).normalize(), &sun());
    let (world, camera) = camera_above(5.0, 0.5);
    b.camera(world, &camera);
    mean(backend, b, 4)
}

/// A blended slab of `color` and base alpha `alpha`.
fn tinted(color: [f32; 3], alpha: f32) -> Material {
    let mut m = Material::from_slab(Slab {
        base_color: [color[0], color[1], color[2], alpha],
        roughness: 0.5,
        ..Slab::default()
    });
    m.alpha_mode = AlphaMode::Blend;
    m
}

/// Shadow rays pass through a blended surface by 1 − its alpha, tinted by its hue (its colour over
/// its brightest channel, M10 10.3: `panel`'s (0.8, 0.6, 0.4) lets (1, 0.75, 0.5) × (1 − alpha)
/// through; a grey one 1 − alpha), two in a row multiply, through a cut-out below its cutoff, and
/// not through one above it or an opaque one.
#[test]
fn shadow_rays_pass_through_blended_and_cut_out_surfaces() {
    let mask = |alpha| panel(alpha, AlphaMode::Mask { cutoff: 0.5 }, false);
    let blend = |alpha| panel(alpha, AlphaMode::Blend, false);
    let hue = Vec3::new(1.0, 0.75, 0.5);
    for (name, backend) in all_backends() {
        let open = shaded_floor(&backend, &[]);
        assert!(open.min_element() > 0.5, "{name}: the floor is lit: {open}");
        let cases = [
            ("blended 0.3", vec![(6.0, blend(0.3))], hue * 0.7),
            (
                "grey blended 0.3",
                vec![(6.0, tinted([0.4; 3], 0.3))],
                Vec3::splat(0.7),
            ),
            (
                "black blended 0.3",
                vec![(6.0, tinted([0.0; 3], 0.3))],
                Vec3::splat(0.7),
            ),
            (
                "red blended 0.4",
                vec![(6.0, tinted([0.9, 0.3, 0.1], 0.4))],
                Vec3::new(1.0, 1.0 / 3.0, 1.0 / 9.0) * 0.6,
            ),
            (
                "blended 0.3 over blended 0.5",
                vec![(6.0, blend(0.3)), (7.0, blend(0.5))],
                hue * hue * 0.35,
            ),
            (
                "additive",
                vec![(6.0, panel(0.9, AlphaMode::Additive, false))],
                Vec3::ONE,
            ),
            (
                "modulate",
                vec![(6.0, panel(0.9, AlphaMode::Modulate, false))],
                Vec3::ONE,
            ),
            (
                "premultiplied 0.3",
                vec![(6.0, panel(0.3, AlphaMode::Premultiplied, false))],
                hue * 0.7,
            ),
            ("cut out", vec![(6.0, mask(0.3))], Vec3::ONE),
            ("masked solid", vec![(6.0, mask(0.8))], Vec3::ZERO),
            // glTF's alphaCutoff: alpha at or above the cutoff is opaque (M10 10.3).
            ("masked at its cutoff", vec![(6.0, mask(0.5))], Vec3::ZERO),
            (
                "opaque",
                vec![(6.0, panel(0.3, AlphaMode::Opaque, false))],
                Vec3::ZERO,
            ),
            (
                "blended under opaque",
                vec![
                    (6.0, blend(0.3)),
                    (7.0, panel(1.0, AlphaMode::Opaque, false)),
                ],
                Vec3::ZERO,
            ),
        ];
        for (what, panels, through) in cases {
            let got = shaded_floor(&backend, &panels);
            for c in 0..3 {
                let want = through[c] * open[c];
                assert!(
                    (got[c] - want).abs() <= 1e-3 * open[c],
                    "{name}, {what}: {got}, want {through} × {open}"
                );
            }
        }
    }
}
