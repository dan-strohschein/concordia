//! Custom lighting in the path tracer (M21 21.16, ADR-0386 parity): both backends light a
//! custom-lit slab's direct light by its light model as the CPU oracle
//! (`MaterialProgram::eval_light`) does: presets, a ramp texture and a graph light function,
//! under the sun and a point light. Indirect light sees the slab's BSDF by design.

mod common;

use concordia_assets::{
    AssetRef, LightDiffuse, LightModel, LightSpecular, Material, MeshData, Rim, Slab, TextureData,
    TextureFormat, read_material,
};
use concordia_core::math::{Mat4, Vec3};
use concordia_material::{LightSample, MaterialProgram};
use concordia_material_graph::ShaderIn;
use concordia_pathtrace::{Backend, HdrImage, SceneBuilder, Settings, render};
use concordia_render_types::{
    Camera, DirectionalLight, PointLight, Projection, Tonemap, candela, distance_window,
};

/// The image is `W` × `W` over the 2 × 2 quad.
const W: u32 = 16;

fn ramp_ref() -> AssetRef {
    "asset:0193a1c2-7e40-7000-8000-0000000000e1"
        .parse()
        .unwrap()
}

/// The ramp's texels (linear 8-bit RGB), dark to light.
const RAMP: [[u8; 3]; 4] = [
    [20, 10, 40],
    [90, 60, 120],
    [180, 150, 200],
    [255, 240, 230],
];

/// The ramp read clamped to its edge texels, linearly, at `u`.
fn ramp_at(u: f32) -> Vec3 {
    let texel = |i: usize| Vec3::from_array(RAMP[i].map(|c| f32::from(c) / 255.0));
    let x = (u * RAMP.len() as f32 - 0.5).clamp(0.0, (RAMP.len() - 1) as f32);
    let i = (x.floor() as usize).min(RAMP.len() - 2);
    texel(i).lerp(texel(i + 1), x - i as f32)
}

/// A 2 × 2 square in the XZ plane facing +Y.
fn quad() -> MeshData {
    MeshData {
        positions: vec![
            [-1.0, 0.0, -1.0],
            [1.0, 0.0, -1.0],
            [1.0, 0.0, 1.0],
            [-1.0, 0.0, 1.0],
        ],
        normals: vec![[0.0, 1.0, 0.0]; 4],
        uv0: vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        indices: vec![0, 2, 1, 0, 3, 2],
        ..MeshData::default()
    }
}

/// Looking straight down at the quad, 2 across; pixels in radiance. Image x runs along −X,
/// image y along −Z.
fn top_camera(b: &mut SceneBuilder) {
    let world = Mat4::from_cols(
        Vec3::NEG_X.extend(0.0),
        Vec3::Z.extend(0.0),
        Vec3::Y.extend(0.0),
        Vec3::new(0.0, 5.0, 0.0).extend(1.0),
    );
    let camera = Camera {
        projection: Projection::Orthographic {
            height: 2.0,
            near: 0.01,
            far: 100.0,
        },
        exposure_ev100: (1.0f32 / 1.2).log2(),
        tonemap: Tonemap::Linear,
        ..Camera::default()
    };
    b.camera(world, &camera);
}

fn settings(spp: u32) -> Settings {
    Settings {
        width: W,
        height: W,
        spp,
        seed: 3,
        max_bounces: 2,
        threads: None,
        firefly_cap: None,
        light: concordia_pathtrace::LightPaths::All,
    }
}

fn lit(model: LightModel) -> Material {
    Material::from_slab(Slab {
        base_color: [0.8, 0.5, 0.3, 1.0],
        roughness: 0.5,
        light: Some(model),
        ..Slab::default()
    })
}

fn toon_ramp() -> Material {
    lit(LightModel {
        diffuse: LightDiffuse::Ramp {
            texture: ramp_ref(),
        },
        specular: LightSpecular::Toon {
            size: 0.3,
            smoothness: 0.3,
        },
        rim: None,
    })
}

