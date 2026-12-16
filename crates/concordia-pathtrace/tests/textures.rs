//! Textures in the path tracer (M4 4.1b4, author decision 2026-11-24): base color, emission,
//! metallic-roughness and mix textures are sampled at each hit like the renderer's `load_closure`
//! (bilinear, repeat, texel centres at half-texels, rows from the top), on both backends.

mod common;

use concordia_assets::{
    AlphaMode, AssetRef, Material, MaterialNode, MeshData, Slab, TextureData, TextureFormat,
};
use concordia_core::math::{Mat4, Vec2, Vec3};
use concordia_pathtrace::{Backend, HdrImage, SceneBuilder, SceneTexture, Settings, render};
use concordia_render_types::{Camera, DirectionalLight, Projection, Tonemap};

/// The backends these tests run on: the CPU, and the GPU when there is one.
fn tracers() -> Vec<(&'static str, Backend)> {
    common::backends()
}

/// The GPU tracer, when there is one.
fn gpu_tracer() -> Option<std::sync::Arc<concordia_pathtrace::GpuTracer>> {
    tracers().into_iter().find_map(|(_, b)| match b {
        Backend::Gpu(t) => Some(t),
        Backend::Cpu => None,
    })
}

fn tex_ref(n: u8) -> AssetRef {
    format!("asset:0193a1c2-7e40-7000-8000-0000000000{n:02x}")
        .parse()
        .unwrap()
}

/// A `width × height` linear RGBA8 texture.
fn texture(width: u32, height: u32, texels: &[[u8; 4]]) -> TextureData {
    TextureData {
        width,
        height,
        format: TextureFormat::Rgba8Linear,
        mips: vec![texels.concat()],
    }
}

/// Black then white along u (alpha black then white too).
fn stripes() -> TextureData {
    texture(2, 1, &[[0, 0, 0, 0], [255, 255, 255, 255]])
}

/// A square in the XZ plane facing +Y, `size` wide, u along +X and v along +Z.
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

