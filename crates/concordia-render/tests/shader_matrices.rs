//! The instance's and the camera's matrices and the viewport in materials (M21): a shader graph
//! reads each drawn instance's world matrix (Unreal's ObjectPositionWS and Transform nodes), the
//! camera's view and the image's size in the forward pass (both raster paths) and in the vertex
//! stage, as the CPU oracle does.

mod common;

use common::{Scene, grid, meshlet_renderers, pixel, renderer, with_meshlets};
use concordia_assets::{AssetRef, Material, MeshRenderer, read_material};
use concordia_core::math::{Quat, Vec3};
use concordia_material::MaterialProgram;
use concordia_material_graph::ShaderIn;
use concordia_render::{Camera, Image, Msaa, Projection, Tonemap};

const W: u32 = 240;
const H: u32 = 120;
/// World units across the image's height.
const ORTHO_H: f32 = 3.0;
/// The two tiles' x (world), each 2 wide.
const LEFT_X: f32 = -1.2;
const RIGHT_X: f32 = 1.2;
const TILE: f32 = 2.0;
/// The camera's distance from the tiles (it looks down −z).
const EYE_Z: f32 = 20.0;

/// An unlit slab whose base colour is node `out` of `nodes`, plus `extra` drives.
fn material(nodes: &str, extra: &str) -> Material {
    read_material(&format!(
        r#"(
    nodes: {{ "surface": Slab((base_color: (1.0, 1.0, 1.0, 1.0))) }},
    root: "surface",
    unlit: true,
    max_world_position_offset: 1.0,
    shader: (
        nodes: {{ {nodes} }},
        drives: {{ "surface.base_color": Link("out", "out"), {extra} }},
    ),
)"#
    ))
    .expect("a context material")
}

/// The object's origin × 0.25 + 0.5.
fn object_position() -> Material {
    material(
        r#""p": (op: "input.object_world_position"),
           "q": (op: "math.mul", inputs: {"a": Link("p", "out"), "b": Value(Float(0.25))}),
           "out": (op: "math.add", inputs: {"a": Link("q", "out"), "b": Value(Float(0.5))}),"#,
        "",
    )
}

/// Object x × 0.2 in the world, + 0.5.
fn object_axis() -> Material {
    material(
        r#""d": (op: "transform.object_to_world_vector", inputs: {"value": Value(Vec3((0.2, 0.0, 0.0)))}),
           "out": (op: "math.add", inputs: {"a": Link("d", "out"), "b": Value(Float(0.5))}),"#,
        "",
    )
}