fn rim_wrap() -> Material {
    lit(LightModel {
        diffuse: LightDiffuse::Wrap { wrap: 0.5 },
        specular: LightSpecular::Ggx,
        rim: Some(Rim::default()),
    })
}

/// Half-Lambert as a graph light function, plus a constant highlight tint.
fn graph_function() -> Material {
    read_material(
        r#"(
    nodes: { "s": Slab((base_color: (0.8, 0.5, 0.3, 1.0), roughness: 0.5, light: Some((diffuse: Function, specular: Function)))) },
    root: "s",
    shader: (
        nodes: {
            "n": (op: "light.normal"),
            "l": (op: "light.direction"),
            "c": (op: "light.color"),
            "a": (op: "light.attenuation"),
            "nl": (op: "vector.dot", inputs: {"a": Link("n", "out"), "b": Link("l", "out")}),
            "half": (op: "math.mul", inputs: {"a": Link("nl", "out"), "b": Value(Float(0.5))}),
            "lifted": (op: "math.add", inputs: {"a": Link("half", "out"), "b": Value(Float(0.5))}),
            "sq": (op: "math.mul", inputs: {"a": Link("lifted", "out"), "b": Link("lifted", "out")}),
            "lit": (op: "math.mul", inputs: {"a": Link("sq", "out"), "b": Link("a", "out")}),
            "rad": (op: "math.mul", inputs: {"a": Link("c", "out"), "b": Link("lit", "out")}),
            "out": (op: "math.mul", inputs: {"a": Link("rad", "out"), "b": Value(Float(0.31830987))}),
            "spec": (op: "math.mul", inputs: {"a": Link("rad", "out"), "b": Value(Float(0.02))}),
        },
        drives: { "light.diffuse": Link("out", "out"), "light.specular": Link("spec", "out") },
    ),
)"#,
    )
    .unwrap()
}

/// The light a case uses.
#[derive(Clone, Copy, Debug)]
enum Lit {
    Sun,
    Lamp,
}

/// Where the sun comes from (unit), and its illuminance.
fn to_sun() -> Vec3 {
    Vec3::new(0.4, 0.8, 0.2).normalize()
}
const LUX: f32 = 2.0;
const LAMP: Vec3 = Vec3::new(0.3, 1.2, -0.2);
const LUMENS: f32 = 40.0;
const RANGE: f32 = 6.0;

fn scene(material: &Material, lit: Lit) -> concordia_pathtrace::Scene {
    let mut b = SceneBuilder::new();
    let ramp = TextureData {
        width: RAMP.len() as u32,
        height: 1,
        format: TextureFormat::Rgba8Linear,
        mips: vec![
            RAMP.iter()
                .flat_map(|[r, g, b]| [*r, *g, *b, 255])
                .collect(),
        ],
    };
    b.texture(ramp_ref(), &ramp).unwrap();
    let mesh = b.mesh(&quad()).unwrap();
    let m = b.material(material).unwrap();
    b.instance(mesh, Mat4::IDENTITY, m);
    match lit {
        Lit::Sun => b.sun(
            -to_sun(),
            &DirectionalLight {
                illuminance_lux: LUX,
                angular_radius: 0.0,
                shadows: None,
                ..DirectionalLight::default()
            },
        ),
        Lit::Lamp => b.point_light(
            LAMP,
            &PointLight {
                intensity_lumens: LUMENS,
                range: RANGE,
                source_radius: 0.0,
                ..PointLight::default()
            },
        ),
    }
    top_camera(&mut b);
    b.build().unwrap()
}

/// The pixel over world point (x, 0, z), and that pixel's centre on the quad.
fn pixel(image: &HdrImage, x: f32, z: f32) -> (Vec3, Vec3) {
    let i = (((-x + 1.0) / 2.0) * W as f32) as u32;
    let j = (((-z + 1.0) / 2.0) * W as f32) as u32;
    let centre = Vec3::new(
        -((i as f32 + 0.5) / W as f32 * 2.0 - 1.0),
        0.0,
        -((j as f32 + 0.5) / W as f32 * 2.0 - 1.0),
    );
    (Vec3::from_array(image.pixels[(j * W + i) as usize]), centre)
}