/// Looking straight down at the origin, `height` across, pixels in radiance (EV at exposure 1).
fn top_camera(b: &mut SceneBuilder, height: f32) {
    let eye = Vec3::new(0.0, 5.0, 0.0);
    let world = Mat4::from_cols(
        Vec3::new(-1.0, 0.0, 0.0).extend(0.0),
        Vec3::new(0.0, 0.0, 1.0).extend(0.0),
        Vec3::new(0.0, 1.0, 0.0).extend(0.0),
        eye.extend(1.0),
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
    b.camera(world, &camera);
}

fn settings(width: u32, height: u32, spp: u32) -> Settings {
    Settings {
        width,
        height,
        spp,
        seed: 3,
        max_bounces: 4,
        threads: None,
        firefly_cap: None,
        light: concordia_pathtrace::LightPaths::All,
    }
}

fn mean(image: &HdrImage) -> Vec3 {
    image
        .pixels
        .iter()
        .map(|p| Vec3::from_array(*p))
        .sum::<Vec3>()
        / image.pixels.len() as f32
}

fn near(got: f32, want: f32, tol: f32, what: &str) {
    assert!(
        (got - want).abs() <= tol,
        "{what}: got {got}, want {want} ± {tol}"
    );
}

/// A quad of `material` filling a 2×1 image from above, with the stripes texture as `tex_ref(1)`.
fn textured_quad(
    material: Material,
    add: impl FnOnce(&mut SceneBuilder),
) -> concordia_pathtrace::Scene {
    let mut b = SceneBuilder::new();
    b.texture(tex_ref(1), &stripes()).unwrap();
    let mesh = b.mesh(&quad(2.0)).unwrap();
    let m = b.material(&material).unwrap();
    b.instance(mesh, Mat4::IDENTITY, m);
    add(&mut b);
    // 1 high, so a 2×1 image is 2 wide: the quad's whole u period across, half its v.
    top_camera(&mut b, 1.0);
    b.build().unwrap()
}

fn unlit(slab: Slab) -> Material {
    Material {
        unlit: true,
        ..Material::from_slab(slab)
    }
}

#[test]
fn texels_are_sampled_bilinearly_with_repeat_at_texel_centres() {
    let t = SceneTexture::new(&texture(
        2,
        2,
        &[
            [0, 0, 0, 255],
            [255, 0, 0, 255],
            [0, 255, 0, 255],
            [0, 0, 255, 255],
        ],
    ))
    .unwrap();
    let at = |u: f32, v: f32| t.sample(Vec2::new(u, v));
    assert_eq!(
        at(0.25, 0.25),
        [0.0, 0.0, 0.0, 1.0],
        "texel (0, 0) at its centre"
    );
    assert_eq!(at(0.75, 0.25), [1.0, 0.0, 0.0, 1.0], "u runs along a row");
    assert_eq!(
        at(0.25, 0.75),
        [0.0, 1.0, 0.0, 1.0],
        "v runs down the rows, top first"
    );
    assert_eq!(at(0.5, 0.25), [0.5, 0.0, 0.0, 1.0], "halfway blends");
    assert_eq!(
        at(0.0, 0.25),
        [0.5, 0.0, 0.0, 1.0],
        "the edge blends with the far side (repeat)"
    );
    assert_eq!(
        at(1.25, -0.75),
        at(0.25, 0.25),
        "repeat wraps whole periods"
    );
}

#[test]
fn an_unlit_base_color_texture_shows_its_texels() {
    for (name, backend) in tracers() {
        let scene = textured_quad(
            unlit(Slab {
                base_color: [1.0, 0.5, 1.0, 1.0],
                base_color_texture: Some(tex_ref(1)),
                ..Slab::default()
            }),
            |_| {},
        );
        let image = render(&scene, &settings(2, 1, 256), &backend).unwrap();
        let [left, right] = [image.pixels[0], image.pixels[1]];
        near(
            left[0],
            0.75,
            0.03,
            &format!("{name}: the u > 0.5 half (image left)"),
        );
        near(right[0], 0.25, 0.03, &format!("{name}: the u < 0.5 half"));
        near(left[1], 0.375, 0.02, &format!("{name}: times the factor"));
    }
}

#[test]
fn a_lit_base_color_texture_reflects_like_its_mean_color() {
    for (name, backend) in tracers() {
        let sun = |b: &mut SceneBuilder| {
            b.sun(
                Vec3::NEG_Y,
                &DirectionalLight {
                    illuminance_lux: std::f32::consts::PI,
                    ..DirectionalLight::default()
                },
            );
        };
        let lambert = |base: f32, texture: Option<AssetRef>| {
            Material::from_slab(Slab {
                base_color: [base, base, base, 1.0],
                base_color_texture: texture,
                specular: 0.0,
                roughness: 1.0,
                ..Slab::default()
            })
        };
        let textured = mean(
            &render(
                &textured_quad(lambert(1.0, Some(tex_ref(1))), sun),
                &settings(2, 1, 64),
                &backend,
            )
            .unwrap(),
        );
        let plain = mean(
            &render(
                &textured_quad(lambert(0.5, None), sun),
                &settings(2, 1, 64),
                &backend,
            )
            .unwrap(),
        );
        near(
            textured.x,
            plain.x,
            0.02 * plain.x,
            &format!("{name}: texel mean 0.5 reflects like base 0.5"),
        );
    }
}

#[test]
fn a_masked_texture_alpha_cuts_out_the_surface() {
    for (name, backend) in tracers() {
        let mut material = unlit(Slab {
            base_color: [1.0, 1.0, 1.0, 1.0],
            base_color_texture: Some(tex_ref(1)),
            ..Slab::default()
        });
        material.alpha_mode = AlphaMode::Mask { cutoff: 0.5 };
        let image = render(
            &textured_quad(material, |_| {}),
            &settings(2, 1, 256),
            &backend,
        )
        .unwrap();
        let m = mean(&image).x;
        // Where the stripes' alpha ≥ 0.5 the surface shows its (stripes-colored) texel, else the
        // black clear color: the covered half's mean color is 0.75, so the image mean is 0.375.
        near(m, 0.375, 0.03, &format!("{name}: half cut out"));
    }
}

#[test]
fn a_textured_emitter_lights_like_its_mean_emission() {
    for (name, backend) in tracers() {
        let floor_lit_by = |emissive: f32, texture: Option<AssetRef>| {
            let mut b = SceneBuilder::new();
            b.texture(tex_ref(1), &stripes()).unwrap();
            let floor = b.mesh(&quad(2.0)).unwrap();
            let white = b
                .material(&Material::from_slab(Slab {
                    base_color: [1.0; 4],
                    specular: 0.0,
                    roughness: 1.0,
                    ..Slab::default()
                }))
                .unwrap();
            b.instance(floor, Mat4::IDENTITY, white);
            let mut panel = quad(4.0);
            panel.normals = vec![[0.0, -1.0, 0.0]; 4];
            panel.indices = vec![0, 1, 2, 0, 2, 3];
            let glow = b
                .material(&Material::from_slab(Slab {
                    base_color: [0.0, 0.0, 0.0, 1.0],
                    specular: 0.0,
                    emissive: [emissive; 3],
                    emissive_texture: texture,
                    ..Slab::default()
                }))
                .unwrap();
            let lamp = b.mesh(&panel).unwrap();
            b.instance(lamp, Mat4::from_translation(Vec3::new(0.0, 1.0, 0.0)), glow);
            let mut camera_scene = b;
            // Look up from below? No: the floor is seen from above, under the panel (the camera
            // sits between them and sees the floor only).
            let eye = Vec3::new(0.0, 0.5, 0.0);
            let world = Mat4::from_cols(
                Vec3::new(-1.0, 0.0, 0.0).extend(0.0),
                Vec3::new(0.0, 0.0, 1.0).extend(0.0),
                Vec3::new(0.0, 1.0, 0.0).extend(0.0),
                eye.extend(1.0),
            );
            let camera = Camera {
                projection: Projection::Orthographic {
                    height: 0.5,
                    near: 0.01,
                    far: 100.0,
                },
                exposure_ev100: (1.0f32 / 1.2).log2(),
                tonemap: Tonemap::Linear,
                ..Camera::default()
            };
            camera_scene.camera(world, &camera);
            let scene = camera_scene.build().unwrap();
            mean(&render(&scene, &settings(4, 4, 256), &backend).unwrap()).x
        };
        let textured = floor_lit_by(2.0, Some(tex_ref(1)));
        let plain = floor_lit_by(1.0, None);
        near(
            textured,
            plain,
            0.04 * plain,
            &format!("{name}: texel mean 0.5 × 2 lights like 1"),
        );
    }
}

#[test]
fn a_mix_texture_mixes_per_point() {
    for (name, backend) in tracers() {
        let slab = |c: f32| {
            MaterialNode::Slab(Slab {
                base_color: [c, c, c, 1.0],
                ..Slab::default()
            })
        };
        let material = Material {
            nodes: [
                ("a".to_owned(), slab(0.0)),
                ("b".to_owned(), slab(1.0)),
                (
                    "m".to_owned(),
                    MaterialNode::Horizontal {
                        a: "a".into(),
                        b: "b".into(),
                        mix: 1.0,
                        mix_texture: Some(tex_ref(1)),
                        mix_uv: Default::default(),
                    },
                ),
            ]
            .into_iter()
            .collect(),
            root: "m".into(),
            unlit: true,
            ..Material::default()
        };
        let image = render(
            &textured_quad(material, |_| {}),
            &settings(2, 1, 256),
            &backend,
        )
        .unwrap();
        near(
            image.pixels[0][0],
            0.75,
            0.03,
            &format!("{name}: mostly b where the mask is white"),
        );
        near(
            image.pixels[1][0],
            0.25,
            0.03,
            &format!("{name}: mostly a where it is black"),
        );
    }
}

/// Irradiance at `p` on the floor from the 4 m panel at height 1 (facing down), emitting
/// `2 × stripes(u)`, by quadrature.
fn panel_irradiance(p: Vec3) -> f32 {
    let stripes = SceneTexture::new(&stripes()).unwrap();
    let n = 400;
    let cell = 4.0 / n as f32;
    let mut e = 0.0;
    for i in 0..n {
        for j in 0..n {
            let (x, z) = (
                -2.0 + (i as f32 + 0.5) * cell,
                -2.0 + (j as f32 + 0.5) * cell,
            );
            let le = 2.0 * stripes.sample(Vec2::new((x + 2.0) / 4.0, (z + 2.0) / 4.0))[0];
            let r2 = (x - p.x).powi(2) + 1.0 + (z - p.z).powi(2);
            e += le / (r2 * r2) * cell * cell;
        }
    }
    e
}

#[test]
fn a_textured_emitter_lights_by_where_it_glows() {
    for (name, backend) in tracers() {
        let mut b = SceneBuilder::new();
        b.texture(tex_ref(1), &stripes()).unwrap();
        let floor = b.mesh(&quad(8.0)).unwrap();
        let white = b
            .material(&Material::from_slab(Slab {
                base_color: [1.0; 4],
                specular: 0.0,
                roughness: 1.0,
                ..Slab::default()
            }))
            .unwrap();
        b.instance(floor, Mat4::IDENTITY, white);
        let mut panel = quad(4.0);
        panel.indices = vec![0, 1, 2, 0, 2, 3];
        panel.normals = vec![[0.0, -1.0, 0.0]; 4];
        let glow = b
            .material(&Material::from_slab(Slab {
                base_color: [0.0, 0.0, 0.0, 1.0],
                specular: 0.0,
                emissive: [2.0; 3],
                emissive_texture: Some(tex_ref(1)),
                ..Slab::default()
            }))
            .unwrap();
        let lamp = b.mesh(&panel).unwrap();
        b.instance(lamp, Mat4::from_translation(Vec3::new(0.0, 1.0, 0.0)), glow);
        let at = Vec3::new(1.2, 0.0, 0.3);
        let world = Mat4::from_cols(
            Vec3::new(-1.0, 0.0, 0.0).extend(0.0),
            Vec3::new(0.0, 0.0, 1.0).extend(0.0),
            Vec3::new(0.0, 1.0, 0.0).extend(0.0),
            (at + Vec3::Y * 0.5).extend(1.0),
        );
        let camera = Camera {
            projection: Projection::Orthographic {
                height: 0.02,
                near: 0.01,
                far: 100.0,
            },
            exposure_ev100: (1.0f32 / 1.2).log2(),
            tonemap: Tonemap::Linear,
            ..Camera::default()
        };
        b.camera(world, &camera);
        let got = render(&b.build().unwrap(), &settings(1, 1, 4096), &backend)
            .unwrap()
            .pixels[0][0];
        let want = panel_irradiance(at) / std::f32::consts::PI;
        near(
            got,
            want,
            0.03 * want,
            &format!("{name}: off-centre, the brighter half dominates"),
        );
    }
}

/// Every texture kind at once, lit by a sun and a textured emitter: the GPU follows the CPU sample
/// for sample (same random numbers), so 1 spp agrees to float precision per pixel.
#[test]
fn gpu_and_cpu_agree_on_textured_materials() {
    let Some((_, gpu)) = common::backends().into_iter().find(|(n, _)| *n == "gpu") else {
        return;
    };
    let mut b = SceneBuilder::new();
    b.texture(tex_ref(1), &stripes()).unwrap();
    let checker = texture(
        2,
        2,
        &[
            [200, 40, 40, 255],
            [40, 200, 40, 128],
            [40, 40, 200, 255],
            [255, 255, 255, 30],
        ],
    );
    b.texture(tex_ref(2), &checker).unwrap();
    let metal_rough = texture(2, 1, &[[0, 64, 255, 255], [0, 255, 0, 255]]);
    b.texture(tex_ref(3), &metal_rough).unwrap();
    let slab = |s: Slab| MaterialNode::Slab(s);
    let painted = Slab {
        base_color: [1.0, 0.9, 0.8, 1.0],
        base_color_texture: Some(tex_ref(2)),
        metallic: 1.0,
        roughness: 0.8,
        metallic_roughness_texture: Some(tex_ref(3)),
        ..Slab::default()
    };
    let rough = Slab {
        base_color: [0.2, 0.3, 0.9, 1.0],
        roughness: 0.9,
        ..Slab::default()
    };
    let floor = Material {
        nodes: [
            ("painted".to_owned(), slab(painted.clone())),
            ("rough".to_owned(), slab(rough)),
            (
                "mixed".to_owned(),
                MaterialNode::Horizontal {
                    a: "painted".into(),
                    b: "rough".into(),
                    mix: 0.9,
                    mix_texture: Some(tex_ref(1)),
                    mix_uv: Default::default(),
                },
            ),
        ]
        .into_iter()
        .collect(),
        root: "mixed".into(),
        ..Material::default()
    };
    let mut glass = Material::from_slab(Slab {
        base_color_texture: Some(tex_ref(2)),
        ..painted
    });
    glass.alpha_mode = AlphaMode::Blend;
    let mut ground = quad(4.0);
    ground.uv0 = vec![[0.0, 0.0], [3.0, 0.0], [3.0, 3.0], [0.0, 3.0]];
    let ground = b.mesh(&ground).unwrap();
    let floor = b.material(&floor).unwrap();
    b.instance(ground, Mat4::IDENTITY, floor);
    let pane = b.mesh(&quad(1.5)).unwrap();
    let glass = b.material(&glass).unwrap();
    b.instance(
        pane,
        Mat4::from_translation(Vec3::new(0.3, 0.5, 0.0)),
        glass,
    );
    let mut panel = quad(2.0);
    panel.indices = vec![0, 1, 2, 0, 2, 3];
    panel.normals = vec![[0.0, -1.0, 0.0]; 4];
    let lamp = b.mesh(&panel).unwrap();
    let glow = b
        .material(&Material::from_slab(Slab {
            base_color: [0.0, 0.0, 0.0, 1.0],
            emissive: [3.0, 2.0, 1.0],
            emissive_texture: Some(tex_ref(2)),
            ..Slab::default()
        }))
        .unwrap();
    b.instance(
        lamp,
        Mat4::from_translation(Vec3::new(-1.0, 1.5, 0.5)),
        glow,
    );
    b.sun(
        Vec3::new(-0.3, -1.0, 0.2).normalize(),
        &DirectionalLight {
            illuminance_lux: 2.0,
            ..DirectionalLight::default()
        },
    );
    top_camera(&mut b, 4.0);
    let scene = b.build().unwrap();
    let s = settings(32, 32, 1);
    let (cpu, gpu) = (
        render(&scene, &s, &Backend::Cpu).unwrap(),
        render(&scene, &s, &gpu).unwrap(),
    );
    assert_follows(&cpu, &gpu, "gpu");
}

/// `gpu` follows `cpu` sample for sample: every pixel within float precision but a handful.
fn assert_follows(cpu: &HdrImage, gpu: &HdrImage, what: &str) {
    assert!(mean(cpu).max_element() > 0.0, "lit");
    let off: Vec<_> = cpu
        .pixels
        .iter()
        .zip(&gpu.pixels)
        .enumerate()
        .filter(|(_, (c, g))| {
            c.iter()
                .zip(g.iter())
                .any(|(c, g)| (c - g).abs() > 2e-3 * c.abs().max(1e-2))
        })
        .map(|(i, (c, g))| (i, *c, *g))
        .collect();
    // A path can split where the two round a comparison differently (Russian roulette, a cut-out
    // edge); a handful of such pixels is float noise, more is a different algorithm.
    assert!(
        off.len() <= cpu.pixels.len() / 50,
        "{what}: {} of {} pixels differ: {:?}",
        off.len(),
        cpu.pixels.len(),
        &off[..off.len().min(5)]
    );
}

#[test]
fn a_shader_graph_drives_the_surface_from_its_texture_and_the_time() {
    // Base colour = the stripes texture × the scene's time (ADR-0386), on every backend.
    let text = format!(
        r#"(
    nodes: {{ "s": Slab((base_color: (1.0, 1.0, 1.0, 1.0))) }},
    root: "s",
    unlit: true,
    shader: (
        nodes: {{
            "tex": (op: "param.texture", inputs: {{"texture": Value(Text("{}"))}}),
            "texel": (op: "texture.sample", inputs: {{"texture": Link("tex", "out")}}),
            "now": (op: "input.time"),
            "lit": (op: "math.mul", inputs: {{"a": Link("texel", "rgb"), "b": Link("now", "out")}}),
        }},
        drives: {{ "s.base_color": Link("lit", "out") }},
    ),
)"#,
        tex_ref(1)
    );
    let material = concordia_assets::read_material(&text).unwrap();
    for (name, backend) in tracers() {
        let scene = textured_quad(material.clone(), |b| b.time(0.5));
        assert!(scene.has_shader_graphs());
        let image = render(&scene, &settings(2, 1, 256), &backend).unwrap();
        let [left, right] = [image.pixels[0], image.pixels[1]];
        near(
            left[0],
            0.375,
            0.03,
            &format!("{name}: the u > 0.5 half × 0.5 s"),
        );
        near(
            right[0],
            0.125,
            0.03,
            &format!("{name}: the u < 0.5 half × 0.5 s"),
        );
    }
}

