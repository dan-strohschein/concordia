//! Translucent surfaces (M9 9.8a1), on every backend and both GPU traversals: a blended surface
//! covers by its alpha (what the renderer's premultiplied blending draws), and shadow rays pass
//! through blended surfaces by 1 − alpha and through cut-outs below their cutoff.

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
        let soft = GpuTracer::with_traversal(device, &compiler(), Traversal::Software).unwrap();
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

/// Shadow rays pass through a blended surface by 1 − its alpha (two in a row multiply), through a
/// cut-out below its cutoff, and not through one above it or an opaque one.
#[test]
fn shadow_rays_pass_through_blended_and_cut_out_surfaces() {
    let mask = |alpha| panel(alpha, AlphaMode::Mask { cutoff: 0.5 }, false);
    let blend = |alpha| panel(alpha, AlphaMode::Blend, false);
    for (name, backend) in all_backends() {
        let open = shaded_floor(&backend, &[]);
        assert!(open.min_element() > 0.5, "{name}: the floor is lit: {open}");
        let cases = [
            ("blended 0.3", vec![(6.0, blend(0.3))], 0.7),
            (
                "blended 0.3 over blended 0.5",
                vec![(6.0, blend(0.3)), (7.0, blend(0.5))],
                0.35,
            ),
            ("cut out", vec![(6.0, mask(0.3))], 1.0),
            ("masked solid", vec![(6.0, mask(0.8))], 0.0),
            (
                "opaque",
                vec![(6.0, panel(0.3, AlphaMode::Opaque, false))],
                0.0,
            ),
            (
                "blended under opaque",
                vec![
                    (6.0, blend(0.3)),
                    (7.0, panel(1.0, AlphaMode::Opaque, false)),
                ],
                0.0,
            ),
        ];
        for (what, panels, through) in cases {
            let got = shaded_floor(&backend, &panels);
            for c in 0..3 {
                let want = through * open[c];
                assert!(
                    (got[c] - want).abs() <= 1e-3 * open[c],
                    "{name}, {what}: {got}, want {through} × {open}"
                );
            }
        }
    }
}
