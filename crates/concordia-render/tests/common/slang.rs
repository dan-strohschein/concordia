//! Slang material helpers (M21 21.14a/b): a material's CPU stand-in, a plane drawn at a time,
//! captures, the GPU-against-stand-in oracle and the import compiler.

use std::path::Path;

use concordia_assets::{AssetRef, Material, MeshRenderer};
use concordia_core::math::{Quat, Vec3};
use concordia_render::{Camera, Image, Msaa, Projection, Renderer, SlangMaterialCompiler, Tonemap};
use concordia_shaders::{ShaderCompiler, Target};

use super::Scene;

/// The material's CPU stand-in alone: its graph under its parameter values and the Slang's bound.
pub fn stand_in(m: &Material) -> Material {
    let slang = m.slang.clone().unwrap();
    Material {
        shader: Some(m.shader.as_ref().unwrap().with_parameters(&slang.values())),
        max_world_position_offset: m.displacement().unwrap_or(1.0),
        slang: None,
        ..m.clone()
    }
}

/// Sets the world's simulated time.
pub fn at_time(s: &mut Scene, time: f64) {
    s.world.insert_resource(concordia_terra::SimClock {
        time,
        ..concordia_terra::SimClock::new(concordia_core::time::TickRate::HZ_60)
    });
}

pub fn put(s: &mut Scene, material: AssetRef, at: Vec3, scale: f32, casts: bool) {
    let id = s.entity(at, Quat::IDENTITY, Vec3::splat(scale));
    let renderer = MeshRenderer {
        mesh: "builtin:mesh/plane".parse().unwrap(),
        material,
        cast_shadows: casts,
        ..Default::default()
    };
    s.world.insert(id, renderer).unwrap();
}

pub fn look(s: &mut Scene, eye: Vec3) {
    let camera = Camera {
        projection: Projection::default(),
        msaa: Msaa::Off,
        tonemap: Tonemap::Linear,
        ..Camera::reference()
    };
    s.camera(eye, Vec3::ZERO, camera);
}

/// Writes `image` under `target/m21/<step>/` when `CONCORDIA_SCREENSHOTS=1`.
pub fn screenshot(step: &str, name: &str, image: &Image) {
    if std::env::var("CONCORDIA_SCREENSHOTS").as_deref() != Ok("1") {
        return;
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("../../target/m21/{step}"));
    std::fs::create_dir_all(&dir).expect("screenshot folder");
    let file = std::fs::File::create(dir.join(format!("{name}.png"))).expect("screenshot file");
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), image.width, image.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().expect("png header");
    writer.write_image_data(&image.rgba).expect("png data");
}

pub const SIZE: (u32, u32) = (200, 150);

/// An unlit plane of `material` seen from above at `time`, over a dark grey floor.
pub fn plane_scene(material: Material, time: f64) -> Scene {
    let mut s = Scene::new();
    let floor = s.material("floor", super::unlit([0.05, 0.05, 0.05, 1.0]));
    put(&mut s, floor, Vec3::new(0.0, -0.5, 0.0), 20.0, false);
    let m = s.material("slang", material);
    put(&mut s, m, Vec3::ZERO, 1.5, false);
    at_time(&mut s, time);
    look(&mut s, Vec3::new(0.0, 4.0, 0.01));
    s
}

pub fn render(r: &mut Renderer, mut s: Scene) -> Image {
    s.render(r, SIZE.0, SIZE.1)
}

pub fn centre(image: &Image) -> [u8; 4] {
    super::pixel(image, image.width / 2, image.height / 2)
}

/// Pixels differing by more than `tolerance` (a fraction of full scale) per channel.
pub fn off_by(a: &Image, b: &Image, tolerance: f32) -> usize {
    super::differing(a, b, (tolerance * 255.0).round() as u8)
}

/// The oracle: the material's GPU Slang against its CPU stand-in (drawn through the generated
/// graph, which ADR-0386's op tests hold to the CPU evaluator) at `times`, within the tolerance
/// the material declares; `Err` with the reason when the stand-in is declared approximate.
/// Captures go under `step` (see [`screenshot`]).
pub fn oracle(r: &mut Renderer, m: &Material, times: &[f64], step: &str) -> Result<usize, String> {
    let declared = &m.slang.as_ref().unwrap().stand_in;
    let Some(tolerance) = declared.tolerance() else {
        return Err(format!("{declared:?}"));
    };
    let mut worst = 0;
    for (i, t) in times.iter().enumerate() {
        let gpu = render(r, plane_scene(m.clone(), *t));
        let cpu = render(r, plane_scene(stand_in(m), *t));
        if i == 0 {
            screenshot(step, "oracle_slang", &gpu);
            screenshot(step, "oracle_stand_in", &cpu);
        }
        worst = worst.max(off_by(&gpu, &cpu, tolerance));
    }
    Ok(worst)
}

/// The import compiler over `inner` for the backend under test.
pub fn import_compiler(inner: Box<dyn ShaderCompiler>) -> SlangMaterialCompiler {
    let dir = std::env::temp_dir().join("concordia-slang-material-tests");
    SlangMaterialCompiler::new(inner, Target::from(super::backend()), dir)
}