/// An unlit white slab whose base colour is the vertex colour (Unreal's VertexColor, M21 21.13).
fn vertex_colored() -> Material {
    concordia_assets::read_material(
        r#"(
    nodes: { "s": Slab((base_color: (1.0, 1.0, 1.0, 1.0))) },
    root: "s",
    unlit: true,
    shader: (
        nodes: { "c": (op: "input.vertex_color") },
        drives: { "s.base_color": Link("c", "out") },
    ),
)"#,
    )
    .unwrap()
}

/// Two unit quads side by side from above: the one at +X with `colors` per corner, the other with
/// none.
fn vertex_color_scene(colors: [[f32; 4]; 4]) -> concordia_pathtrace::Scene {
    let mut b = SceneBuilder::new();
    let m = b.material(&vertex_colored()).unwrap();
    let mut coloured = quad(1.0);
    coloured.colors = colors.to_vec();
    let coloured = b.mesh(&coloured).unwrap();
    let plain = b.mesh(&quad(1.0)).unwrap();
    b.instance(coloured, Mat4::from_translation(Vec3::X * 0.5), m);
    b.instance(plain, Mat4::from_translation(Vec3::NEG_X * 0.5), m);
    top_camera(&mut b, 1.0);
    b.build().unwrap()
}

/// The vertex colour reaches the graph on every backend; a mesh without colours reads white.
#[test]
fn a_graph_reads_the_mesh_s_vertex_colour_and_white_without_one() {
    let red = [0.8, 0.2, 0.1, 1.0];
    let scene = vertex_color_scene([red; 4]);
    for (name, backend) in tracers() {
        let image = render(&scene, &settings(2, 1, 16), &backend).unwrap();
        let (a, b) = (image.pixels[0], image.pixels[1]);
        let (coloured, white) = if a[1] < b[1] { (a, b) } else { (b, a) };
        for c in 0..3 {
            near(coloured[c], red[c], 0.02, &format!("{name}: coloured {c}"));
            near(white[c], 1.0, 0.02, &format!("{name}: white {c}"));
        }
    }
}

