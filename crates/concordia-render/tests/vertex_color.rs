//! Vertex colours in materials (M21 21.13, Unreal's VertexColor): a shader graph reads the mesh's
//! colour stream through `input.vertex_color` in the forward pass (both raster paths), in the
//! vertex stage (World Position Offset) and in cut-out shadow casters (both techniques), as the
//! CPU oracle does; a mesh without colours reads white.

mod common;

use common::{Scene, grid, meshlet_renderers, pixel, renderer, with_meshlets};
use concordia_assets::{AssetRef, Material, MeshData, MeshRenderer, read_material};
use concordia_core::math::{Quat, Vec3};
use concordia_material::MaterialProgram;
use concordia_material_graph::ShaderIn;
use concordia_render::shadow::CascadeSettings;
use concordia_render::vsm::ShadowTechnique;
use concordia_render::{Camera, DirectionalLight, Image, Msaa, Projection, Renderer, Tonemap};

const W: u32 = 240;
const H: u32 = 120;
/// World units across the image's height.
const ORTHO_H: f32 = 3.0;
/// The coloured tile's and the plain tile's x (world), each 2 wide.
const COLOURED_X: f32 = -1.2;
const PLAIN_X: f32 = 1.2;
const TILE: f32 = 2.0;

/// An unlit slab whose base colour is the vertex colour; `offset` adds a World Position Offset
/// of (1 − red) × (0, 0.3, 0).
fn vertex_colored(offset: bool) -> Material {
    let vertex = match offset {
        true => {
            r#""s": (op: "vector.split", inputs: {"v": Link("c", "out")}),
            "k": (op: "math.sub", inputs: {"a": Value(Float(1.0)), "b": Link("s", "x")}),
            "off": (op: "math.mul", inputs: {"a": Link("k", "out"), "b": Value(Vec3((0.0, 0.3, 0.0)))}),"#
        }
        false => "",
    };
    let drive = match offset {
        true => r#""vertex.world_position_offset": Link("off", "out"),"#,
        false => "",
    };
    read_material(&format!(
        r#"(
    nodes: {{ "surface": Slab((base_color: (1.0, 1.0, 1.0, 1.0))) }},
    root: "surface",
    unlit: true,
    max_world_position_offset: 1.0,
    shader: (
        nodes: {{ "c": (op: "input.vertex_color"), {vertex} }},
        drives: {{ "surface.base_color": Link("c", "out"), {drive} }},
    ),
)"#
    ))
    .expect("a vertex colour material")
}

/// The colour at local x in [-0.5, 0.5]: red rising and blue falling along x (linear, so the
/// rasterizer's interpolation is exact).
fn ramp(x: f32) -> [f32; 4] {
    let t = x + 0.5;
    [t, 0.2, 1.0 - t, 1.0]
}

/// The test grid (XY, facing +Z) with `color(x)` per vertex.
fn coloured(n: u32, color: impl Fn(f32) -> [f32; 4]) -> MeshData {
    let mut mesh = grid(n);
    mesh.colors = mesh.positions.iter().map(|p| color(p[0])).collect();
    mesh
}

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

fn put(s: &mut Scene, mesh: AssetRef, material: AssetRef, x: f32) {
    let id = s.entity(Vec3::new(x, 0.0, 0.0), Quat::IDENTITY, Vec3::splat(TILE));
    let renderer = MeshRenderer {
        mesh,
        material,
        cast_shadows: false,
        ..Default::default()
    };
    s.world.insert(id, renderer).unwrap();
}

