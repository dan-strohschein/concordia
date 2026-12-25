//! Decals (M21 21.18; Unreal's deferred decals applied as clustered forward decals, as in id's
//! Doom 2016 talk): a `Decal` box projects its Decal-domain material onto the surfaces inside it
//! in the forward pass (both raster paths), lowest order first, fading with the angle, its
//! height and distance, as the CPU oracle (`DecalProjector`, `DecalLayer`) does.

mod common;

use common::{Scene, grid, meshlet_renderers, pixel, renderer, with_meshlets};
use concordia_assets::{
    AssetRef, Material, MeshRenderer, TextureData, TextureFormat, read_material,
};
use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, Quat, Vec3};
use concordia_material::{DecalLayer, MaterialProgram};
use concordia_render::{Camera, Decal, Image, Msaa, NoDecals, Projection, Tonemap, ViewMode};
use concordia_render_types::DecalProjector;

const W: u32 = 240;
const H: u32 = 120;
/// World units across the image's height (the image is 6 × 3 world units).
const ORTHO_H: f32 = 3.0;
/// The receiver's grey.
const GREY: f32 = 0.5;
/// Where the camera is.
const EYE: Vec3 = Vec3::new(0.0, 0.0, 20.0);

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

/// An unlit grey receiver, so the image shows its base colour.
fn receiver() -> Material {
    read_material(&format!(
        r#"(nodes: {{ "s": Slab((base_color: ({GREY}, {GREY}, {GREY}, 1.0))) }}, root: "s", unlit: true)"#
    ))
    .unwrap()
}

/// A Decal-domain material of one colour.
fn decal_material(rgb: [f32; 3]) -> Material {
    let [r, g, b] = rgb;
    read_material(&format!(
        r#"(domain: Decal, nodes: {{ "d": Slab((base_color: ({r}, {g}, {b}, 1.0))) }}, root: "d")"#
    ))
    .unwrap()
}

/// The 6 × 3 receiver plane facing +Z at the origin, plus the camera; `decals` off when false.
fn stage(decals: bool, mesh: concordia_assets::MeshData) -> (Scene, EntityId) {
    let mut s = Scene::new();
    let m = s.material("receiver", receiver());
    let plane = s.assets.insert_mesh("plane", mesh);
    let id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::new(6.0, 3.0, 1.0));
    let r = MeshRenderer {
        mesh: plane,
        material: m,
        cast_shadows: false,
        ..Default::default()
    };
    s.world.insert(id, r).unwrap();
    if !decals {
        s.world.insert(id, NoDecals {}).unwrap();
    }
    s.camera(EYE, Vec3::ZERO, camera());
    (s, id)
}

/// The rotation that projects a decal along −Z (its +Y up the +Z axis), tilted by `tilt` radians
/// about X.
fn facing(tilt: f32) -> Quat {
    Quat::from_rotation_x(std::f32::consts::FRAC_PI_2 + tilt)
}

/// A decal of `material` at `at` turned by `rotation`, with no height fades.
fn place(s: &mut Scene, material: &AssetRef, at: Vec3, rotation: Quat, decal: Decal) -> Decal {
    let id = s.entity(at, rotation, Vec3::ONE);
    let decal = Decal {
        material: material.clone(),
        ..decal
    };
    s.world.insert(id, decal.clone()).unwrap();
    decal
}

fn flat(size: [f32; 3]) -> Decal {
    Decal {
        size,
        upper_fade: 0.0,
        lower_fade: 0.0,
        ..Decal::default()
    }
}

/// The image column and row of world point `p` on the plane.
fn px(p: Vec3) -> (u32, u32) {
    let world_w = ORTHO_H * W as f32 / H as f32;
    let x = ((p.x / world_w + 0.5) * W as f32) as u32;
    let y = ((0.5 - p.y / ORTHO_H) * H as f32) as u32;
    (x, y)
}

/// Linear to the 8-bit sRGB the output stores.
fn srgb(linear: f32) -> f32 {
    let c = linear.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        12.92 * c
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    s * 255.0
}