/// The GPU tracer interpolates vertex colours as the CPU does, sample for sample.
#[test]
fn gpu_and_cpu_agree_on_vertex_colours() {
    let Some(gpu) = gpu_tracer() else {
        return;
    };
    let scene = vertex_color_scene([
        [1.0, 0.0, 0.0, 1.0],
        [0.0, 1.0, 0.0, 1.0],
        [0.0, 0.0, 1.0, 1.0],
        [1.0, 1.0, 0.0, 1.0],
    ]);
    let s = settings(32, 16, 1);
    let cpu = render(&scene, &s, &Backend::Cpu).unwrap();
    assert_follows(&cpu, &gpu.render(&scene, &s).unwrap(), "gpu");
}

/// An unlit slab whose base colour is node `out` of `nodes` (RON map body).
fn context_material(nodes: &str) -> Material {
    concordia_assets::read_material(&format!(
        r#"(
    nodes: {{ "s": Slab((base_color: (1.0, 1.0, 1.0, 1.0))) }},
    root: "s",
    unlit: true,
    shader: (
        nodes: {{ {nodes} }},
        drives: {{ "s.base_color": Link("out", "out") }},
    ),
)"#
    ))
    .unwrap()
}

/// A 4 m quad turned 90° about y and placed at (0.1, 0, 0.2) under the top camera, 2×1 pixels,
/// shaded by `material`.
fn context_scene(material: &Material) -> concordia_pathtrace::Scene {
    let mut b = SceneBuilder::new();
    let m = b.material(material).unwrap();
    let mesh = b.mesh(&quad(4.0)).unwrap();
    let placed = Mat4::from_rotation_translation(
        concordia_core::math::Quat::from_rotation_y(std::f32::consts::FRAC_PI_2),
        Vec3::new(0.1, 0.0, 0.2),
    );
    b.instance(mesh, placed, m);
    top_camera(&mut b, 1.0);
    b.viewport(2, 1);
    b.build().unwrap()
}