/// The coloured `mesh` and a plain grid (no colours) side by side under `material`.
fn tiles(material: Material, mesh: MeshData) -> Scene {
    let mut s = Scene::new();
    let m = s.material("m", material);
    let coloured = s.assets.insert_mesh("coloured", mesh);
    let plain = s.assets.insert_mesh("plain", grid(4));
    put(&mut s, coloured, m.clone(), COLOURED_X);
    put(&mut s, plain, m, PLAIN_X);
    s.camera(Vec3::new(0.0, 0.0, 20.0), Vec3::ZERO, camera());
    s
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

/// The image column at world x.
fn column(x: f32) -> u32 {
    let world_w = ORTHO_H * W as f32 / H as f32;
    ((x / world_w + 0.5) * W as f32) as u32
}

/// The world x at the centre of image column `px`.
fn world_x(px: u32) -> f32 {
    let world_w = ORTHO_H * W as f32 / H as f32;
    (px as f32 + 0.5) / W as f32 * world_w - world_w / 2.0
}

/// What the CPU oracle shades with vertex colour `color` (unlit).
fn oracle(material: &Material, color: [f32; 4]) -> [f32; 3] {
    let program = MaterialProgram::compile(material).unwrap();
    let point = ShaderIn {
        normal: [0.0, 0.0, 1.0],
        view: [0.0, 0.0, 1.0],
        camera: [0.0, 0.0, 20.0],
        color,
        ..Default::default()
    };
    let shaded = program.driven(&point, &|_, _| [1.0; 4]).program.unlit();
    (shaded.color + shaded.emissive).to_array()
}

/// The coloured tile follows the oracle at columns across it, and the plain tile is white.
fn assert_shaded(name: &str, image: &Image, material: &Material) {
    for k in 1..8 {
        let x = COLOURED_X - TILE / 2.0 + TILE * k as f32 / 8.0;
        let px = column(x);
        let local = (world_x(px) - COLOURED_X) / TILE;
        let want = oracle(material, ramp(local));
        let got = pixel(image, px, H / 2);
        for c in 0..3 {
            let err = (f32::from(got[c]) - srgb(want[c])).abs();
            assert!(
                err <= 2.0,
                "{name}: column {px} channel {c}: got {got:?}, the oracle {want:?}"
            );
        }
    }
    let white = pixel(image, column(PLAIN_X), H / 2);
    assert!(
        white[..3].iter().all(|&c| c >= 253),
        "{name}: a mesh without colours reads white: {white:?}"
    );
}

#[test]
fn a_graph_reads_the_mesh_s_vertex_colour_and_white_without_one() {
    let Some(mut r) = renderer() else { return };
    let material = vertex_colored(false);
    let mut s = tiles(material.clone(), coloured(8, ramp));
    let image = s.render(&mut r, W, H);
    common::screenshot("21.13", "vertex_colour", &image);
    assert_shaded("m1", &image, &material);
}

/// The meshlet paths (mesh shaders and compute) draw the colours as the M1 path does.
#[test]
fn the_meshlet_paths_draw_vertex_colours_as_m1_does() {
    let Some(mut m1) = renderer() else { return };
    let material = vertex_colored(false);
    let want = tiles(material.clone(), coloured(8, ramp)).render(&mut m1, W, H);
    for mut r in meshlet_renderers() {
        let path = common::meshlet_path(&r);
        let mut s = tiles(material.clone(), with_meshlets(coloured(8, ramp)));
        let got = s.render(&mut r, W, H);
        common::screenshot("21.13", &format!("vertex_colour_{path:?}"), &got);
        assert_shaded(&format!("{path:?}"), &got, &material);
        let off = common::differing(&want, &got, 2);
        assert!(off < 40, "{path:?}: {off} px differ from M1");
    }
}

/// Mean row of the pixels `keep` selects.
fn mean_y(image: &Image, keep: impl Fn([u8; 4]) -> bool) -> f32 {
    let rows: Vec<u32> = (0..image.height)
        .flat_map(|y| (0..image.width).map(move |x| (x, y)))
        .filter(|&(x, y)| keep(pixel(image, x, y)))
        .map(|(_, y)| y)
        .collect();
    assert!(!rows.is_empty(), "the pixels are drawn");
    rows.iter().sum::<u32>() as f32 / rows.len() as f32
}

/// The vertex stage reads the colour: a blue mesh (red 0) moves up by the offset, a plain one
/// (white, red 1) stays, as the CPU oracle offsets them.
#[test]
fn the_vertex_stage_reads_the_vertex_colour() {
    let Some(mut r) = renderer() else { return };
    let blue = |_: f32| [0.0, 0.0, 1.0, 1.0];
    let still = tiles(vertex_colored(false), coloured(4, blue)).render(&mut r, W, H);
    let moved_material = vertex_colored(true);
    let moved = tiles(moved_material.clone(), coloured(4, blue)).render(&mut r, W, H);
    common::screenshot("21.13", "vertex_colour_offset", &moved);
    let is_blue = |p: [u8; 4]| p[2] > 200 && p[0] < 40;
    let is_white = |p: [u8; 4]| p[..3].iter().all(|&c| c > 240);
    let px_per_metre = H as f32 / ORTHO_H;
    let lift = mean_y(&still, is_blue) - mean_y(&moved, is_blue);
    assert!(
        (lift - 0.3 * px_per_metre).abs() < 1.0,
        "the blue mesh rose 0.3 m: {lift} px"
    );
    let drift = (mean_y(&still, is_white) - mean_y(&moved, is_white)).abs();
    assert!(drift < 0.5, "the white mesh stayed: {drift} px");
    let program = MaterialProgram::compile(&moved_material).unwrap();
    let at = |color| ShaderIn {
        color,
        ..Default::default()
    };
    assert_eq!(
        program.world_position_offset(&at([0.0, 0.0, 1.0, 1.0])),
        Some([0.0, 0.3, 0.0])
    );
    assert_eq!(
        program.world_position_offset(&at([1.0; 4])),
        Some([0.0, 0.0, 0.0])
    );
}

/// A cut-out plane whose vertex alpha is `alpha` hovering over a floor under the sun (casting when
/// `casts`).
fn shadow_scene(alpha: f32, casts: bool) -> Scene {
    let mut s = Scene::new();
    let floor = s.material(
        "floor",
        read_material(
            r#"(nodes: { "surface": Slab((base_color: (0.7, 0.7, 0.7, 1.0), roughness: 0.9)) }, root: "surface")"#,
        )
        .unwrap(),
    );
    let plane: AssetRef = "builtin:mesh/plane".parse().unwrap();
    let id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(14.0));
    s.world
        .insert(
            id,
            MeshRenderer {
                mesh: plane,
                material: floor,
                cast_shadows: true,
                ..Default::default()
            },
        )
        .unwrap();
    let cut = read_material(
        r#"(
    nodes: { "surface": Slab((base_color: (0.2, 0.6, 0.2, 1.0), roughness: 0.9)) },
    root: "surface",
    alpha_mode: Mask(cutoff: 0.5),
    shader: (
        nodes: { "c": (op: "input.vertex_color") },
        drives: { "surface.base_color": Link("c", "out") },
    ),
)"#,
    )
    .unwrap();
    let cut = s.material("cut", cut);
    let mut leaf = concordia_assets::shapes::plane([1.0, 1.0]);
    leaf.colors = vec![[0.2, 0.6, 0.2, alpha]; leaf.positions.len()];
    // Named by its alpha: the renderer keeps meshes by reference.
    let leaf = s.assets.insert_mesh(&format!("leaf{alpha}"), leaf);
    let id = s.entity(Vec3::new(0.0, 1.5, 0.0), Quat::IDENTITY, Vec3::splat(1.6));
    s.world
        .insert(
            id,
            MeshRenderer {
                mesh: leaf,
                material: cut,
                cast_shadows: casts,
                ..Default::default()
            },
        )
        .unwrap();
    let sun = Vec3::new(0.15, -1.0, -0.35);
    let id = s.entity(
        Vec3::ZERO,
        Quat::from_rotation_arc(Vec3::NEG_Z, sun.normalize()),
        Vec3::ONE,
    );
    let light = DirectionalLight {
        color: [1.0; 3],
        illuminance_lux: 50_000.0,
        shadows: Some(CascadeSettings {
            cascades: 2,
            resolution: 1024,
            ..CascadeSettings::default()
        }),
        ..Default::default()
    };
    s.world.insert(id, light).unwrap();
    let camera = Camera {
        projection: Projection::default(),
        msaa: Msaa::Off,
        tonemap: Tonemap::Linear,
        ..Camera::reference()
    };
    s.camera(Vec3::new(0.0, 9.0, 7.0), Vec3::ZERO, camera);
    s
}

