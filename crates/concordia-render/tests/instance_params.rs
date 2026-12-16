//! Per-instance material parameters (M21 21.10, ADR-0440 point 3): entities sharing one material
//! draw with their own `MaterialParams` values (and custom data) in one instanced draw, as the CPU
//! oracle shades them; values that don't fit the material fall back to its defaults; materials
//! without per-instance parameters draw exactly as before.

mod common;

use std::time::Instant;

use common::{Scene, pixel, renderer};
use concordia_assets::{Material, MaterialParams, ParamValue, instance_block, read_material};
use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use concordia_material::MaterialProgram;
use concordia_material_graph::{ShaderIn, instance_rows_of};
use concordia_render::{Camera, Image, Msaa, Projection, RenderWorld, Renderer, Tonemap};

const W: u32 = 240;
const H: u32 = 120;
/// World units across the image's height.
const ORTHO_H: f32 = 3.0;
/// The tiles' x positions (world), one per entity.
const XS: [f32; 4] = [-2.25, -0.75, 0.75, 2.25];

/// An unlit white slab whose colour is a per-instance `tint` plus the instance's custom data.
const TINTED: &str = r#"(
    nodes: { "surface": Slab((base_color: (1.0, 1.0, 1.0, 1.0))) },
    root: "surface",
    unlit: true,
    shader: (
        nodes: {
            "tint": (op: "instance.color", inputs: {"value": Value(Vec4((0.5, 0.5, 0.5, 1.0)))}),
            "custom": (op: "input.instance_custom"),
            "sum": (op: "math.add", inputs: {"a": Link("tint", "out"), "b": Link("custom", "out")}),
        },
        drives: { "surface.base_color": Link("sum", "out") },
    ),
)"#;

/// The same look without a shader graph: per-instance values have nothing to land on.
const PLAIN: &str = r#"(
    nodes: { "surface": Slab((base_color: (0.5, 0.5, 0.5, 1.0))) },
    root: "surface",
    unlit: true,
)"#;

fn camera() -> Camera {
    Camera {
        projection: Projection::Orthographic {
            height: ORTHO_H,
            near: 0.1,
            far: 100.0,
        },
        msaa: Msaa::Off,
        tonemap: Tonemap::Linear,
        exposure_ev100: 0.0,
        ..Camera::reference()
    }
}

/// Four tiles facing the camera with `material`, the i-th with `params[i]`.
fn tiles(material: Material, params: &[Option<MaterialParams>; 4]) -> (Scene, Vec<EntityId>) {
    let mut s = Scene::new();
    let m = s.material("m", material);
    let facing = Quat::from_rotation_arc(Vec3::Y, Vec3::Z);
    let ids = XS
        .iter()
        .zip(params)
        .map(|(x, p)| {
            let id = s.mesh(
                "plane",
                m.clone(),
                Vec3::new(*x, 0.0, 0.0),
                facing,
                Vec3::splat(1.2),
            );
            if let Some(p) = p {
                s.world.insert(id, p.clone()).unwrap();
            }
            id
        })
        .collect();
    s.camera(Vec3::new(0.0, 0.0, 20.0), Vec3::ZERO, camera());
    (s, ids)
}

fn tint(c: [f32; 4]) -> MaterialParams {
    MaterialParams::with_values([("tint".to_owned(), ParamValue::Color(c))])
}

/// Red, green, blue (its tint plus custom data) and the default.
fn coloured() -> [Option<MaterialParams>; 4] {
    let mut blue = tint([0.0, 0.0, 0.6, 1.0]);
    blue.custom = [0.0, 0.0, 0.2, 0.0];
    [
        Some(tint([0.8, 0.1, 0.1, 1.0])),
        Some(tint([0.1, 0.7, 0.1, 1.0])),
        Some(blue),
        None,
    ]
}

/// The pixel at tile `i`'s centre.
fn centre(image: &Image, i: usize) -> [u8; 4] {
    let world_w = ORTHO_H * W as f32 / H as f32;
    let x = ((XS[i] / world_w + 0.5) * W as f32) as u32;
    pixel(image, x, H / 2)
}

/// Linear to 8-bit sRGB.
fn srgb(linear: f32) -> f32 {
    let c = linear.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    s * 255.0
}

/// What the CPU oracle shades an instance with `params` of `material` (unlit, head-on).
fn oracle(material: &Material, params: Option<&MaterialParams>) -> Vec3 {
    let program = MaterialProgram::compile(material).unwrap();
    let block = program
        .shader()
        .map(|s| instance_block(params, s))
        .unwrap_or_default();
    let point = ShaderIn {
        normal: [0.0, 0.0, 1.0],
        view: [0.0, 0.0, 1.0],
        camera: [0.0, 0.0, 20.0],
        instance: instance_rows_of(&block),
        ..Default::default()
    };
    let shaded = program.driven(&point, &|_, _| [1.0; 4]).program.unlit();
    shaded.color + shaded.emissive
}

/// Every tile matches the oracle within `steps` 8-bit steps.
fn assert_matches_oracle(
    name: &str,
    image: &Image,
    material: &Material,
    params: &[Option<MaterialParams>; 4],
) {
    for (i, p) in params.iter().enumerate() {
        let want = oracle(material, p.as_ref());
        let got = centre(image, i);
        for c in 0..3 {
            let err = (f32::from(got[c]) - srgb(want[c])).abs();
            assert!(
                err <= 1.2,
                "{name}: tile {i} channel {c}: got {got:?}, the oracle {want:?}"
            );
        }
    }
}

fn render(r: &mut Renderer, s: &mut Scene) -> Image {
    s.render(r, W, H)
}