/// What graphs read of the instance's and the camera's matrices and the image (`ShaderIn`'s model,
/// view, projection and viewport) on every backend, as each node documents.
fn context_cases() -> [(&'static str, &'static str, [f32; 3]); 4] {
    [
        (
            "the object's position",
            r#""p": (op: "input.object_world_position"),
               "out": (op: "math.add", inputs: {"a": Link("p", "out"), "b": Value(Float(0.5))}),"#,
            [0.6, 0.5, 0.7],
        ),
        (
            "an object direction in the world",
            r#""d": (op: "transform.object_to_world_vector", inputs: {"value": Value(Vec3((0.5, 0.0, 0.0)))}),
               "out": (op: "math.add", inputs: {"a": Link("d", "out"), "b": Value(Float(0.5))}),"#,
            [0.5, 0.5, 0.0],
        ),
        (
            "the world origin in view space",
            r#""v": (op: "transform.world_to_view", inputs: {"value": Value(Vec3((0.0, 0.0, 0.0)))}),
               "out": (op: "math.mul", inputs: {"a": Link("v", "out"), "b": Value(Float(-0.1))}),"#,
            [0.0, 0.0, 0.5],
        ),
        (
            "the viewport and the camera's forward axis",
            r#""size": (op: "input.view_size"),
               "s": (op: "vector.split", inputs: {"v": Link("size", "out")}),
               "f": (op: "input.camera_direction"),
               "g": (op: "vector.split", inputs: {"v": Link("f", "out")}),
               "x": (op: "math.mul", inputs: {"a": Link("s", "x"), "b": Value(Float(0.25))}),
               "y": (op: "math.mul", inputs: {"a": Link("s", "y"), "b": Value(Float(0.25))}),
               "z": (op: "math.mul", inputs: {"a": Link("g", "y"), "b": Value(Float(-1.0))}),
               "c": (op: "vector.combine", inputs: {"x": Link("x", "out"), "y": Link("y", "out"), "z": Link("z", "out"), "w": Value(Float(1.0))}),
               "out": (op: "math.add", inputs: {"a": Link("c", "xyzw"), "b": Value(Float(0.0))}),"#,
            [0.5, 0.25, 1.0],
        ),
    ]
}