/// Pixels where `shadowed` is darker than `lit`.
fn darker(lit: &Image, shadowed: &Image) -> usize {
    lit.rgba
        .chunks(4)
        .zip(shadowed.rgba.chunks(4))
        .filter(|(a, b)| i32::from(b[0]) + 25 < i32::from(a[0]))
        .count()
}

/// A cut-out caster's shadow follows its vertex alpha through both shadow techniques: opaque
/// vertices cast, transparent ones don't.
#[test]
fn cut_out_casters_read_the_vertex_alpha() {
    for technique in [ShadowTechnique::csm, ShadowTechnique::vsm] {
        let Some(mut r) = renderer() else { return };
        r.set_shadows(technique);
        let frame = |r: &mut Renderer, alpha: f32, casts: bool| {
            shadow_scene(alpha, casts).render(r, 320, 240)
        };
        let opaque = frame(&mut r, 1.0, true);
        let opaque_lit = frame(&mut r, 1.0, false);
        let clear = frame(&mut r, 0.0, true);
        let clear_lit = frame(&mut r, 0.0, false);
        if r.stats().shadows.technique != technique {
            eprintln!("{technique:?} not supported here; skipped");
            continue;
        }
        let name = format!("{technique:?}").to_lowercase();
        common::screenshot("21.13", &format!("vertex_alpha_{name}"), &opaque);
        let cast = darker(&opaque_lit, &opaque);
        let none = darker(&clear_lit, &clear);
        assert!(
            cast > 150,
            "{technique:?}: opaque vertices cast ({cast} px)"
        );
        assert!(
            none < 20,
            "{technique:?}: clear vertices cut out ({none} px)"
        );
    }
}