/// What the oracle shows at plane point `p` under `decals` (in order; unlit).
fn oracle(p: Vec3, decals: &[(Mat4, &Decal, &Material)]) -> [f32; 3] {
    let mut program = MaterialProgram::compile(&receiver()).unwrap();
    for (world, d, m) in decals {
        let projector = DecalProjector::new(*world, d).unwrap();
        let Some(local) = projector.local(p) else {
            continue;
        };
        let fade = projector.fade(local, Vec3::Z, EYE);
        let decal_program = MaterialProgram::compile(m).unwrap();
        let layer = DecalLayer::of(
            &decal_program,
            &|_| None,
            d.modulate,
            d.emission_energy,
            &|tn| projector.normal(tn),
        )
        .unwrap();
        program = program.decaled(&layer, fade, d.albedo_mix);
    }
    let shaded = program.unlit();
    (shaded.color + shaded.emissive).to_array()
}

fn assert_near(name: &str, image: &Image, p: Vec3, want: [f32; 3]) {
    let (x, y) = px(p);
    let got = pixel(image, x, y);
    for c in 0..3 {
        let err = (f32::from(got[c]) - srgb(want[c])).abs();
        assert!(
            err <= 2.0,
            "{name}: at {p} ({x}, {y}) channel {c}: got {got:?}, the oracle {want:?}"
        );
    }
}

/// A full-strength decal on the left, one fading towards its bottom face on the right.
fn two_decals(s: &mut Scene) -> Vec<(Mat4, Decal, Material)> {
    let red = decal_material([1.0, 0.0, 0.0]);
    let green = decal_material([0.0, 1.0, 0.0]);
    let red_ref = s.material("red", red.clone());
    let green_ref = s.material("green", green.clone());
    let left = Vec3::new(-1.5, 0.0, 0.0);
    let full = place(s, &red_ref, left, facing(0.0), flat([2.0, 1.0, 2.0]));
    // The plane is 0.1 above the box's bottom: 1/3 of the way through a 0.3 lower fade.
    let right = Vec3::new(1.5, 0.0, 0.4);
    let fading = Decal {
        lower_fade: 0.3,
        albedo_mix: 0.8,
        ..flat([2.0, 1.0, 2.0])
    };
    let fading = place(s, &green_ref, right, facing(0.0), fading);
    vec![
        (
            Mat4::from_rotation_translation(facing(0.0), left),
            full,
            red,
        ),
        (
            Mat4::from_rotation_translation(facing(0.0), right),
            fading,
            green,
        ),
    ]
}

fn assert_two_decals(name: &str, image: &Image, decals: &[(Mat4, Decal, Material)]) {
    let refs: Vec<_> = decals.iter().map(|(w, d, m)| (*w, d, m)).collect();
    for p in [
        Vec3::new(-1.5, 0.0, 0.0),
        Vec3::new(-1.9, 0.5, 0.0),
        Vec3::new(1.5, 0.0, 0.0),
        Vec3::new(1.2, -0.6, 0.0),
        Vec3::new(0.0, 1.2, 0.0),
        Vec3::new(0.0, 0.0, 0.0),
    ] {
        assert_near(name, image, p, oracle(p, &refs));
    }
    let outside = oracle(Vec3::new(0.0, 1.2, 0.0), &refs);
    assert_eq!(outside, [GREY; 3], "outside both boxes is the receiver");
    let faded = oracle(Vec3::new(1.5, 0.0, 0.0), &refs);
    assert!(faded[1] > GREY && faded[1] < 0.9, "partly faded: {faded:?}");
}

#[test]
fn a_decal_colours_the_plane_as_the_oracle_does() {
    let Some(mut r) = renderer() else { return };
    let (mut s, _) = stage(true, grid(4));
    let decals = two_decals(&mut s);
    let image = s.render(&mut r, W, H);
    common::screenshot("21.18", "decals", &image);
    assert_two_decals("m1", &image, &decals);
    assert_eq!(r.stats().decals, 2);
}

/// The meshlet paths (mesh shaders and compute) apply decals as the M1 path does.
#[test]
fn the_meshlet_paths_apply_decals_as_m1_does() {
    let Some(mut m1) = renderer() else { return };
    let (mut want_scene, _) = stage(true, grid(4));
    two_decals(&mut want_scene);
    let want = want_scene.render(&mut m1, W, H);
    for mut r in meshlet_renderers() {
        let path = common::meshlet_path(&r);
        let (mut s, _) = stage(true, with_meshlets(grid(4)));
        let decals = two_decals(&mut s);
        let got = s.render(&mut r, W, H);
        common::screenshot("21.18", &format!("decals_{path:?}"), &got);
        assert_two_decals(&format!("{path:?}"), &got, &decals);
        let off = common::differing(&want, &got, 2);
        assert!(off < 40, "{path:?}: {off} px differ from M1");
    }
}