/// Shader graphs see the instance's world matrix, the camera's view and the image's size.
#[test]
fn a_graph_reads_the_instance_s_and_the_camera_s_matrices() {
    for (what, nodes, want) in context_cases() {
        let scene = context_scene(&context_material(nodes));
        for (name, backend) in tracers() {
            let image = render(&scene, &settings(2, 1, 4), &backend).unwrap();
            for px in image.pixels {
                for c in 0..3 {
                    near(px[c], want[c], 0.02, &format!("{name}: {what} {c}"));
                }
            }
        }
    }
}

/// The GPU tracer reads the matrices as the CPU does, sample for sample.
#[test]
fn gpu_and_cpu_agree_on_the_matrices() {
    let Some(gpu) = gpu_tracer() else {
        return;
    };
    for (what, nodes, _) in context_cases() {
        let scene = context_scene(&context_material(nodes));
        let s = settings(8, 4, 1);
        let cpu = render(&scene, &s, &Backend::Cpu).unwrap();
        assert_follows(&cpu, &gpu.render(&scene, &s).unwrap(), what);
    }
}

/// A shader graph reading `texture` (`texture.sample` at uv0) as node `texel`, plus `nodes`, driving
/// `drives` (RON map bodies).
fn graph(material: &str, texture: &AssetRef, nodes: &str, drives: &str) -> Material {
    concordia_assets::read_material(&format!(
        r#"(
    {material}
    shader: (
        nodes: {{
            "tex": (op: "param.texture", inputs: {{"texture": Value(Text("{texture}"))}}),
            "texel": (op: "texture.sample", inputs: {{"texture": Link("tex", "out")}}),
            {nodes}
        }},
        drives: {{ {drives} }},
    ),
)"#
    ))
    .unwrap()
}

