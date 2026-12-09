//! World Position Offset in the oracle (M21 21.13, ADR-0441): an instance whose material offsets
//! its vertices traces its own displaced copy of the mesh, at the scene's time, on every backend.
//! It looks like the same mesh moved by the offset and drawn plainly.

mod common;

use common::backends;
use concordia_assets::{Material, MeshData, Slab, read_material};
use concordia_core::math::{Mat4, Vec3};
use concordia_pathtrace::{Backend, HdrImage, SceneBuilder, Settings, render};
use concordia_render_types::{Camera, Projection, Tonemap};

/// A unit square in the XZ plane facing +Y, centred at the origin.
fn quad() -> MeshData {
    MeshData {
        positions: vec![
            [-0.5, 0.0, -0.5],
            [0.5, 0.0, -0.5],
            [0.5, 0.0, 0.5],
            [-0.5, 0.0, 0.5],
        ],
        normals: vec![[0.0, 1.0, 0.0]; 4],
        uv0: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        indices: vec![0, 2, 1, 0, 3, 2],
        ..MeshData::default()
    }
}

const SLAB: &str = "base_color: (0.9, 0.9, 0.9, 1.0), metallic: 1.0";

fn unlit() -> Material {
    Material {
        unlit: true,
        ..Material::from_slab(Slab {
            base_color: [0.9, 0.9, 0.9, 1.0],
            metallic: 1.0,
            ..Slab::default()
        })
    }
}

/// Unlit, offset along x by 1.5 × a sine of period 4 s (so +1.5 at 1 s, 0 at 0 s), bounded by
/// `bound`.
fn swaying(bound: f32) -> Material {
    read_material(&format!(
        r#"(
    nodes: {{ "surface": Slab(({SLAB})) }},
    root: "surface",
    unlit: true,
    max_world_position_offset: {bound:?},
    shader: (
        nodes: {{
            "wave": (op: "input.time_sine", inputs: {{"period": Value(Float(4.0))}}),
            "off": (op: "math.mul", inputs: {{"a": Link("wave", "out"), "b": Value(Vec3((1.5, 0.0, 0.0)))}}),
        }},
        drives: {{ "vertex.world_position_offset": Link("off", "out") }},
    ),
)"#
    ))
    .unwrap()
}

/// The quad placed at `x` (scaled 2) with `material`, seen from above at `time`.
fn shot(backend: &Backend, material: &Material, x: f32, time: f32) -> HdrImage {
    let mut b = SceneBuilder::new();
    let mesh = b.mesh(&quad()).unwrap();
    let m = b.material(material).unwrap();
    let place = Mat4::from_scale_rotation_translation(
        Vec3::splat(2.0),
        concordia_core::math::Quat::from_rotation_y(0.3),
        Vec3::new(x, 0.0, 0.0),
    );
    b.instance_with(mesh, place, m, 0.25);
    b.time(time);
    let world = Mat4::from_cols(
        Vec3::X.extend(0.0),
        Vec3::NEG_Z.extend(0.0),
        Vec3::Y.extend(0.0),
        Vec3::new(0.0, 5.0, 0.0).extend(1.0),
    );
    let camera = Camera {
        projection: Projection::Orthographic {
            height: 8.0,
            near: 0.01,
            far: 100.0,
        },
        tonemap: Tonemap::Linear,
        clear: [0.0, 0.0, 0.0, 1.0],
        ..Camera::default()
    };
    b.camera(world, &camera);
    let settings = Settings {
        width: 32,
        height: 32,
        spp: 4,
        seed: 3,
        max_bounces: 1,
        threads: None,
        firefly_cap: None,
        light: concordia_pathtrace::LightPaths::All,
    };
    render(&b.build().unwrap(), &settings, backend).unwrap()
}

fn lit(image: &HdrImage) -> usize {
    image.pixels.iter().filter(|p| p[0] > 0.0).count()
}

fn mismatched(a: &HdrImage, b: &HdrImage) -> usize {
    a.pixels
        .iter()
        .zip(&b.pixels)
        .filter(|(p, q)| (p[0] - q[0]).abs() > 0.05)
        .count()
}

/// At 1 s the offset is +1.5 m: the swaying quad traces as the plain quad placed 1.5 m along x;
/// at 0 s it stays put; a bound of 0.5 m holds it to 0.5 m.
#[test]
fn an_offset_is_baked_into_the_traced_geometry() {
    for (name, backend) in backends() {
        let moved = shot(&backend, &swaying(4.0), 0.0, 1.0);
        let plain = shot(&backend, &unlit(), 1.5, 1.0);
        assert!(lit(&plain) > 50, "{name}: the quad is seen");
        assert!(
            mismatched(&moved, &plain) <= 2,
            "{name}: displaced as placed at x = 1.5"
        );
        let still = shot(&backend, &swaying(4.0), 0.0, 0.0);
        let home = shot(&backend, &unlit(), 0.0, 0.0);
        assert!(mismatched(&still, &home) <= 2, "{name}: no offset at 0 s");
        let held = shot(&backend, &swaying(0.5), 0.0, 1.0);
        let half = shot(&backend, &unlit(), 0.5, 1.0);
        assert!(
            mismatched(&held, &half) <= 2,
            "{name}: clamped to the bound"
        );
        assert!(mismatched(&moved, &home) > 20, "{name}: it did move");
    }
}