#[test]
fn a_mesh_with_no_decals_is_left_alone() {
    let Some(mut r) = renderer() else { return };
    let (mut s, _) = stage(false, grid(4));
    two_decals(&mut s);
    let image = s.render(&mut r, W, H);
    for p in [Vec3::new(-1.5, 0.0, 0.0), Vec3::new(1.5, 0.0, 0.0)] {
        assert_near("NoDecals", &image, p, [GREY; 3]);
    }
}

/// Overlapping decals apply lowest `sort_order` first, whatever order they were made in.
#[test]
fn overlapping_decals_apply_in_sort_order() {
    let Some(mut r) = renderer() else { return };
    for (red_order, blue_order) in [(1, 0), (0, 1)] {
        let (mut s, _) = stage(true, grid(4));
        let red = s.material("red", decal_material([1.0, 0.0, 0.0]));
        let blue = s.material("blue", decal_material([0.0, 0.0, 1.0]));
        let at = Vec3::ZERO;
        let decal = |order| Decal {
            sort_order: order,
            ..flat([2.0, 1.0, 2.0])
        };
        place(&mut s, &red, at, facing(0.0), decal(red_order));
        place(&mut s, &blue, at, facing(0.0), decal(blue_order));
        let image = s.render(&mut r, W, H);
        let want = if red_order > blue_order {
            [1.0, 0.0, 0.0]
        } else {
            [0.0, 0.0, 1.0]
        };
        assert_near(
            &format!("red {red_order}, blue {blue_order}"),
            &image,
            at,
            want,
        );
    }
}

/// `normal_fade` fades a decal on surfaces turned from its projection axis: at 41.4° from the
/// axis (cos = 0.75) a fade of 0.5 leaves half the decal, and past 60° (cos < 0.5) none.
#[test]
fn the_angle_fade_follows_the_projection_axis() {
    let Some(mut r) = renderer() else { return };
    let (mut s, _) = stage(true, grid(4));
    let red_m = decal_material([1.0, 0.0, 0.0]);
    let red = s.material("red", red_m.clone());
    let half = 0.75_f32.acos();
    let decal = Decal {
        normal_fade: 0.5,
        ..flat([2.0, 1.0, 2.0])
    };
    let left = Vec3::new(-1.5, 0.0, 0.0);
    let right = Vec3::new(1.5, 0.0, 0.0);
    let a = place(&mut s, &red, left, facing(half), decal.clone());
    let b = place(&mut s, &red, right, facing(1.1), decal);
    let image = s.render(&mut r, W, H);
    common::screenshot("21.18", "angle_fade", &image);
    let wa = Mat4::from_rotation_translation(facing(half), left);
    let want = oracle(left, &[(wa, &a, &red_m)]);
    assert!((want[0] - 0.75).abs() < 0.01, "half faded: {want:?}");
    assert_near("41.4°", &image, left, want);
    let wb = Mat4::from_rotation_translation(facing(1.1), right);
    assert_eq!(oracle(right, &[(wb, &b, &red_m)]), [GREY; 3]);
    assert_near("63°", &image, right, [GREY; 3]);
}