/// What the oracle shows at `p` on the quad seen from above (direct light only).
fn oracle(material: &Material, lit: Lit, p: Vec3) -> Vec3 {
    let program = MaterialProgram::compile(material).unwrap();
    let sample = match lit {
        Lit::Sun => LightSample {
            direction: to_sun(),
            color: Vec3::splat(LUX),
            attenuation: 1.0,
            directional: true,
        },
        Lit::Lamp => {
            let to = LAMP - p;
            LightSample {
                direction: to.normalize(),
                color: Vec3::splat(candela(LUMENS)),
                attenuation: distance_window(to.length_squared(), RANGE),
                directional: false,
            }
        }
    };
    let input = ShaderIn {
        normal: [0.0, 1.0, 0.0],
        view: [0.0, 1.0, 0.0],
        world: p.to_array(),
        ..ShaderIn::default()
    };
    let texel = |_: usize, _: [f32; 2]| [1.0f32; 4];
    let ramp = |_: &AssetRef, u: f32| ramp_at(u);
    let inputs = program.light_inputs(&input, &texel, &ramp);
    let shaded = program.eval_light(Vec3::Y, Vec3::Y, &sample, &inputs);
    shaded.color + shaded.emissive
}

/// Each case lit as the oracle lights it, within 2% (a pixel's samples spread over its square).
fn shade_as_the_oracle_does(name: &str, backend: &Backend) {
    for (case, material) in [
        ("toon_ramp", toon_ramp()),
        ("rim_wrap", rim_wrap()),
        ("graph_function", graph_function()),
    ] {
        for lit in [Lit::Sun, Lit::Lamp] {
            let image = render(&scene(&material, lit), &settings(4), backend).unwrap();
            for (x, z) in [(0.0, 0.0), (0.5, -0.4), (-0.6, 0.5), (0.7, 0.7)] {
                let (got, at) = pixel(&image, x, z);
                let want = oracle(&material, lit, at);
                assert!(
                    want.max_element() > 0.01,
                    "{case} {lit:?}: lit at ({x}, {z})"
                );
                let off = (got - want).abs().max_element() / want.max_element();
                assert!(
                    off <= 0.02,
                    "{name} {case} {lit:?} at ({x}, {z}): got {got}, the oracle {want}"
                );
            }
        }
    }
}

/// Both tracers light custom-lit slabs as the oracle does (one test, so the GPU's custom-light
/// kernels compile once per graph set).
#[test]
fn custom_lit_slabs_shade_the_tracers_as_the_oracle_does() {
    for (name, backend) in common::backends() {
        shade_as_the_oracle_does(name, &backend);
    }
}

/// A plain slab beside a custom-lit one leaves the plain one as it was: the same image as without
/// the custom-lit material in the scene's material list.
#[test]
fn a_plain_slab_is_lit_as_before_beside_a_custom_lit_one() {
    let plain = Material::from_slab(Slab {
        base_color: [0.8, 0.5, 0.3, 1.0],
        roughness: 0.5,
        ..Slab::default()
    });
    for (name, backend) in common::backends() {
        let alone = render(&scene(&plain, Lit::Sun), &settings(2), &backend).unwrap();
        let mut b = SceneBuilder::new();
        b.material(&rim_wrap()).unwrap();
        let mesh = b.mesh(&quad()).unwrap();
        let m = b.material(&plain).unwrap();
        b.instance(mesh, Mat4::IDENTITY, m);
        b.sun(
            -to_sun(),
            &DirectionalLight {
                illuminance_lux: LUX,
                angular_radius: 0.0,
                shadows: None,
                ..DirectionalLight::default()
            },
        );
        top_camera(&mut b);
        let beside = render(&b.build().unwrap(), &settings(2), &backend).unwrap();
        for (a, c) in alone.pixels.iter().zip(&beside.pixels) {
            for k in 0..3 {
                assert!(
                    (a[k] - c[k]).abs() <= 1e-4 * a[k].abs().max(1.0),
                    "{name}: {a:?} vs {c:?}"
                );
            }
        }
    }
}
