//! The backends a test runs on: the CPU always, and the GPU when this machine has one on the
//! backend under test (`CONCORDIA_BACKEND`, else the platform's; required as `device_required`
//! says, e.g. CONCORDIA_REQUIRE_GPU=1 on Metal, CONCORDIA_REQUIRE_VULKAN=1 on Vulkan).
#![allow(dead_code)]

use std::sync::Arc;

use concordia_assets::{Material, MaterialNode, Slab};
use concordia_core::math::{Mat4, Quat, Vec3};
use concordia_pathtrace::{Backend, EnvMap, GpuTracer, HdrImage, SceneBuilder};
use concordia_render_types::{Camera, DirectionalLight, PointLight, Projection};

pub fn backends() -> Vec<(&'static str, Backend)> {
    let mut all = vec![("cpu", Backend::Cpu)];
    let backend = concordia_rhi_select::choose_from_env(Default::default())
        .expect("a valid CONCORDIA_BACKEND");
    match device() {
        Ok(device) => {
            let tracer = GpuTracer::new(device, compiler()).expect("the GPU tracer builds");
            all.push(("gpu", Backend::Gpu(Arc::new(tracer))));
        }
        Err(e) => assert!(
            !concordia_testkit::device_required(backend),
            "a {backend} device is required but {e}"
        ),
    }
    all
}

/// A headless device on `CONCORDIA_BACKEND`'s backend, else the platform's.
pub fn device() -> Result<Arc<dyn concordia_rhi::Device>, String> {
    let backend =
        concordia_rhi_select::choose_from_env(Default::default()).map_err(|e| e.to_string())?;
    concordia_rhi_select::new_headless(backend)
        .map(Arc::from)
        .map_err(|e| e.to_string())
}

pub fn compiler() -> Arc<dyn concordia_shaders::ShaderCompiler> {
    Arc::new(concordia_testkit::shaders::shader_compiler())
}

/// A lit one-slab material of colour `base`, glowing at `emissive` nits.
pub fn lit_material(base: [f32; 3], emissive: f32) -> Material {
    let slab = Slab {
        base_color: [base[0], base[1], base[2], 1.0],
        emissive: [emissive; 3],
        roughness: 0.5,
        ..Slab::default()
    };
    Material {
        nodes: [("s".to_owned(), MaterialNode::Slab(slab))].into(),
        root: "s".to_owned(),
        ..Material::default()
    }
}

/// The test scene: a floor, three boxes (one rotated), a smooth ball (its normals interpolated by the hit's
/// barycentrics), a glowing panel, a point light, a sun and a sky.
pub fn lit_boxes() -> concordia_pathtrace::Scene {
    lit_boxes_brighter(1.0)
}

/// [`lit_boxes`] with every light `k` times brighter and the exposure `k` times lower: the same
/// exposed image.
pub fn lit_boxes_brighter(k: f32) -> concordia_pathtrace::Scene {
    let mut b = SceneBuilder::new();
    let cube = match concordia_assets::Builtin::of(&"builtin:mesh/cube".parse().unwrap()) {
        Some(concordia_assets::BuiltinAsset::Mesh(m)) => b.mesh(&m).unwrap(),
        _ => panic!("the built-in cube"),
    };
    let ball = match concordia_assets::Builtin::of(&"builtin:mesh/sphere".parse().unwrap()) {
        Some(concordia_assets::BuiltinAsset::Mesh(m)) => b.mesh(&m).unwrap(),
        _ => panic!("the built-in sphere"),
    };
    let grey = b.material(&lit_material([0.6, 0.6, 0.6], 0.0)).unwrap();
    let red = b.material(&lit_material([0.7, 0.2, 0.1], 0.0)).unwrap();
    let glow = b
        .material(&lit_material([0.0, 0.0, 0.0], 20.0 * k))
        .unwrap();
    let place = |at: Vec3, scale: Vec3, angle: f32| {
        Mat4::from_scale_rotation_translation(scale, Quat::from_rotation_y(angle), at)
    };
    b.instance(
        cube,
        place(Vec3::new(0.0, -0.1, 0.0), Vec3::new(8.0, 0.2, 8.0), 0.0),
        grey,
    );
    b.instance(
        cube,
        place(Vec3::new(-0.8, 0.5, 0.0), Vec3::splat(1.0), 0.4),
        red,
    );
    b.instance(
        cube,
        place(Vec3::new(0.9, 0.3, 0.6), Vec3::new(0.6, 0.6, 1.2), -0.3),
        grey,
    );
    b.instance(
        cube,
        place(Vec3::new(0.2, 1.4, -1.2), Vec3::new(1.5, 0.1, 0.6), 0.0),
        glow,
    );
    b.instance(
        ball,
        place(Vec3::new(-0.2, 0.45, 1.3), Vec3::splat(0.9), 0.0),
        red,
    );
    b.point_light(
        Vec3::new(1.5, 2.0, 1.0),
        &PointLight {
            intensity_lumens: 2000.0 * k,
            range: 20.0,
            ..PointLight::default()
        },
    );
    b.sun(
        Vec3::new(-0.4, -1.0, -0.2).normalize(),
        &DirectionalLight {
            illuminance_lux: 3.0 * k,
            ..DirectionalLight::default()
        },
    );
    b.environment(EnvMap::uniform([0.3, 0.4, 0.6], k));
    let eye = Vec3::new(2.5, 2.2, 3.5);
    let forward = (Vec3::new(0.0, 0.4, 0.0) - eye).normalize();
    let right = forward.cross(Vec3::Y).normalize();
    let world = Mat4::from_cols(
        right.extend(0.0),
        right.cross(forward).extend(0.0),
        (-forward).extend(0.0),
        eye.extend(1.0),
    );
    let camera = Camera {
        projection: Projection::Perspective {
            fov_y: 0.9,
            near: 0.1,
            far: 100.0,
        },
        exposure_ev100: (k / 1.2).log2(),
        ..Camera::default()
    };
    b.camera(world, &camera);
    b.build().unwrap()
}

/// The mean of every channel of every pixel.
pub fn mean_value(image: &HdrImage) -> f64 {
    image
        .pixels
        .iter()
        .flat_map(|p| p.iter().map(|&v| f64::from(v)))
        .sum::<f64>()
        / (image.pixels.len() * 3) as f64
}

/// The root-mean-square difference per channel.
pub fn rmse(a: &HdrImage, b: &HdrImage) -> f64 {
    let sum: f64 = a
        .pixels
        .iter()
        .zip(&b.pixels)
        .flat_map(|(x, y)| (0..3).map(move |c| f64::from(x[c] - y[c]).powi(2)))
        .sum();
    (sum / (a.pixels.len() * 3) as f64).sqrt()
}