/// A decal's normal map bends the surface's normal (the `normals` view) as the oracle's
/// `DecalLayer::normal_over` does, in the decal's tangent frame.
#[test]
fn a_decal_normal_map_bends_the_surface_normal() {
    let Some(mut r) = renderer() else { return };
    let (mut s, plane) = stage(true, grid(4));
    // The `normals` view shows a lit surface's normal (an unlit one shows its colour).
    let mut lit = receiver();
    lit.unlit = false;
    let lit = s.material("lit", lit);
    let mut renderer_of = s.world.get::<MeshRenderer>(plane).unwrap().clone();
    renderer_of.material = lit;
    s.world.insert(plane, renderer_of).unwrap();
    // Tangent-space normal (0.6, 0, 0.8), linear.
    let tn = [0.6_f32, 0.0, 0.8];
    let byte = |v: f32| ((v * 0.5 + 0.5) * 255.0).round() as u8;
    let texture = TextureData {
        width: 4,
        height: 4,
        format: TextureFormat::Rgba8Linear,
        mips: vec![[byte(tn[0]), byte(tn[1]), byte(tn[2]), 255].repeat(16)],
    };
    let t = s.assets.insert_texture("bumps", texture);
    let mut m = decal_material([1.0, 1.0, 1.0]);
    if let concordia_assets::MaterialNode::Slab(slab) = m.nodes.get_mut("d").unwrap() {
        slab.normal_texture = Some(t);
    }
    m.validate().unwrap();
    let mref = s.material("bumpy", m);
    let at = Vec3::new(-1.5, 0.0, 0.0);
    let d = place(&mut s, &mref, at, facing(0.0), flat([2.0, 1.0, 2.0]));
    let image = s.render_mode(&mut r, W, H, ViewMode::normals);
    common::screenshot("21.18", "normals", &image);
    let projector =
        DecalProjector::new(Mat4::from_rotation_translation(facing(0.0), at), &d).unwrap();
    let decoded = Vec3::from_array(tn.map(|v| f32::from(byte(v)) / 255.0 * 2.0 - 1.0));
    let want = Vec3::Z.lerp(projector.normal(decoded), 1.0).normalize();
    let (x, y) = px(at);
    let got = pixel(&image, x, y);
    let linear = |b: u8| {
        let s = f32::from(b) / 255.0;
        if s <= 0.04045 {
            s / 12.92
        } else {
            ((s + 0.055) / 1.055).powf(2.4)
        }
    };
    let n = Vec3::new(linear(got[0]), linear(got[1]), linear(got[2])) * 2.0 - 1.0;
    let angle = n.normalize().dot(want).clamp(-1.0, 1.0).acos().to_degrees();
    assert!(
        angle < 3.0,
        "normal {n} against the oracle's {want}: {angle}°"
    );
    assert!(
        want.x > 0.5,
        "the map tilts it along the decal's U (+X): {want}"
    );
    let (cx, cy) = px(Vec3::new(1.5, 0.0, 0.0));
    let flat_n = pixel(&image, cx, cy);
    let n = Vec3::new(linear(flat_n[0]), linear(flat_n[1]), linear(flat_n[2])) * 2.0 - 1.0;
    assert!(
        n.normalize().dot(Vec3::Z) > 0.999,
        "outside it stays +Z: {n}"
    );
}

/// A decal pays only where it is: a frame without decals records no decal clustering, and one
/// with many decals stacked in one cluster draws within a bound of the frame without (release).
#[test]
#[cfg_attr(debug_assertions, ignore = "release only: just perf-smoke")]
fn perf_smoke_many_decals_in_one_cluster_stay_bounded() {
    let Some(mut r) = renderer() else { return };
    if !r.device().caps().timestamp_granularity.times_passes() {
        return;
    }
    r.set_perf_mode(true);
    let (mut none, _) = stage(true, grid(4));
    let without = common::median_pass_times(&mut r, &mut none, (1280, 720), 40);
    assert_eq!(r.stats().decals, 0);
    let (mut many, _) = stage(true, grid(4));
    let red = many.material("red", decal_material([1.0, 0.0, 0.0]));
    for k in 0..128 {
        let decal = Decal {
            sort_order: k,
            albedo_mix: 0.05,
            ..flat([6.0, 1.0, 3.0])
        };
        place(&mut many, &red, Vec3::ZERO, facing(0.0), decal);
    }
    let with = common::median_pass_times(&mut r, &mut many, (1280, 720), 40);
    assert_eq!(r.stats().decals, 128);
    assert_eq!(r.stats().dropped_decals, 0);
    let (a, b) = (without["frame"], with["frame"]);
    eprintln!("frame: {a:.3} ms without decals, {b:.3} ms with 128 over every pixel");
    assert!(
        b <= a * 3.0 + 2.0,
        "128 decals over the screen cost {b:.3} ms against {a:.3} ms without"
    );
}

/// Decals the renderer can't use are refused with a warning and drawn nowhere: a surface
/// material in a decal.
#[test]
fn a_decal_with_a_surface_material_draws_nothing() {
    let Some(mut r) = renderer() else { return };
    let (mut s, _) = stage(true, grid(4));
    let surface = s.material("surface", receiver());
    place(
        &mut s,
        &surface,
        Vec3::ZERO,
        facing(0.0),
        flat([2.0, 1.0, 2.0]),
    );
    let image = s.render(&mut r, W, H);
    assert_eq!(r.stats().decals, 0);
    assert_near("refused", &image, Vec3::ZERO, [GREY; 3]);
}

/// Godot 4.6.3's measured coverage of a 2 × 2 uniform red decal texture on a 2 m decal, 0.0 to
/// 0.5 m in from its side in 0.1 m steps (Mac round 4B; the fixture's `Splat` on its 0.35 sRGB
/// ground): linear filtering against a transparent border fades it over half a texel.
const GODOT_EDGE: [f32; 6] = [0.20, 0.31, 0.45, 0.61, 0.80, 1.00];