/// A floor mixing two slabs, two blended panes and a glowing panel, every one driven by a shader
/// graph from its texture, the time (`time` s) and its object's random number, under a sun.
fn graph_scene(time: f32) -> concordia_pathtrace::Scene {
    let mut b = SceneBuilder::new();
    b.time(time);
    b.texture(tex_ref(1), &stripes()).unwrap();
    let checker = texture(
        2,
        2,
        &[
            [200, 40, 40, 255],
            [40, 200, 40, 128],
            [40, 40, 200, 255],
            [255, 255, 255, 30],
        ],
    );
    b.texture(tex_ref(2), &checker).unwrap();
    let floor = graph(
        r#"nodes: {
            "painted": Slab((metallic: 0.5, roughness: 0.8)),
            "rough": Slab((base_color: (0.2, 0.3, 0.9, 1.0), roughness: 0.9)),
            "mixed": Horizontal(a: "painted", b: "rough", mix: 0.9),
        },
        root: "mixed","#,
        &tex_ref(2),
        r#""now": (op: "input.time"),
            "tint": (op: "math.mul", inputs: {"a": Link("texel", "rgba"), "b": Link("now", "out")}),
            "rnd": (op: "input.object_random"),"#,
        r#""painted.base_color": Link("tint", "out"),
            "painted.metallic": Link("texel", "r"),
            "rough.roughness": Link("rnd", "out"),
            "mixed.mix": Link("texel", "g"),"#,
    );
    let mut glass = graph(
        r#"nodes: { "s": Slab((roughness: 0.4)) }, root: "s","#,
        &tex_ref(2),
        r#""rnd": (op: "input.object_random"),
            "c": (op: "math.mul", inputs: {"a": Link("texel", "rgba"), "b": Link("rnd", "out")}),"#,
        r#""s.base_color": Link("c", "out"),"#,
    );
    glass.alpha_mode = AlphaMode::Blend;
    let lamp = graph(
        r#"nodes: { "s": Slab((base_color: (0.0, 0.0, 0.0, 1.0), emissive: (3.0, 2.0, 1.0))) }, root: "s","#,
        &tex_ref(1),
        r#""now": (op: "input.time"),
            "k": (op: "math.mul", inputs: {"a": Link("now", "out"), "b": Value(Float(4.0))}),"#,
        r#""s.emissive": Link("texel", "rgb"), "s.emissive_strength": Link("k", "out"),"#,
    );
    let mut ground = quad(4.0);
    ground.uv0 = vec![[0.0, 0.0], [3.0, 0.0], [3.0, 3.0], [0.0, 3.0]];
    let ground = b.mesh(&ground).unwrap();
    let floor = b.material(&floor).unwrap();
    b.instance_with(ground, Mat4::IDENTITY, floor, 0.35);
    let pane = b.mesh(&quad(1.0)).unwrap();
    let glass = b.material(&glass).unwrap();
    for (x, random) in [(0.8, 0.3), (-0.4, 0.9)] {
        let at = Mat4::from_translation(Vec3::new(x, 0.5, 0.2));
        b.instance_with(pane, at, glass, random);
    }
    let mut panel = quad(2.0);
    panel.indices = vec![0, 1, 2, 0, 2, 3];
    panel.normals = vec![[0.0, -1.0, 0.0]; 4];
    let lamp_mesh = b.mesh(&panel).unwrap();
    let lamp = b.material(&lamp).unwrap();
    let above = Mat4::from_translation(Vec3::new(-1.0, 1.5, 0.5));
    b.instance_with(lamp_mesh, above, lamp, 0.6);
    b.sun(
        Vec3::new(-0.3, -1.0, 0.2).normalize(),
        &DirectionalLight {
            illuminance_lux: 2.0,
            ..DirectionalLight::default()
        },
    );
    top_camera(&mut b, 4.0);
    b.build().unwrap()
}

/// Shader graphs on the GPU tracer (ADR-0386): time, each object's random number and a shader
/// texture drive factors, a mix, blended alphas and an emitter's light, and the GPU follows the
/// CPU sample for sample, as it does for textures.
#[test]
fn gpu_and_cpu_agree_on_shader_graphs() {
    let s = settings(32, 32, 1);
    let scene = graph_scene(0.75);
    assert!(scene.has_shader_graphs());
    let Some(gpu) = gpu_tracer() else {
        return;
    };
    let cpu = render(&scene, &s, &Backend::Cpu).unwrap();
    assert_follows(&cpu, &gpu.render(&scene, &s).unwrap(), "gpu");
}

/// `render` on a GPU backend traces shader-graph scenes there (no CPU fallback): its image is the
/// GPU tracer's own, bit for bit.
#[test]
fn render_traces_shader_graphs_on_the_gpu_backend() {
    let Some(gpu) = gpu_tracer() else {
        return;
    };
    let s = settings(16, 16, 2);
    let scene = graph_scene(0.5);
    let direct = gpu.render(&scene, &s).unwrap();
    let routed = render(&scene, &s, &Backend::Gpu(gpu)).unwrap();
    assert_eq!(routed.pixels, direct.pixels, "the GPU tracer's image");
    let cpu = render(&scene, &s, &Backend::Cpu).unwrap();
    assert_ne!(routed.pixels, cpu.pixels, "not the CPU's image");
}

/// Counts the kernels compiled.
struct Counting {
    inner: std::sync::Arc<dyn concordia_shaders::ShaderCompiler>,
    compiles: std::sync::atomic::AtomicUsize,
}

