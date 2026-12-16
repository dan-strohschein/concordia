//! A translucent material's depth pre-pass (M21 21.50, ADR-0485; Godot's `depth_prepass_alpha`,
//! Unreal's translucent "Output Depth and Velocity"): its pixels at least `PREPASS_ALPHA` opaque
//! write depth just before it blends, so the mesh sorts against itself. One mesh holds a red
//! quad in front, drawn first, and a blue quad behind it: blended alone the later blue covers
//! the red where they overlap; with the pre-pass the red stays in front. Pixels too clear for
//! the pre-pass write no depth, so a half-clear mesh blends as it would without it.

mod common;

use common::{Scene, pixel, renderer};
use concordia_assets::{AssetRef, DepthWrite, Material, MeshData, MeshRenderer, read_material};
use concordia_core::math::{Quat, Vec3};
use concordia_render::{Camera, Image, Msaa, Projection, Renderer, Tonemap};

const W: u32 = 160;
const H: u32 = 120;

/// An unlit blended material coloured by the vertex colour (alpha included).
fn tinted(depth_write: DepthWrite) -> Material {
    let mut m = read_material(
        r#"(
    nodes: { "surface": Slab(()) },
    root: "surface",
    unlit: true,
    alpha_mode: Blend,
    shader: (
        nodes: { "c": (op: "input.vertex_color") },
        drives: { "surface.base_color": Link("c", "out") },
    ),
)"#,
    )
    .expect("a vertex-tinted material");
    m.depth_write = depth_write;
    m
}

/// A quad over x in `[x0, x1]` at depth `z`, facing +Z, coloured `color`.
fn quad(m: &mut MeshData, (x0, x1): (f32, f32), z: f32, color: [f32; 4]) {
    let base = m.positions.len() as u32;
    for (x, y) in [(x0, -0.5), (x1, -0.5), (x1, 0.5), (x0, 0.5)] {
        m.positions.push([x, y, z]);
        m.normals.push([0.0, 0.0, 1.0]);
        m.tangents.push([1.0, 0.0, 0.0, 1.0]);
        m.uv0.push([0.0, 0.0]);
        m.colors.push(color);
    }
    m.indices
        .extend([0, 1, 2, 0, 2, 3].into_iter().map(|i| base + i));
}

/// Red in front (first in index order), blue behind, overlapping in the middle.
fn crossed(alpha: f32) -> MeshData {
    let mut m = MeshData::default();
    quad(&mut m, (-0.5, 0.2), 0.2, [1.0, 0.0, 0.0, alpha]);
    quad(&mut m, (-0.2, 0.5), -0.2, [0.0, 0.0, 1.0, alpha]);
    m.aabb = MeshData::compute_aabb(&m.positions);
    m
}

fn draw(r: &mut Renderer, depth_write: DepthWrite, alpha: f32) -> Image {
    let mut s = Scene::new();
    let material: AssetRef = s.material("tinted", tinted(depth_write));
    let mesh = s.assets.insert_mesh("crossed", crossed(alpha));
    let id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::splat(2.0));
    let renderer = MeshRenderer {
        mesh,
        material,
        cast_shadows: false,
        ..Default::default()
    };
    s.world.insert(id, renderer).unwrap();
    let camera = Camera {
        projection: Projection::Orthographic {
            height: 3.0,
            near: 0.1,
            far: 100.0,
        },
        msaa: Msaa::Off,
        tonemap: Tonemap::Linear,
        exposure_ev100: 0.0,
        ..Camera::reference()
    };
    s.camera(Vec3::new(0.0, 0.0, 20.0), Vec3::ZERO, camera);
    let image = s.render(r, W, H);
    common::screenshot("21.50", &format!("prepass_{depth_write:?}_{alpha}"), &image);
    image
}

#[test]
fn a_depth_prepass_keeps_a_translucent_mesh_s_front_in_front() {
    let Some(mut r) = renderer() else { return };
    let middle = |image: &Image| pixel(image, W / 2, H / 2);
    let blended = middle(&draw(&mut r, DepthWrite::Auto, 1.0));
    assert!(
        blended[2] > 200 && blended[0] < 40,
        "without a pre-pass the later blue covers: {blended:?}"
    );
    let prepassed = middle(&draw(&mut r, DepthWrite::Prepass, 1.0));
    assert!(
        prepassed[0] > 200 && prepassed[2] < 40,
        "with it the front red stays in front: {prepassed:?}"
    );
}

#[test]
fn pixels_too_clear_for_the_prepass_blend_as_without_it() {
    let Some(mut r) = renderer() else { return };
    let without = draw(&mut r, DepthWrite::Auto, 0.5);
    let with = draw(&mut r, DepthWrite::Prepass, 0.5);
    let off = common::differing(&without, &with, 1);
    assert_eq!(off, 0, "{off} px differ");
}

#[test]
fn a_prepass_material_writes_depth_only_in_its_prepass() {
    let blended = tinted(DepthWrite::Prepass);
    assert!(blended.depth_prepass());
    assert!(!blended.writes_depth(), "the blended draw writes none");
    let opaque = Material {
        alpha_mode: concordia_assets::AlphaMode::Opaque,
        ..blended
    };
    assert!(!opaque.depth_prepass());
    assert!(opaque.writes_depth(), "an opaque surface writes as Auto");
}