#[test]
fn shared_material_draws_each_instances_colour_in_one_batch() {
    let Some(mut r) = renderer() else { return };
    let material = read_material(TINTED).unwrap();
    let params = coloured();
    let (mut s, _) = tiles(material.clone(), &params);
    let image = render(&mut r, &mut s);
    common::screenshot("21.10", "instance_colours", &image);
    assert_matches_oracle("tinted", &image, &material, &params);
    let red = centre(&image, 0);
    assert!(red[0] > 200 && red[1] < 120 && red[2] < 120, "red: {red:?}");
    let green = centre(&image, 1);
    assert!(green[1] > 200 && green[0] < 120, "green: {green:?}");
    let blue = centre(&image, 2);
    assert!(
        blue[2] > 200 && blue[0] < 60,
        "blue (tint + custom): {blue:?}"
    );
    let grey = centre(&image, 3);
    assert!((180..=195).contains(&grey[0]), "the default 0.5: {grey:?}");
    let stats = r.stats();
    assert_eq!(stats.draws, 4, "{stats:?}");
    assert_eq!(
        stats.draw_calls, 1,
        "per-instance values keep one instanced draw: {stats:?}"
    );
}

#[test]
fn new_values_reuse_the_pipeline_and_change_only_the_picture() {
    let Some(mut r) = renderer() else { return };
    let material = read_material(TINTED).unwrap();
    let (mut s, ids) = tiles(material.clone(), &coloured());
    let before = render(&mut r, &mut s);
    let variants = r.material_variants();
    s.world.insert(ids[0], tint([0.2, 0.2, 0.9, 1.0])).unwrap();
    let after = render(&mut r, &mut s);
    assert_eq!(r.material_variants(), variants, "values are data");
    assert_ne!(centre(&before, 0), centre(&after, 0), "the changed tile");
    assert_eq!(centre(&before, 1), centre(&after, 1), "the others");
    let mut params = coloured();
    params[0] = Some(tint([0.2, 0.2, 0.9, 1.0]));
    assert_matches_oracle("changed", &after, &material, &params);
}

#[test]
fn values_that_dont_fit_draw_the_default() {
    let Some(mut r) = renderer() else { return };
    let material = read_material(TINTED).unwrap();
    let unknown = MaterialParams::with_values([("nope".to_owned(), ParamValue::Float(1.0))]);
    let wrong = MaterialParams::with_values([("tint".to_owned(), ParamValue::Float(1.0))]);
    let nan = tint([f32::NAN, 0.0, 0.0, 1.0]);
    let params = [Some(unknown), Some(wrong), Some(nan), None];
    let (mut s, _) = tiles(material, &params);
    let image = render(&mut r, &mut s);
    let default = centre(&image, 3);
    for i in 0..3 {
        assert_eq!(centre(&image, i), default, "tile {i} draws the default");
    }
}

#[test]
fn materials_without_per_instance_parameters_draw_as_before() {
    let Some(mut r) = renderer() else { return };
    let plain = read_material(PLAIN).unwrap();
    let (mut without, _) = tiles(plain.clone(), &[None, None, None, None]);
    let a = render(&mut r, &mut without);
    let variants = r.material_variants();
    let (mut with, _) = tiles(plain, &coloured());
    let b = render(&mut r, &mut with);
    assert_eq!(
        a.rgba, b.rgba,
        "MaterialParams on a plain material change nothing"
    );
    assert_eq!(r.material_variants(), variants, "nor compile anything");
    assert_eq!(r.stats().draw_calls, 1);
}

/// 10k entities sharing a material, each with its own tint: extraction and the frame (with the
/// blocks' upload) stay within a small factor of the same entities without values.
#[test]
fn ten_thousand_instances_with_values_extract_and_draw_quickly() {
    let Some(mut r) = renderer() else { return };
    let material = read_material(TINTED).unwrap();
    let scene = |with: bool| {
        let mut s = Scene::new();
        let m = s.material("m", material.clone());
        let facing = Quat::from_rotation_arc(Vec3::Y, Vec3::Z);
        for i in 0..10_000u32 {
            let at = Vec3::new(
                (i % 100) as f32 * 0.03 - 1.5,
                (i / 100) as f32 * 0.03 - 1.5,
                0.0,
            );
            let id = s.mesh("plane", m.clone(), at, facing, Vec3::splat(0.03));
            if with {
                let c = (i % 7) as f32 / 7.0;
                s.world.insert(id, tint([c, 1.0 - c, 0.5, 1.0])).unwrap();
            }
        }
        s.camera(Vec3::new(0.0, 0.0, 20.0), Vec3::ZERO, camera());
        s
    };
    let mut timings = Vec::new();
    for with in [false, true] {
        let mut s = scene(with);
        let start = Instant::now();
        let rw = RenderWorld::extract(&s.world);
        let extract = start.elapsed();
        assert_eq!(rw.draws.len(), 10_000);
        render(&mut r, &mut s);
        let start = Instant::now();
        render(&mut r, &mut s);
        let frame = start.elapsed();
        assert_eq!(r.stats().draw_calls, 1, "one instanced draw either way");
        eprintln!(
            "10k instances, values {with}: extract {:.2} ms, warm frame {:.2} ms",
            extract.as_secs_f64() * 1e3,
            frame.as_secs_f64() * 1e3
        );
        timings.push((extract.as_secs_f64(), frame.as_secs_f64()));
    }
    let (plain, with) = (timings[0], timings[1]);
    assert!(
        with.0 <= plain.0 * 4.0 + 0.05,
        "extraction with values {:.3}s vs {:.3}s",
        with.0,
        plain.0
    );
    assert!(
        with.1 <= plain.1 * 2.0 + 0.1,
        "frame with values {:.3}s vs {:.3}s",
        with.1,
        plain.1
    );
}