impl concordia_shaders::ShaderCompiler for Counting {
    fn compile(
        &self,
        request: &concordia_shaders::CompileRequest,
    ) -> Result<concordia_shaders::ShaderModule, concordia_shaders::ShaderError> {
        self.compiles
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.compile(request)
    }

    fn version(&self) -> &str {
        self.inner.version()
    }
}

/// Literals are slots (ADR-0386): a shader-graph scene compiles its kernel once, and a changed
/// value renders with it, with nothing new compiled.
#[test]
fn a_changed_literal_compiles_nothing_new() {
    let Ok(device) = common::device() else {
        return;
    };
    let counting = std::sync::Arc::new(Counting {
        inner: common::compiler(),
        compiles: Default::default(),
    });
    let tracer = concordia_pathtrace::GpuTracer::new(device, counting.clone()).unwrap();
    let grey = |v: f32| {
        graph(
            r#"nodes: { "s": Slab(()) }, root: "s", unlit: true,"#,
            &tex_ref(1),
            &format!(r#""v": (op: "param.float", inputs: {{"value": Value(Float({v:?}))}}),"#),
            r#""s.base_color": Link("v", "out"),"#,
        )
    };
    let shade = |v: f32| {
        let image = tracer
            .render(&textured_quad(grey(v), |_| {}), &settings(2, 1, 4))
            .unwrap();
        (
            image.pixels[0][0],
            counting.compiles.load(std::sync::atomic::Ordering::SeqCst),
        )
    };
    let (first, compiled) = shade(0.5);
    near(first, 0.5, 1e-4, "the first value");
    let (second, again) = shade(0.25);
    near(second, 0.25, 1e-4, "the changed value");
    assert_eq!(again, compiled, "no new kernel for a changed literal");
}

/// Per-instance material parameters (M21 21.10): two quads sharing one material, each with its
/// own tint (one with custom data), shade with their own values on both backends, the GPU sample
/// for sample like the CPU; values that don't fit keep the default.
#[test]
fn instances_shade_with_their_own_material_params() {
    use concordia_assets::{MaterialParams, ParamValue};
    let material = concordia_assets::read_material(
        r#"(
    nodes: { "s": Slab((base_color: (1.0, 1.0, 1.0, 1.0))) },
    root: "s",
    unlit: true,
    shader: (
        nodes: {
            "tint": (op: "instance.color", inputs: {"value": Value(Vec4((0.5, 0.5, 0.5, 1.0)))}),
            "custom": (op: "input.instance_custom"),
            "sum": (op: "math.add", inputs: {"a": Link("tint", "out"), "b": Link("custom", "out")}),
        },
        drives: { "s.base_color": Link("sum", "out") },
    ),
)"#,
    )
    .unwrap();
    let tint = |c| MaterialParams::with_values([("tint".to_owned(), ParamValue::Color(c))]);
    let mut blue = tint([0.0, 0.0, 0.6, 1.0]);
    blue.custom = [0.0, 0.0, 0.2, 0.0];
    let scene = |left: Option<&MaterialParams>, right: Option<&MaterialParams>| {
        let mut b = SceneBuilder::new();
        let mesh = b.mesh(&quad(1.0)).unwrap();
        let m = b.material(&material).unwrap();
        b.instance_with_params(
            mesh,
            Mat4::from_translation(Vec3::new(-0.5, 0.0, 0.0)),
            m,
            0.0,
            left,
        );
        b.instance_with_params(
            mesh,
            Mat4::from_translation(Vec3::new(0.5, 0.0, 0.0)),
            m,
            0.0,
            right,
        );
        top_camera(&mut b, 1.0);
        b.build().unwrap()
    };
    let red = tint([0.8, 0.1, 0.1, 1.0]);
    let coloured = scene(Some(&red), Some(&blue));
    let wrong = MaterialParams::with_values([("tint".to_owned(), ParamValue::Float(1.0))]);
    let defaults = scene(Some(&wrong), None);
    for (name, backend) in tracers() {
        let image = render(&coloured, &settings(2, 1, 16), &backend).unwrap();
        // The camera looks down with +x to the image's left.
        let [left, right] = [image.pixels[0], image.pixels[1]];
        for (got, want, what) in [
            (right, [0.8, 0.1, 0.1], "red"),
            (left, [0.0, 0.0, 0.8], "blue"),
        ] {
            for c in 0..3 {
                near(
                    got[c],
                    want[c],
                    0.01,
                    &format!("{name}: {what} channel {c}"),
                );
            }
        }
        let image = render(&defaults, &settings(2, 1, 16), &backend).unwrap();
        for p in image.pixels {
            near(p[0], 0.5, 0.01, &format!("{name}: the default"));
        }
    }
    let Some(gpu) = gpu_tracer() else { return };
    let s = settings(16, 8, 1);
    let cpu = render(&coloured, &s, &Backend::Cpu).unwrap();
    assert_follows(
        &cpu,
        &render(&coloured, &s, &Backend::Gpu(gpu)).unwrap(),
        "gpu",
    );
}
