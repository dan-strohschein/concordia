//! Sky materials in the path tracer (M21 21.17, ADR-0386): a ray that escapes the scene sees the
//! Sky-domain material's radiance in its direction, exactly as the CPU oracle evaluates it, on the
//! CPU and the GPU; the material lights surfaces as its captured panorama does.

mod common;

use common::{backends, mean_value};
use concordia_assets::{Material, MaterialNode, Slab, read_material};
use concordia_core::math::{Mat4, Quat, Vec3};
use concordia_material::{MaterialProgram, sky_radiance};
use concordia_material_graph::SkyIn;
use concordia_pathtrace::{HdrImage, SceneBuilder, Settings, render};
use concordia_render_types::{Camera, Projection, Tonemap};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/fixtures/sky");
const SIZE: u32 = 16;
const FOV: f32 = 1.2;

fn sky() -> Material {
    let path = format!("{FIXTURES}/procedural_sky.material.ron");
    read_material(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn settings(spp: u32) -> Settings {
    Settings {
        width: SIZE,
        height: SIZE,
        spp,
        seed: 5,
        max_bounces: 3,
        threads: None,
        firefly_cap: None,
        light: concordia_pathtrace::LightPaths::All,
    }
}

fn camera(b: &mut SceneBuilder, world: Mat4) {
    b.camera(
        world,
        &Camera {
            projection: Projection::Perspective {
                fov_y: FOV,
                near: 0.05,
                far: 100.0,
            },
            exposure_ev100: (1.0f32 / 1.2).log2(),
            tonemap: Tonemap::Linear,
            ..Camera::default()
        },
    );
}

fn pixel(image: &HdrImage, x: u32, y: u32) -> Vec3 {
    Vec3::from_array(image.pixels[(y * image.width + x) as usize])
}

/// The ray through point (sx, sy) of pixel (x, y) (0..1 across it) of a camera rotated by
/// `rotation`.
fn ray(rotation: Quat, (x, y): (u32, u32), (sx, sy): (f32, f32)) -> Vec3 {
    let ndc_x = (x as f32 + sx) / SIZE as f32 * 2.0 - 1.0;
    let ndc_y = 1.0 - (y as f32 + sy) / SIZE as f32 * 2.0;
    let t = (FOV / 2.0).tan();
    rotation * Vec3::new(ndc_x * t, ndc_y * t, -1.0).normalize()
}

#[test]
fn escaped_rays_see_the_sky_material_as_the_oracle_does() {
    let material = sky();
    // Looking up at 30° so the view spans the horizon and the zenith; no sun (a plain gradient).
    let rotation = Quat::from_rotation_x(0.5);
    let mut b = SceneBuilder::new();
    let id = b.material(&material).unwrap();
    b.sky_material(id, 1.5, true).unwrap();
    camera(&mut b, Mat4::from_quat(rotation));
    let scene = b.build().unwrap();
    let program = MaterialProgram::compile(&material).unwrap();
    for (name, backend) in backends() {
        // 64 jittered samples per pixel: the mean is within 0.02 of the pixel's.
        let image = render(&scene, &settings(64), &backend).unwrap();
        for y in 0..SIZE {
            for x in 0..SIZE {
                // The pixel's mean over an 8 × 8 grid (the tracer jitters across the pixel).
                let mut want = Vec3::ZERO;
                for k in 0..64 {
                    let at = (
                        (k % 8) as f32 / 8.0 + 1.0 / 16.0,
                        (k / 8) as f32 / 8.0 + 1.0 / 16.0,
                    );
                    let input = SkyIn {
                        eye: ray(rotation, (x, y), at).to_array(),
                        sun_direction: [0.0, 1.0, 0.0],
                        sun_color: [0.0; 3],
                        camera: [0.0; 3],
                        time: 0.0,
                    };
                    want += Vec3::from_array(sky_radiance(&program, &input, &|_, _| [1.0; 4]));
                }
                let want = want / 64.0 * 1.5;
                let got = pixel(&image, x, y);
                assert!(
                    (got - want).abs().max_element() < 0.02,
                    "{name} ({x}, {y}): {got} against the oracle {want}"
                );
            }
        }
    }
}

/// A white diffuse plane facing a camera above it (looking straight down), lit only by `sky`.
fn floor(sky: impl FnOnce(&mut SceneBuilder)) -> SceneBuilder {
    let mut b = SceneBuilder::new();
    let plane = match concordia_assets::Builtin::of(&"builtin:mesh/cube".parse().unwrap()) {
        Some(concordia_assets::BuiltinAsset::Mesh(m)) => b.mesh(&m).unwrap(),
        _ => panic!("the built-in cube"),
    };
    let white = Material {
        nodes: [(
            "s".to_owned(),
            MaterialNode::Slab(Slab {
                base_color: [0.8, 0.8, 0.8, 1.0],
                roughness: 1.0,
                ..Slab::default()
            }),
        )]
        .into(),
        root: "s".to_owned(),
        ..Material::default()
    };
    let white = b.material(&white).unwrap();
    b.instance(
        plane,
        Mat4::from_scale_rotation_translation(
            Vec3::new(100.0, 1.0, 100.0),
            Quat::IDENTITY,
            Vec3::new(0.0, -0.5, 0.0),
        ),
        white,
    );
    sky(&mut b);
    camera(
        &mut b,
        Mat4::from_rotation_translation(
            Quat::from_rotation_x(-std::f32::consts::FRAC_PI_2),
            Vec3::new(0.0, 2.0, 0.0),
        ),
    );
    b
}

#[test]
fn a_sky_material_lights_a_floor_as_its_panorama_does() {
    let material = sky();
    let lit = floor(|b| {
        let id = b.material(&material).unwrap();
        b.sky_material(id, 1.0, true).unwrap();
    })
    .build()
    .unwrap();
    // The upper hemisphere's irradiance × albedo / π: the gradient's cosine-weighted mean.
    let program = MaterialProgram::compile(&material).unwrap();
    let n = 256;
    let mut e = Vec3::ZERO;
    for i in 0..n {
        for j in 0..n {
            // Cosine-weighted directions on a stratified grid.
            let (u, v) = ((i as f32 + 0.5) / n as f32, (j as f32 + 0.5) / n as f32);
            let r = u.sqrt();
            let phi = std::f32::consts::TAU * v;
            let dir = Vec3::new(r * phi.cos(), (1.0 - u).sqrt(), r * phi.sin());
            let input = SkyIn {
                eye: dir.to_array(),
                sun_direction: [0.0, 1.0, 0.0],
                sun_color: [0.0; 3],
                camera: [0.0; 3],
                time: 0.0,
            };
            e += Vec3::from_array(sky_radiance(&program, &input, &|_, _| [1.0; 4]));
        }
    }
    let want = f64::from((e / (n * n) as f32 * 0.8).element_sum() / 3.0);
    for (name, backend) in backends() {
        let image = render(&lit, &settings(64), &backend).unwrap();
        let got = mean_value(&image);
        assert!(
            (got - want).abs() < 0.02 * want,
            "{name}: the floor's mean {got} against the sky's {want}"
        );
    }
}
