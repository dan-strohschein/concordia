//! Decals in the path tracer (M21 21.18, ADR-0386): both backends project a decal's material onto
//! the surfaces in its box as the renderer's oracle (`DecalProjector`, `DecalLayer`) does, lowest
//! order first, skipping instances kept free of decals.

mod common;

use concordia_assets::{Material, MaterialDomain, MeshData, Slab, TextureData, TextureFormat};
use concordia_core::math::{Mat4, Vec3};
use concordia_material::{DecalLayer, MaterialProgram};
use concordia_pathtrace::{Backend, HdrImage, SceneBuilder, Settings, render};
use concordia_render_types::{
    Camera, Decal, DecalProjector, DirectionalLight, Projection, Tonemap,
};

/// The image is `W` × `W` over the 2 × 2 quad.
const W: u32 = 16;
const GREY: f32 = 0.5;

fn tex_ref() -> concordia_assets::AssetRef {
    "asset:0193a1c2-7e40-7000-8000-0000000000d1"
        .parse()
        .unwrap()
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
        max_bounces: 4,
        threads: None,
        firefly_cap: None,
        light: concordia_pathtrace::LightPaths::All,
    }
}

fn receiver(unlit: bool) -> Material {
    Material {
        unlit,
        ..Material::from_slab(Slab {
            base_color: [GREY, GREY, GREY, 1.0],
            specular: 0.0,
            roughness: 1.0,
            ..Slab::default()
        })
    }
}

/// A Decal-domain material of one colour, textured with `tex_ref()` when `textured`.
fn decal_material(rgb: [f32; 3], textured: bool) -> Material {
    Material {
        domain: MaterialDomain::Decal,
        ..Material::from_slab(Slab {
            base_color: [rgb[0], rgb[1], rgb[2], 1.0],
            base_color_texture: textured.then(tex_ref),
            emissive: [0.0, 0.2, 0.4],
            ..Slab::default()
        })
    }
}

fn flat(size: [f32; 3]) -> Decal {
    Decal {
        size,
        upper_fade: 0.0,
        lower_fade: 0.0,
        ..Decal::default()
    }
}

/// A placed decal: where, the component and its material.
type Placed = (Mat4, Decal, Material);

/// The quad (kept free of decals when `receives` is false) under `decals`.
fn scene(receives: bool, unlit: bool, decals: &[Placed]) -> concordia_pathtrace::Scene {
    let mut b = SceneBuilder::new();
    b.texture(
        tex_ref(),
        &TextureData {
            width: 2,
            height: 1,
            format: TextureFormat::Rgba8Linear,
            mips: vec![[[255, 0, 0, 64], [255, 255, 255, 255]].concat()],
        },
    )
    .unwrap();
    let mesh = b.mesh(&quad()).unwrap();
    let m = b.material(&receiver(unlit)).unwrap();
    b.instance(mesh, Mat4::IDENTITY, m);
    if !receives {
        b.without_decals();
    }
    for (world, decal, material) in decals {
        let dm = b.material(material).unwrap();
        b.decal(*world, decal, dm).unwrap();
    }
    b.sun(
        Vec3::NEG_Y,
        &DirectionalLight {
            illuminance_lux: std::f32::consts::PI,
            ..DirectionalLight::default()
        },
    );
    top_camera(&mut b);
    b.build().unwrap()
}

/// The pixel over world point (x, 0, z).
fn pixel(image: &HdrImage, x: f32, z: f32) -> Vec3 {
    let i = (((-x + 1.0) / 2.0) * W as f32) as u32;
    let j = (((-z + 1.0) / 2.0) * W as f32) as u32;
    Vec3::from_array(image.pixels[(j * W + i) as usize])
}

/// What the oracle shows (unlit) at (x, 0, z) under `decals`, in order, seen from above.
fn oracle(x: f32, z: f32, decals: &[&Placed]) -> Vec3 {
    let p = Vec3::new(x, 0.0, z);
    let eye = Vec3::new(0.0, 5.0, 0.0);
    let mut program = MaterialProgram::compile(&receiver(true)).unwrap();
    for (world, d, m) in decals {
        let projector = DecalProjector::new(*world, d).unwrap();
        let Some(local) = projector.local(p) else {
            continue;
        };
        let layer = DecalLayer::of(
            &MaterialProgram::compile(m).unwrap(),
            &|_| None,
            d.modulate,
            d.emission_energy,
            &|tn| projector.normal(tn),
        )
        .unwrap();
        program = program.decaled(&layer, projector.fade(local, Vec3::Y, eye), d.albedo_mix);
    }
    let shaded = program.unlit();
    shaded.color + shaded.emissive
}

fn near(got: Vec3, want: Vec3, what: &str) {
    assert!(
        (got - want).abs().max_element() <= 2e-3,
        "{what}: got {got}, the oracle {want}"
    );
}