/// sRGB 8-bit to linear.
fn linear(b: u8) -> f32 {
    let s = f32::from(b) / 255.0;
    if s <= 0.04045 {
        s / 12.92
    } else {
        ((s + 0.055) / 1.055).powf(2.4)
    }
}

/// The red coverage, `d` metres in from the left side of a 2 m decal at the origin, of `image`
/// over a receiver of linear grey `ground`; image columns are 1/40 m, so the pixel `d` lands in
/// has its centre 0.0125 m further in.
fn edge_coverage(image: &Image, d: f32, ground: f32) -> f32 {
    let (x, y) = px(Vec3::new(-1.0 + d + 0.0125, 0.0, 0.0));
    (linear(pixel(image, x, y)[0]) - ground) / (1.0 - ground)
}

/// A 2 m decal of a 2 × 2 uniform red texture at the origin, read through `filter`, with or
/// without filtered edges, over the fixture's ground grey; the image and the ground's linear grey.
fn red_texel_decal(
    r: &mut concordia_render::Renderer,
    filter: concordia_assets::TextureFilter,
    filtered_edges: bool,
) -> (Image, f32) {
    let (mut s, plane) = stage(true, grid(4));
    let ground = ((0.35_f32 + 0.055) / 1.055).powf(2.4);
    let mut m = receiver();
    if let concordia_assets::MaterialNode::Slab(slab) = m.nodes.get_mut("s").unwrap() {
        slab.base_color = [ground, ground, ground, 1.0];
    }
    let ground_ref = s.material("ground", m);
    let mut renderer_of = s.world.get::<MeshRenderer>(plane).unwrap().clone();
    renderer_of.material = ground_ref;
    s.world.insert(plane, renderer_of).unwrap();
    let texture = TextureData {
        width: 2,
        height: 2,
        format: TextureFormat::Rgba8Linear,
        mips: vec![[255, 0, 0, 255].repeat(4)],
    };
    let t = s.assets.insert_texture("red", texture);
    let mut m = decal_material([1.0, 1.0, 1.0]);
    if let concordia_assets::MaterialNode::Slab(slab) = m.nodes.get_mut("d").unwrap() {
        slab.base_color_texture = Some(t);
        slab.base_color_uv.filter = filter;
    }
    m.validate().unwrap();
    let mref = s.material("splat", m);
    let decal = Decal {
        filtered_edges,
        ..flat([2.0, 1.0, 2.0])
    };
    place(&mut s, &mref, Vec3::ZERO, facing(0.0), decal);
    (s.render(r, W, H), ground)
}

/// Godot's decal sides (M21 21.123): with `filtered_edges`, a linearly read texture fades over half
/// a texel at the box's sides as Godot's does, within 0.05 of its measured coverage (the model,
/// bilinear against a transparent border with the colour mixed by its own alpha, is within 0.025
/// at these points; the rest is the 8-bit output and the pixel centres 0.0125 m further in). Read
/// nearest (Godot's `decals/filter` Nearest), or without filtered edges (the engine's default, as
/// Unreal's), the side stays hard.
#[test]
fn filtered_edges_fade_over_half_a_texel_as_godots_decals_do() {
    use concordia_assets::TextureFilter;
    let Some(mut r) = renderer() else { return };
    let (image, ground) = red_texel_decal(&mut r, TextureFilter::Default, true);
    common::screenshot("21.123", "filtered_edges", &image);
    for (k, want) in GODOT_EDGE.iter().enumerate() {
        let d = 0.1 * k as f32;
        let got = edge_coverage(&image, d, ground);
        eprintln!("{d:.1} m in: coverage {got:.3}, Godot's {want}");
        assert!(
            (got - want).abs() <= 0.05,
            "{d:.1} m in: coverage {got:.3}, Godot's {want}"
        );
    }
    assert!(
        edge_coverage(&image, -0.025, ground).abs() <= 0.01,
        "outside the box is the ground"
    );
    for (name, filter, filtered) in [
        ("nearest", TextureFilter::Nearest, true),
        ("hard", TextureFilter::Default, false),
    ] {
        let (image, ground) = red_texel_decal(&mut r, filter, filtered);
        for k in 0..6 {
            let d = 0.1 * k as f32;
            let got = edge_coverage(&image, d, ground);
            assert!(
                (got - 1.0).abs() <= 0.01,
                "{name}: {d:.1} m in: coverage {got:.3}, a hard side"
            );
        }
    }
}