/// (viewport width ÷ 480, the surface's view depth ÷ 40, −the camera's forward z).
fn camera_inputs() -> Material {
    material(
        r#""size": (op: "input.view_size"),
           "s": (op: "vector.split", inputs: {"v": Link("size", "out")}),
           "v": (op: "transform.world_to_view"),
           "vs": (op: "vector.split", inputs: {"v": Link("v", "out")}),
           "f": (op: "input.camera_direction"),
           "fs": (op: "vector.split", inputs: {"v": Link("f", "out")}),
           "x": (op: "math.mul", inputs: {"a": Link("s", "x"), "b": Value(Float(0.0020833333))}),
           "y": (op: "math.mul", inputs: {"a": Link("vs", "z"), "b": Value(Float(-0.025))}),
           "z": (op: "math.mul", inputs: {"a": Link("fs", "z"), "b": Value(Float(-1.0))}),
           "c": (op: "vector.combine", inputs: {"x": Link("x", "out"), "y": Link("y", "out"), "z": Link("z", "out"), "w": Value(Float(1.0))}),
               "out": (op: "math.add", inputs: {"a": Link("c", "xyzw"), "b": Value(Float(0.0))}),"#,
        "",
    )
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

fn put(s: &mut Scene, mesh: AssetRef, material: AssetRef, x: f32, turn: Quat) {
    let id = s.entity(Vec3::new(x, 0.0, 0.0), turn, Vec3::splat(TILE));
    let renderer = MeshRenderer {
        mesh,
        material,
        cast_shadows: false,
        ..Default::default()
    };
    s.world.insert(id, renderer).unwrap();
}

/// Two grid tiles under `material`: the left one as is, the right one turned 90° about z.
fn tiles(material: Material, meshlets: bool) -> Scene {
    let mut s = Scene::new();
    let m = s.material("m", material);
    let mesh = if meshlets {
        with_meshlets(grid(4))
    } else {
        grid(4)
    };
    let mesh = s.assets.insert_mesh(&format!("tile{meshlets}"), mesh);
    put(&mut s, mesh.clone(), m.clone(), LEFT_X, Quat::IDENTITY);
    let turned = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    put(&mut s, mesh, m, RIGHT_X, turned);
    s.camera(Vec3::new(0.0, 0.0, EYE_Z), Vec3::ZERO, camera());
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

/// The tile at `x`, turned by `turn`, seen by the camera: what the CPU oracle reads there.
fn point(x: f32, turn: Quat) -> ShaderIn {
    use concordia_core::math::{Mat3, Mat4};
    let model = Mat4::from_scale_rotation_translation(Vec3::splat(TILE), turn, Vec3::X * x);
    let inv_view = Mat4::from_translation(Vec3::Z * EYE_Z);
    ShaderIn {
        world: [x, 0.0, 0.0],
        normal: [0.0, 0.0, 1.0],
        view: [0.0, 0.0, 1.0],
        camera: [0.0, 0.0, EYE_Z],
        model: model.to_cols_array_2d(),
        model_normal: Mat3::from_mat4(model)
            .inverse()
            .transpose()
            .to_cols_array_2d(),
        view_matrix: inv_view.inverse().to_cols_array_2d(),
        inv_view_matrix: inv_view.to_cols_array_2d(),
        viewport: [W as f32, H as f32],
        ..Default::default()
    }
}

/// What the CPU oracle shades at `at` (unlit).
fn oracle(material: &Material, at: &ShaderIn) -> [f32; 3] {
    let program = MaterialProgram::compile(material).unwrap();
    let shaded = program.driven(at, &|_, _| [1.0; 4]).program.unlit();
    (shaded.color + shaded.emissive).to_array()
}

/// Each tile's centre shows the oracle's colour for its instance, and the oracle's colour is `want`.
fn assert_tiles(name: &str, image: &Image, material: &Material, want: [[f32; 3]; 2]) {
    let turned = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    for ((x, turn), want) in [(LEFT_X, Quat::IDENTITY), (RIGHT_X, turned)]
        .into_iter()
        .zip(want)
    {
        let shaded = oracle(material, &point(x, turn));
        for c in 0..3 {
            assert!(
                (shaded[c] - want[c]).abs() < 1e-4,
                "{name}: the oracle at x = {x}: {shaded:?}, not {want:?}"
            );
        }
        let got = pixel(image, column(x), H / 2);
        for c in 0..3 {
            let err = (f32::from(got[c]) - srgb(want[c])).abs();
            assert!(
                err <= 2.0,
                "{name}: the tile at x = {x}, channel {c}: got {got:?}, the oracle {want:?}"
            );
        }
    }
}

/// The three materials and what each tile shows under them.
fn cases() -> [(&'static str, Material, [[f32; 3]; 2]); 3] {
    [
        (
            "object_position",
            object_position(),
            [[0.2, 0.5, 0.5], [0.8, 0.5, 0.5]],
        ),
        (
            "object_axis",
            object_axis(),
            [[0.9, 0.5, 0.5], [0.5, 0.9, 0.5]],
        ),
        (
            "camera_inputs",
            camera_inputs(),
            [[0.5, 0.5, 1.0], [0.5, 0.5, 1.0]],
        ),
    ]
}

/// Each instance's matrix, the camera's view and the viewport reach the graph, as the oracle reads
/// them.
#[test]
fn a_graph_reads_the_instance_s_and_the_camera_s_matrices() {
    let Some(mut r) = renderer() else { return };
    for (name, material, want) in cases() {
        let image = tiles(material.clone(), false).render(&mut r, W, H);
        common::screenshot("21", &format!("matrices_{name}"), &image);
        assert_tiles(name, &image, &material, want);
    }
}

/// The meshlet paths (mesh shaders and compute) read them as the M1 path does.
#[test]
fn the_meshlet_paths_read_the_matrices_as_m1_does() {
    for mut r in meshlet_renderers() {
        let path = common::meshlet_path(&r);
        for (name, material, want) in cases() {
            let image = tiles(material.clone(), true).render(&mut r, W, H);
            assert_tiles(&format!("{path:?} {name}"), &image, &material, want);
        }
    }
}

/// The vertex stage reads the instance's matrix: an offset of object x × 0.1 moves the plain tile
/// 0.2 m right (its scale) and the turned one 0.2 m up (its turn), as the oracle offsets them.
#[test]
fn the_vertex_stage_reads_the_instance_s_matrix() {
    let Some(mut r) = renderer() else { return };
    let white = material(r#""out": (op: "input.vertex_color"),"#, "");
    let moving = material(
        r#""out": (op: "input.vertex_color"),
           "off": (op: "transform.object_to_world_vector", inputs: {"value": Value(Vec3((0.1, 0.0, 0.0)))}),"#,
        r#""vertex.world_position_offset": Link("off", "out"),"#,
    );
    let still = tiles(white, false).render(&mut r, W, H);
    let moved = tiles(moving.clone(), false).render(&mut r, W, H);
    common::screenshot("21", "matrices_offset", &moved);
    let px_per_metre = H as f32 / ORTHO_H;
    let left = |x: u32| x < W / 2;
    let is_white = |p: [u8; 4]| p[..3].iter().all(|&c| c > 240);
    let in_half = |img: &Image, right: bool| {
        let cols: Vec<(u32, u32)> = (0..img.height)
            .flat_map(|y| (0..img.width).map(move |x| (x, y)))
            .filter(|&(x, y)| left(x) != right && is_white(pixel(img, x, y)))
            .collect();
        assert!(!cols.is_empty(), "the tile is drawn");
        let n = cols.len() as f32;
        (
            cols.iter().map(|c| c.0).sum::<u32>() as f32 / n,
            cols.iter().map(|c| c.1).sum::<u32>() as f32 / n,
        )
    };
    let (sx, _) = in_half(&still, false);
    let (mx, _) = in_half(&moved, false);
    assert!(
        (mx - sx - 0.2 * px_per_metre).abs() < 1.0,
        "the plain tile moved 0.2 m right: {} px",
        mx - sx
    );
    let (_, sy) = in_half(&still, true);
    let (_, my) = in_half(&moved, true);
    assert!(
        (sy - my - 0.2 * px_per_metre).abs() < 1.0,
        "the turned tile moved 0.2 m up: {} px",
        sy - my
    );
    let program = MaterialProgram::compile(&moving).unwrap();
    let turned = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    let off = program
        .world_position_offset(&point(RIGHT_X, turned))
        .unwrap();
    assert!(
        (off[0]).abs() < 1e-5 && (off[1] - 0.2).abs() < 1e-5,
        "{off:?}"
    );
}