/// A full red decal over x > 0 and a green one fading towards its bottom over x < 0.
fn two() -> [Placed; 2] {
    let fading = Decal {
        lower_fade: 0.3,
        albedo_mix: 0.8,
        ..flat([1.0, 1.0, 2.0])
    };
    [
        (
            Mat4::from_translation(Vec3::new(0.5, 0.0, 0.0)),
            flat([1.0, 1.0, 2.0]),
            decal_material([1.0, 0.0, 0.0], false),
        ),
        (
            Mat4::from_translation(Vec3::new(-0.5, 0.4, 0.0)),
            fading,
            decal_material([0.0, 1.0, 0.0], false),
        ),
    ]
}

/// Colour and the height fade follow the oracle.
fn shade_as_the_oracle_does(name: &str, backend: &Backend) {
    let decals = two();
    let s = scene(true, true, &decals);
    let all: Vec<&Placed> = decals.iter().collect();
    let image = render(&s, &settings(1), backend).unwrap();
    for (x, z) in [(0.5, 0.0), (0.7, -0.6), (-0.5, 0.3), (-0.3, -0.5)] {
        let what = format!("{name} at ({x}, {z})");
        near(pixel(&image, x, z), oracle(x, z, &all), &what);
    }
    let faded = oracle(-0.5, 0.0, &all);
    assert!(faded.y > GREY && faded.y < 0.9, "partly faded: {faded}");
}

/// An instance kept free of decals shows its own colour under them.
fn leave_an_instance_without_decals_alone(name: &str, backend: &Backend) {
    let s = scene(false, true, &two());
    let image = render(&s, &settings(1), backend).unwrap();
    for x in [0.5, -0.5] {
        let what = format!("{name}: at x {x}");
        near(pixel(&image, x, 0.0), Vec3::splat(GREY), &what);
    }
}

/// Overlapping decals apply lowest order first, whatever order they were added in.
fn apply_in_sort_order(name: &str, backend: &Backend) {
    for (red_order, blue_order) in [(1, 0), (0, 1)] {
        let decal = |order| Decal {
            sort_order: order,
            ..flat([2.0, 1.0, 2.0])
        };
        let red = decal_material([1.0, 0.0, 0.0], false);
        let blue = decal_material([0.0, 0.0, 1.0], false);
        let decals = [
            (Mat4::IDENTITY, decal(red_order), red),
            (Mat4::IDENTITY, decal(blue_order), blue),
        ];
        let s = scene(true, true, &decals);
        let mut sorted: Vec<&Placed> = decals.iter().collect();
        sorted.sort_by_key(|(_, d, _)| d.sort_order);
        let want = oracle(0.0, 0.0, &sorted);
        let top = if red_order > blue_order {
            want.x
        } else {
            want.z
        };
        assert!(top > 0.9, "the higher order is on top: {want}");
        let image = render(&s, &settings(1), backend).unwrap();
        near(
            pixel(&image, 0.1, 0.1),
            want,
            &format!("{name}: red {red_order}"),
        );
    }
}

/// Both tracers project decals as the oracle does (one test, so the GPU's decal kernel compiles
/// once): colour and fade, `without_decals`, sort order.
#[test]
fn decals_shade_the_tracers_as_the_oracle_does() {
    for (name, backend) in common::backends() {
        shade_as_the_oracle_does(name, &backend);
        leave_an_instance_without_decals_alone(name, &backend);
        apply_in_sort_order(name, &backend);
    }
}

/// The GPU tracer follows the CPU sample for sample on a lit surface under a textured decal
/// (coverage from the texture's alpha, emission added).
#[test]
fn gpu_and_cpu_agree_on_decals() {
    let Some(gpu) = common::backends().into_iter().find_map(|(_, b)| match b {
        Backend::Gpu(t) => Some(t),
        Backend::Cpu => None,
    }) else {
        return;
    };
    let decals = [(
        Mat4::from_rotation_y(0.3),
        Decal {
            normal_fade: 0.2,
            modulate: [1.0, 0.8, 0.6, 0.9],
            ..Decal {
                size: [1.5, 1.0, 1.5],
                ..Decal::default()
            }
        },
        decal_material([1.0, 1.0, 1.0], true),
    )];
    let s = scene(true, false, &decals);
    let cfg = settings(4);
    let cpu = render(&s, &cfg, &Backend::Cpu).unwrap();
    let gpu = gpu.render(&s, &cfg).unwrap();
    let off = cpu
        .pixels
        .iter()
        .zip(&gpu.pixels)
        .filter(|(c, g)| {
            c.iter()
                .zip(g.iter())
                .any(|(c, g)| (c - g).abs() > 2e-3 * c.abs().max(1e-2))
        })
        .count();
    assert!(
        off <= cpu.pixels.len() / 50,
        "{off} of {} pixels differ",
        cpu.pixels.len()
    );
}

#[test]
fn a_surface_material_is_refused_as_a_decal() {
    let mut b = SceneBuilder::new();
    let m = b.material(&receiver(true)).unwrap();
    let err = b.decal(Mat4::IDENTITY, &Decal::default(), m).unwrap_err();
    assert!(err.to_string().contains("decal material"), "{err}");
}
