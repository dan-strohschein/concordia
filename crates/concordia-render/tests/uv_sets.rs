//! Texture slots' UV sets, transforms and triplanar projection on the GPU (M5 5.0): the second UV
//! set reaches both draw paths, each slot reads its own set and transform as `concordia-material`
//! and the path tracer do, triplanar projection is seamless and lights its normal maps, and the
//! `uv` and `texel_density` views render.

mod common;

use std::collections::BTreeMap;

use common::{
    Scene, check_golden, compute_renderer, device, differing, flip, meshlet_path, pixel, renderer,
    with_meshlets,
};
use concordia_assets::{
    AssetRef, Material, MaterialNode, MeshData, MeshRenderer, NormalBlend, ProjectionSpace, Slab,
    TextureData, TextureFormat, TextureUv, Triplanar, UvSet, shapes,
};
use concordia_core::math::{Quat, Vec2, Vec3};
use concordia_material::uv::{UvPoint, sample_slot};
use concordia_render::{
    Camera, DirectionalLight, Image, Msaa, Projection, RasterPath, Renderer, Tonemap, ViewMode,
};

const W: u32 = 96;
const H: u32 = 96;
/// World units across the image's height (40 pixels per unit).
const ORTHO_H: f32 = 2.4;
const EYE: Vec3 = Vec3::new(0.0, 0.0, 10.0);

/// Turns a +Y plane to face the camera (+Z): u right, v down the image.
fn facing() -> Quat {
    Quat::from_rotation_x(std::f32::consts::FRAC_PI_2)
}

/// Orthographic, unit exposure (EV100 log2(1/1.2)), linear tone mapping, no MSAA.
fn camera() -> Camera {
    Camera {
        projection: Projection::Orthographic {
            height: ORTHO_H,
            near: 0.1,
            far: 100.0,
        },
        msaa: Msaa::Off,
        tonemap: Tonemap::Linear,
        exposure_ev100: (1.0f32 / 1.2).log2(),
        clear: [0.0, 0.0, 0.0, 1.0],
        ..Camera::reference()
    }
}

/// The world point (on z = 0) pixel (x, y)'s centre shows.
fn world_at(x: u32, y: u32) -> Vec3 {
    let scale = ORTHO_H / H as f32;
    Vec3::new(
        (x as f32 + 0.5 - W as f32 / 2.0) * scale,
        -(y as f32 + 0.5 - H as f32 / 2.0) * scale,
        0.0,
    )
}

/// The pixel column world `x` (on z = 0) falls in.
fn column_of(x: f32) -> u32 {
    (W as f32 / 2.0 + x * H as f32 / ORTHO_H) as u32
}

/// The pixel row world `y` (on z = 0) falls in.
fn row_of(y: f32) -> u32 {
    (H as f32 / 2.0 - y * H as f32 / ORTHO_H) as u32
}

/// A name no other asset in this test binary has: the renderer keeps meshes and textures by
/// reference, across scenes.
fn unique(prefix: &str) -> String {
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{prefix}_{n}")
}

/// A linear RGBA8 texture.
fn texture(width: u32, height: u32, texels: &[[u8; 4]]) -> TextureData {
    TextureData {
        width,
        height,
        format: TextureFormat::Rgba8Linear,
        mips: vec![texels.concat()],
    }
}

/// Red then green along u.
fn red_green() -> TextureData {
    texture(2, 1, &[[255, 0, 0, 255], [0, 255, 0, 255]])
}

/// Sixteen distinct colours, smooth under bilinear magnification.
fn colourful() -> TextureData {
    let texels: Vec<[u8; 4]> = (0..16u32)
        .map(|i| {
            let (x, y) = (i % 4, i / 4);
            [
                (40 + x * 60) as u8,
                (30 + y * 65) as u8,
                (220 - (x + y) * 25) as u8,
                255,
            ]
        })
        .collect();
    texture(4, 4, &texels)
}

/// A 2 × 2 plane facing +Y whose second UV set is the first mirrored along u.
fn mirrored_plane() -> MeshData {
    let mut mesh = shapes::plane([2.0, 2.0]);
    mesh.uv1 = mesh.uv0.iter().map(|&[u, v]| [1.0 - u, v]).collect();
    mesh
}

fn one(slab: Slab) -> Material {
    Material {
        nodes: BTreeMap::from([("s".to_owned(), MaterialNode::Slab(slab))]),
        root: "s".to_owned(),
        ..Material::default()
    }
}

fn unlit(slab: Slab) -> Material {
    Material {
        unlit: true,
        ..one(slab)
    }
}

fn white() -> Slab {
    Slab {
        base_color: [1.0; 4],
        ..Slab::default()
    }
}

/// An entity drawing `mesh` with `material`.
fn place(s: &mut Scene, mesh: &AssetRef, material: &AssetRef, at: Vec3, rotation: Quat) {
    let id = s.entity(at, rotation, Vec3::ONE);
    let renderer = MeshRenderer {
        mesh: mesh.clone(),
        material: material.clone(),
        cast_shadows: true,
        ..Default::default()
    };
    s.world.insert(id, renderer).unwrap();
}

fn sun(s: &mut Scene, travel: Vec3, lux: f32) {
    let id = s.entity(
        Vec3::ZERO,
        Quat::from_rotation_arc(Vec3::NEG_Z, travel.normalize()),
        Vec3::ONE,
    );
    let light = DirectionalLight {
        color: [1.0; 3],
        illuminance_lux: lux,
        shadows: None,
        ..Default::default()
    };
    s.world.insert(id, light).unwrap();
}

/// A mirrored plane facing the camera, its base colour red then green through `uv`.
fn red_green_scene(name: &str, mesh: MeshData, uv: TextureUv) -> Scene {
    let mut s = Scene::new();
    let map = s.assets.insert_texture("red_green", red_green());
    // Each mesh its own name: the renderer keeps meshes by reference.
    let mesh = s.assets.insert_mesh(&unique(name), mesh);
    let material = s.material(
        &unique("m"),
        unlit(Slab {
            base_color_texture: Some(map),
            base_color_uv: uv,
            ..white()
        }),
    );
    place(&mut s, &mesh, &material, Vec3::ZERO, facing());
    s.camera(EYE, Vec3::ZERO, camera());
    s
}

fn set(set: UvSet) -> TextureUv {
    TextureUv {
        set,
        ..TextureUv::default()
    }
}

/// Whether `p` is mostly red (`true`) or mostly green (`false`); panics on anything else.
fn is_red(p: [u8; 4], what: &str) -> bool {
    let (r, g) = (i32::from(p[0]), i32::from(p[1]));
    match (r > g + 120, g > r + 120) {
        (true, false) => true,
        (false, true) => false,
        _ => panic!("{what}: {p:?} is neither red nor green"),
    }
}

/// Red on the left and green on the right (`true`), or mirrored.
fn red_left(image: &Image, what: &str) -> bool {
    // The texel centres: u = 1/4 and 3/4 on the 2-wide plane.
    let y = H / 2;
    let (left, right) = (
        pixel(image, column_of(-0.5), y),
        pixel(image, column_of(0.5), y),
    );
    let red = is_red(left, &format!("{what} left"));
    assert_ne!(red, is_red(right, &format!("{what} right")), "{what}");
    red
}

/// The meshlet path's renderers and the path each takes: the device's own, and its compute path
/// when that is mesh shaders.
fn meshlet_renderers(r: Renderer) -> Vec<(Renderer, RasterPath)> {
    let path = meshlet_path(&r);
    let mut all = vec![(r, path)];
    if path == RasterPath::mesh_shader {
        all.extend(compute_renderer().map(|c| (c, RasterPath::compute_indirect)));
    }
    all
}

#[test]
fn uv1_reaches_the_gpu_on_both_draw_paths() {
    let Some(mut r) = renderer() else { return };
    let m1 = red_green_scene("mirrored", mirrored_plane(), set(UvSet::Uv1)).render(&mut r, W, H);
    assert_eq!(r.stats().raster_path, RasterPath::forward);
    assert!(!red_left(&m1, "M1 path, uv1"), "uv1 mirrors the plane");
    let uv0 = red_green_scene("mirrored", mirrored_plane(), set(UvSet::Uv0)).render(&mut r, W, H);
    assert!(red_left(&uv0, "M1 path, uv0"));
    let lone =
        red_green_scene("one_set", shapes::plane([2.0, 2.0]), set(UvSet::Uv1)).render(&mut r, W, H);
    assert!(
        red_left(&lone, "M1 path, no uv1"),
        "a mesh without a second set reads its first"
    );

    for (mut r, path) in meshlet_renderers(r) {
        for (uv, mirrored) in [(UvSet::Uv1, true), (UvSet::Uv0, false)] {
            let mesh = with_meshlets(mirrored_plane());
            let image = red_green_scene("meshlets", mesh, set(uv)).render(&mut r, W, H);
            assert_eq!(r.stats().raster_path, path);
            let what = format!("{path:?} path, {uv:?}");
            assert_eq!(red_left(&image, &what), !mirrored, "{what}");
        }
    }
}

/// A 2 × 1 metallic-roughness texture: roughness 0.2 then 0.9 (green), not metallic.
fn roughness_map() -> TextureData {
    texture(2, 1, &[[0, 51, 0, 255], [0, 230, 0, 255]])
}

/// A normal map tilted along both tangent axes (tangent space (0.4, 0.4, 0.82)).
fn tilted_normals() -> TextureData {
    texture(1, 1, &[[179, 179, 232, 255]])
}

fn srgb8(linear: f32) -> u8 {
    (concordia_render::tonemap::srgb_encode(linear.clamp(0.0, 1.0)) * 255.0).round() as u8
}

#[test]
fn each_slot_samples_its_own_uv_set() {
    let Some(mut r) = renderer() else { return };
    let mut s = Scene::new();
    let base = s.assets.insert_texture("red_green", red_green());
    let rough = s.assets.insert_texture("rough", roughness_map());
    let mesh = s.assets.insert_mesh("plane", mirrored_plane());
    let material = s.material(
        "m",
        one(Slab {
            base_color_texture: Some(base),
            // Half a repeat along u: the halves swap.
            base_color_uv: TextureUv {
                offset: [0.5, 0.0],
                ..TextureUv::default()
            },
            metallic_roughness_texture: Some(rough),
            metallic_roughness_uv: set(UvSet::Uv1),
            // The texture's roughness as it is.
            roughness: 1.0,
            ..white()
        }),
    );
    place(&mut s, &mesh, &material, Vec3::ZERO, facing());
    sun(&mut s, Vec3::new(0.0, -0.3, -1.0), 3.0);
    s.camera(EYE, Vec3::ZERO, camera());
    let albedo = s.render_mode(&mut r, W, H, ViewMode::albedo);
    assert!(
        !red_left(&albedo, "base colour through uv0 offset by half"),
        "the offset swaps the halves"
    );
    let rm = s.render_mode(&mut r, W, H, ViewMode::roughness_metallic);
    let (left, right) = (
        pixel(&rm, column_of(-0.5), H / 2),
        pixel(&rm, column_of(0.5), H / 2),
    );
    let near = |got: u8, want: f32, what: &str| {
        assert!(
            got.abs_diff(srgb8(want)) <= 3,
            "{what}: {got} vs {}",
            srgb8(want)
        )
    };
    // uv1 mirrors u: the left half reads the second texel.
    near(left[1], 230.0 / 255.0, "left roughness");
    near(right[1], 51.0 / 255.0, "right roughness");
    near(left[2], 0.0, "not metallic");

    // A normal map read through uv1 (here equal to uv0) bends the light as it does through uv0's
    // vertex tangents: the derivative frame's handedness matches MikkTSpace's.
    let mut lit = |slot: UvSet| {
        let mut s = Scene::new();
        let map = s.assets.insert_texture("normals", tilted_normals());
        let mut mesh = shapes::plane([2.0, 2.0]);
        mesh.uv1 = mesh.uv0.clone();
        let mesh = s.assets.insert_mesh("same_sets", mesh);
        let material = s.material(
            &unique("m"),
            one(Slab {
                normal_texture: Some(map),
                normal_uv: set(slot),
                roughness: 0.6,
                ..white()
            }),
        );
        place(&mut s, &mesh, &material, Vec3::ZERO, facing());
        sun(&mut s, Vec3::new(-0.6, -0.4, -0.7), 3.0);
        s.camera(EYE, Vec3::ZERO, camera());
        s.render(&mut r, W, H)
    };
    let (through_uv0, through_uv1) = (lit(UvSet::Uv0), lit(UvSet::Uv1));
    let centre = |i: &Image| pixel(i, W / 2, H / 2);
    let off = differing(&through_uv0, &through_uv1, 3);
    assert!(
        off <= (W * H / 200) as usize,
        "{off} pixels differ: uv0 {:?}, uv1 {:?}",
        centre(&through_uv0),
        centre(&through_uv1)
    );
}

/// Unit-exposure linear radiance to the renderer's 8-bit output.
fn encode(c: [f32; 4]) -> [u8; 3] {
    [srgb8(c[0]), srgb8(c[1]), srgb8(c[2])]
}

/// A plane (left) reading `colourful` through uv1 with a full transform, and a rotated cube
/// (right) projecting it in world space.
fn transform_scene(transform: TextureUv, triplanar: Triplanar) -> Scene {
    let mut s = Scene::new();
    let map = s.assets.insert_texture("colourful", colourful());
    let mut plane = shapes::plane([1.0, 1.0]);
    plane.uv1 = plane
        .uv0
        .iter()
        .map(|&[u, v]| [u * 0.5 + 0.25, v])
        .collect();
    let plane = s.assets.insert_mesh("plane", plane);
    let cube = s.assets.insert_mesh("cube", shapes::cube([0.7; 3]));
    let flat = s.material(
        "flat",
        unlit(Slab {
            base_color_texture: Some(map.clone()),
            base_color_uv: transform,
            ..white()
        }),
    );
    let projected = s.material(
        "projected",
        unlit(Slab {
            base_color_texture: Some(map),
            triplanar: Some(triplanar),
            ..white()
        }),
    );
    place(&mut s, &plane, &flat, Vec3::new(-0.6, 0.0, 0.0), facing());
    let turned = Quat::from_rotation_y(0.5) * Quat::from_rotation_x(0.4);
    place(&mut s, &cube, &projected, Vec3::new(0.6, 0.0, 0.0), turned);
    // Edges anti-aliased like the tracer's samples, so FLIP compares the surfaces.
    let msaa = Camera {
        msaa: Msaa::X4,
        ..camera()
    };
    s.camera(EYE, Vec3::ZERO, msaa);
    s
}

/// The path tracer's image of `s` on `backend` (unlit surfaces: what the camera sees).
fn traced(s: &mut Scene, backend: &concordia_pathtrace::Backend) -> Image {
    let view = concordia_pathtrace::View::Camera(None);
    let scene = concordia_pathtrace::scene_from_world(&s.world, &mut s.assets, &view).unwrap();
    let settings = concordia_pathtrace::Settings {
        width: W,
        height: H,
        spp: 16,
        seed: 3,
        max_bounces: 1,
        threads: None,
        firefly_cap: None,
        light: concordia_pathtrace::LightPaths::All,
    };
    let hdr = concordia_pathtrace::render(&scene, &settings, backend).unwrap();
    Image {
        width: W,
        height: H,
        rgba: hdr.to_rgba8(Tonemap::Linear),
    }
}

#[test]
fn texture_transform_matches_the_cpu_reference() {
    let Some(mut r) = renderer() else { return };
    let transform = TextureUv {
        set: UvSet::Uv1,
        offset: [0.1, 0.2],
        rotation: 0.6,
        scale: [1.5, 0.75],
        ..TextureUv::default()
    };
    let triplanar = Triplanar {
        scale: 1.3,
        sharpness: 3.0,
        ..Triplanar::default()
    };
    let image = transform_scene(transform, triplanar).render(&mut r, W, H);

    // `concordia-material`'s reference, every fourth pixel inside the plane (its centre 0.6 left).
    let reference = concordia_pathtrace::SceneTexture::new(&colourful()).unwrap();
    let mut worst = 0u8;
    for y in (row_of(0.45)..row_of(-0.45)).step_by(4) {
        for x in (column_of(-1.05)..column_of(-0.15)).step_by(4) {
            let p = world_at(x, y);
            let (u, v) = (p.x + 0.6 + 0.5, -p.y + 0.5);
            let at = UvPoint {
                uv0: Vec2::new(u, v),
                uv1: Vec2::new(u * 0.5 + 0.25, v),
                world: p,
                world_normal: Vec3::Z,
                object: p,
                object_normal: Vec3::Z,
                color: concordia_core::math::Vec4::ONE,
            };
            let want = encode(sample_slot(&at, &transform, None, &|uv| {
                reference.sample(uv)
            }));
            let got = pixel(&image, x, y);
            for c in 0..3 {
                worst = worst.max(got[c].abs_diff(want[c]));
            }
        }
    }
    assert!(
        worst <= 4,
        "the transformed plane is off the reference by {worst}"
    );

    // The path tracer, on the CPU (through `concordia_material::uv`) and on the GPU; the plane's
    // inside is checked per pixel above, the silhouettes' allowance is in `tolerances.ron` (the
    // tracers' 16 samples smooth the cube's silhouette, the raster's one doesn't; Metal on macOS
    // 26.2: mean 0.0124).
    let tolerance = concordia_testkit::golden::Golden::from_env()
        .path_tolerance_on(Some(common::backend()), "render", "uv_texture_transform")
        .unwrap()
        .expect("render/tolerances.ron has a paths entry for uv_texture_transform");
    let device = device().expect("checked above");
    let compiler = concordia_testkit::shaders::shader_compiler();
    for (name, backend) in [
        ("cpu", concordia_pathtrace::Backend::Cpu),
        (
            "gpu",
            concordia_pathtrace::Backend::auto(Some((device, std::sync::Arc::new(compiler)))),
        ),
    ] {
        let reference = traced(&mut transform_scene(transform, triplanar), &backend);
        let score = flip(&reference, &image);
        eprintln!("{name} tracer: FLIP {score:?}");
        assert!(
            tolerance.accepts(&score),
            "{name} tracer: FLIP {score:?} > {tolerance:?}"
        );
    }
}

/// Two abutting cubes turned together about y (the right one also 90° about z, so its UVs
/// turn), their front faces one plane, projecting `colourful` in `triplanar` (or their UVs).
fn cube_pair(triplanar: Option<Triplanar>) -> Scene {
    let mut s = Scene::new();
    let map = s.assets.insert_texture("colourful", colourful());
    let cube = s.assets.insert_mesh("cube", shapes::cube([1.0; 3]));
    let material = s.material(
        &unique("m"),
        unlit(Slab {
            base_color_texture: Some(map),
            triplanar,
            ..white()
        }),
    );
    let turn = Quat::from_rotation_y(0.5);
    let quarter = Quat::from_rotation_z(std::f32::consts::FRAC_PI_2);
    place(
        &mut s,
        &cube,
        &material,
        turn * Vec3::new(-0.5, 0.0, 0.0),
        turn,
    );
    place(
        &mut s,
        &cube,
        &material,
        turn * Vec3::new(0.5, 0.0, 0.0),
        turn * quarter,
    );
    s.camera(EYE, Vec3::ZERO, camera());
    s
}

/// The largest step between pixels two left and two right of column `x`, against the largest
/// step over the same distance inside the left face.
fn seam(image: &Image, x: u32) -> (u8, u8) {
    let step = |a: [u8; 4], b: [u8; 4]| (0..3).map(|c| a[c].abs_diff(b[c])).max().unwrap();
    let rows = H / 2 - 16..H / 2 + 16;
    let across = rows
        .clone()
        .map(|y| step(pixel(image, x - 2, y), pixel(image, x + 2, y)))
        .max()
        .unwrap();
    let inside = rows
        .map(|y| step(pixel(image, x - 10, y), pixel(image, x - 6, y)))
        .max()
        .unwrap();
    (across, inside)
}

#[test]
fn triplanar_projection_has_no_seams_on_a_rotated_cube() {
    let Some(mut r) = renderer() else { return };
    // The shared edge of the front faces: (0, y, 0.5) turned 0.5 about y.
    let edge = column_of(0.5 * 0.5f32.sin());
    let projected = Triplanar {
        scale: 0.7,
        sharpness: 2.0,
        ..Triplanar::default()
    };
    let image = cube_pair(Some(projected)).render(&mut r, W, H);
    let (across, inside) = seam(&image, edge);
    assert!(
        across <= inside + 4,
        "a seam at the shared edge: {across} across, {inside} within a face"
    );
    let uvs = cube_pair(None).render(&mut r, W, H);
    let (across, inside) = seam(&uvs, edge);
    assert!(
        across > inside + 20,
        "the control: the UVs turn with the cube, {across} across, {inside} within"
    );

    // Object space: the texture sticks to a cube as it moves; world space slides over it.
    let mut moved = |space: ProjectionSpace, x: f32| {
        let mut s = Scene::new();
        let map = s.assets.insert_texture("colourful", colourful());
        let cube = s.assets.insert_mesh("cube", shapes::cube([1.0; 3]));
        let material = s.material(
            &unique("m"),
            unlit(Slab {
                base_color_texture: Some(map),
                triplanar: Some(Triplanar { space, ..projected }),
                ..white()
            }),
        );
        let turned = Quat::from_rotation_y(0.5) * Quat::from_rotation_x(0.3);
        place(&mut s, &cube, &material, Vec3::new(x, 0.0, 0.0), turned);
        s.camera(EYE, Vec3::ZERO, camera());
        pixel(&s.render(&mut r, W, H), column_of(x), H / 2)
    };
    let shift = 0.3;
    let (a, b) = (
        moved(ProjectionSpace::Object, 0.0),
        moved(ProjectionSpace::Object, shift),
    );
    assert!(
        (0..3).all(|c| a[c].abs_diff(b[c]) <= 3),
        "object space moves with the cube: {a:?} vs {b:?}"
    );
    let (a, b) = (
        moved(ProjectionSpace::World, 0.0),
        moved(ProjectionSpace::World, shift),
    );
    assert!(
        (0..3).any(|c| a[c].abs_diff(b[c]) > 10),
        "world space stays put: {a:?} vs {b:?}"
    );
}

/// A one-texel normal map of tangent-space `n` (unit), and the normal the GPU decodes from it.
fn normal_map(n: Vec3) -> (TextureData, Vec3) {
    let bytes = n
        .to_array()
        .map(|c| ((c * 0.5 + 0.5) * 255.0).round() as u8);
    let decoded = Vec3::from_array(bytes.map(|b| f32::from(b) / 255.0 * 2.0 - 1.0)).normalize();
    (
        texture(1, 1, &[[bytes[0], bytes[1], bytes[2], 255]]),
        decoded,
    )
}

/// A lit plane facing the camera, under a sun from the upper left, with `slab`; turned by `turn`
/// after it faces the camera.
fn lit_plane(r: &mut Renderer, slab: Slab, map: Option<TextureData>, turn: Quat) -> Image {
    let mut s = Scene::new();
    let normal_texture = map.map(|m| s.assets.insert_texture(&unique("normals"), m));
    let mesh = s.assets.insert_mesh("plane", shapes::plane([2.0, 2.0]));
    let material = s.material(
        &unique("m"),
        one(Slab {
            normal_texture,
            ..slab
        }),
    );
    place(&mut s, &mesh, &material, Vec3::ZERO, turn * facing());
    sun(&mut s, Vec3::new(0.5, -0.4, -0.75), 3.0);
    s.camera(EYE, Vec3::ZERO, camera());
    s.render(r, W, H)
}

#[test]
fn triplanar_normal_maps_light_correctly() {
    let Some(mut r) = renderer() else { return };
    let rough = Slab {
        roughness: 0.7,
        ..white()
    };
    for blend in [NormalBlend::Whiteout, NormalBlend::Reoriented] {
        let projected = Slab {
            triplanar: Some(Triplanar {
                normal_blend: blend,
                ..Triplanar::default()
            }),
            ..rough.clone()
        };
        // A flat map leaves the surface's normal, on a plane turned off every axis.
        let turned = Quat::from_rotation_y(0.4) * Quat::from_rotation_x(-0.3);
        let (flat, _) = normal_map(Vec3::Z);
        let mapped = lit_plane(&mut r, projected.clone(), Some(flat), turned);
        let bare = lit_plane(&mut r, rough.clone(), None, turned);
        let off = differing(&mapped, &bare, 3);
        assert!(
            off <= (W * H / 200) as usize,
            "{blend:?}: a flat map moved {off} pixels"
        );

        // A tilted map on the +z face: the Z projection's tangent x and y are world x and y, so
        // the plane shades as one turned to the decoded normal.
        for tilt in [Vec3::new(0.5, 0.0, 0.87), Vec3::new(0.0, -0.45, 0.89)] {
            let (map, n) = normal_map(tilt.normalize());
            let mapped = lit_plane(&mut r, projected.clone(), Some(map), Quat::IDENTITY);
            let turned = Quat::from_rotation_arc(Vec3::Z, n);
            let geometric = lit_plane(&mut r, rough.clone(), None, turned);
            let (got, want) = (
                pixel(&mapped, W / 2, H / 2),
                pixel(&geometric, W / 2, H / 2),
            );
            let untilted = pixel(&bare_facing(&mut r, &rough), W / 2, H / 2);
            eprintln!("{blend:?} {tilt}: mapped {got:?}, turned {want:?}, untilted {untilted:?}");
            assert!(
                (0..3).all(|c| got[c].abs_diff(want[c]) <= 3),
                "{blend:?} {tilt}: mapped {got:?}, turned plane {want:?}"
            );
            assert!(
                got[0].abs_diff(untilted[0]) > 8,
                "{blend:?} {tilt}: the map changed the shading ({got:?} vs {untilted:?})"
            );
        }
    }
}

fn bare_facing(r: &mut Renderer, slab: &Slab) -> Image {
    lit_plane(r, slab.clone(), None, Quat::IDENTITY)
}

/// A plane of `texels`² texels per `metres`, centred at `x`.
fn density_plane(s: &mut Scene, name: &str, texels: u32, metres: f32, x: f32) {
    let data = TextureData {
        width: texels,
        height: texels,
        format: TextureFormat::Rgba8Linear,
        mips: vec![vec![200; (texels * texels * 4) as usize]],
    };
    let map = s.assets.insert_texture(name, data);
    let mesh = s.assets.insert_mesh(name, shapes::plane([metres, metres]));
    let material = s.material(
        name,
        one(Slab {
            base_color_texture: Some(map),
            ..white()
        }),
    );
    place(s, &mesh, &material, Vec3::new(x, 0.0, 0.0), facing());
}

#[test]
fn uv_and_texel_density_view_modes_render() {
    let Some(mut r) = renderer() else { return };
    let mut s = Scene::new();
    // 64, 512 and 4,096 texels per metre; an untextured cube below.
    density_plane(&mut s, "low", 32, 0.5, -0.75);
    density_plane(&mut s, "target", 256, 0.5, 0.0);
    density_plane(&mut s, "high", 2048, 0.5, 0.75);
    let plain = s.material("plain", one(white()));
    s.mesh(
        "cube",
        plain,
        Vec3::new(0.0, -0.75, 0.0),
        Quat::from_rotation_y(0.6) * Quat::from_rotation_x(0.4),
        Vec3::splat(0.5),
    );
    sun(&mut s, Vec3::new(0.3, -0.5, -0.8), 3.0);
    s.camera(EYE, Vec3::ZERO, camera());

    let uv = s.render_mode(&mut r, W, H, ViewMode::uv);
    let density = s.render_mode(&mut r, W, H, ViewMode::texel_density);
    let at = |i: &Image, x: f32| pixel(i, column_of(x), H / 2);
    let (low, on, high) = (at(&density, -0.75), at(&density, 0.0), at(&density, 0.75));
    assert!(
        low[2] > low[1] && low[2] > low[0],
        "under target is blue: {low:?}"
    );
    assert!(on[1] > on[0] && on[1] > on[2], "on target is green: {on:?}");
    assert!(
        high[0] > high[1] && high[0] > high[2],
        "over target is red: {high:?}"
    );
    let cube = pixel(&density, W / 2, row_of(-0.75));
    assert!(
        cube[0].abs_diff(cube[1]) <= 2 && cube[1].abs_diff(cube[2]) <= 2 && cube[0] > 20,
        "an untextured surface is grey: {cube:?}"
    );
    // The checker: 8 cells per UV unit, so neighbouring cells differ.
    // Cells 2 and 3 along u of the middle plane (u 0.325 and 0.425; half a metre per unit).
    let (a, b) = (
        pixel(&uv, column_of(-0.0875), H / 2),
        pixel(&uv, column_of(-0.0375), H / 2),
    );
    assert!(
        (0..3).any(|c| a[c].abs_diff(b[c]) > 30),
        "checker cells alternate: {a:?} vs {b:?}"
    );

    let failed: Vec<String> = [("view_mode_uv", &uv), ("view_mode_texel_density", &density)]
        .into_iter()
        .filter_map(|(name, image)| check_golden(name, image).err())
        .collect();
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// The `uv1` view's checker density, in cells per UV unit (M15 15.4a).
const UV1_CELLS: f32 = 64.0;
/// How much smaller the test plane's second set is than its first: 16 `uv1` cells across.
const UV1_SCALE: f32 = 0.25;

/// A 2 × 2 plane facing +Y whose second set is its first scaled by [`UV1_SCALE`].
fn scaled_uv1_plane() -> MeshData {
    let mut mesh = shapes::plane([2.0, 2.0]);
    mesh.uv1 = mesh
        .uv0
        .iter()
        .map(|&[u, v]| [u * UV1_SCALE, v * UV1_SCALE])
        .collect();
    mesh
}

/// One `mesh` facing the camera with a plain material, drawn in `mode`.
fn view_of(r: &mut Renderer, name: &str, mesh: MeshData, mode: ViewMode) -> Image {
    view_turned(r, name, mesh, mode, facing())
}

/// One `mesh` turned by `rotation` with a plain material, drawn in `mode`.
fn view_turned(
    r: &mut Renderer,
    name: &str,
    mesh: MeshData,
    mode: ViewMode,
    rotation: Quat,
) -> Image {
    let mut s = Scene::new();
    let mesh = s.assets.insert_mesh(&unique(name), mesh);
    let material = s.material(&unique("plain"), one(white()));
    place(&mut s, &mesh, &material, Vec3::ZERO, rotation);
    s.camera(EYE, Vec3::ZERO, camera());
    s.render_mode(r, W, H, mode)
}

/// The pixel at the centre of `uv1` checker cell (`k`, `j`) on [`scaled_uv1_plane`] (u right,
/// v down the image).
fn uv1_cell(image: &Image, k: u32, j: u32) -> [u8; 4] {
    let uv0 = |c: u32| (c as f32 + 0.5) / UV1_CELLS / UV1_SCALE;
    pixel(
        image,
        column_of(uv0(k) * 2.0 - 1.0),
        row_of(1.0 - uv0(j) * 2.0),
    )
}

fn brightness(p: [u8; 4]) -> u32 {
    p[..3].iter().map(|&c| u32::from(c)).sum()
}

/// Asserts `image` shows the 64-cell checker of [`scaled_uv1_plane`]'s second set along row
/// `j`: every pair of neighbouring cells alternates dark and light, which the first set's
/// 8-cell checker (two `uv1` cells per cell here) can't do.
fn assert_uv1_checker(image: &Image, j: u32, what: &str) {
    for k in 0..15 {
        let (a, b) = (uv1_cell(image, k, j), uv1_cell(image, k + 1, j));
        let (dark, light) = match (k + j) % 2 == 1 {
            true => (a, b),
            false => (b, a),
        };
        assert!(
            brightness(light) > brightness(dark) + 60,
            "{what}: cells {k} and {} of row {j} don't alternate: {a:?} vs {b:?}",
            k + 1
        );
    }
}

/// Whether `p` is the `uv1` view's flat "missing set" magenta.
fn is_missing_colour(p: [u8; 4]) -> bool {
    p[0] > 200 && p[2] > 200 && p[1] < 40
}

/// The `uv1` view (M15 15.4a) shows a 64-cell checker of the second UV set on both draw paths,
/// and matches its golden (from the M1 path).
#[test]
fn uv1_view_renders() {
    let Some(mut r) = renderer() else { return };
    let image = view_of(&mut r, "uv1_plane", scaled_uv1_plane(), ViewMode::uv1);
    assert_eq!(r.stats().raster_path, RasterPath::forward);
    for j in [3, 8, 12] {
        assert_uv1_checker(&image, j, "M1 path");
    }
    assert!(
        !is_missing_colour(uv1_cell(&image, 4, 4)),
        "the set is there"
    );
    for (mut r, path) in meshlet_renderers(r) {
        let mesh = with_meshlets(scaled_uv1_plane());
        let meshlets = view_of(&mut r, "uv1_meshlets", mesh, ViewMode::uv1);
        assert_eq!(r.stats().raster_path, path);
        assert_uv1_checker(&meshlets, 5, &format!("{path:?} path"));
    }
    check_golden("view_mode_uv1", &image).unwrap();
}

/// A mesh without a second set draws flat magenta in the `uv1` view, not the first set's
/// checker it would silently fall back to.
#[test]
fn uv1_view_shows_missing_set() {
    let Some(mut r) = renderer() else { return };
    let lone = view_of(&mut r, "one_set", shapes::plane([2.0, 2.0]), ViewMode::uv1);
    assert_eq!(r.stats().raster_path, RasterPath::forward);
    let mut drawn = vec![(lone, RasterPath::forward)];
    for (mut r, path) in meshlet_renderers(r) {
        let mesh = with_meshlets(shapes::plane([2.0, 2.0]));
        drawn.push((
            view_of(&mut r, "one_set_meshlets", mesh, ViewMode::uv1),
            path,
        ));
        assert_eq!(r.stats().raster_path, path);
    }
    for (image, path) in drawn {
        let centre = pixel(&image, W / 2, H / 2);
        // Cells 0 to 7 of the first set's 8-cell checker along one row: one flat colour.
        for k in 0..8u32 {
            let x = (k as f32 + 0.5) / 8.0 * 2.0 - 1.0;
            let p = pixel(&image, column_of(x), row_of(0.3));
            assert!(
                is_missing_colour(p),
                "{path:?}: uv0 cell {k} isn't the missing colour: {p:?}"
            );
            assert!(
                (0..3).all(|c| p[c].abs_diff(centre[c]) <= 2),
                "{path:?}: flat, not a checker: {p:?} vs {centre:?}"
            );
        }
    }
}

/// The drawn (not clear-black) pixels of the row world `y` falls in.
fn drawn_row(image: &Image, y: f32) -> Vec<[u8; 4]> {
    (0..W)
        .map(|x| pixel(image, x, row_of(y)))
        .filter(|p| brightness(*p) > 0)
        .collect()
}

/// The `uv1` view shades its checker by facing as `uv` does (a quad turned 70° away is darker
/// than head-on), and draws a missing set exactly flat magenta at any angle.
#[test]
fn uv1_view_shades_the_checker_not_the_missing_colour() {
    let Some(mut r) = renderer() else { return };
    let turned = Quat::from_rotation_y(70f32.to_radians()) * facing();
    let brightest = |image: &Image| drawn_row(image, 0.3).into_iter().map(brightness).max();
    let head_on = view_of(&mut r, "shade_on", scaled_uv1_plane(), ViewMode::uv1);
    let away = view_turned(
        &mut r,
        "shade_away",
        scaled_uv1_plane(),
        ViewMode::uv1,
        turned,
    );
    let (on, off) = (
        brightest(&head_on).unwrap(),
        brightest(&away).expect("the quad is drawn"),
    );
    assert!(
        off * 10 < on * 9,
        "the turned checker is shaded darker: {off} vs {on} head-on"
    );
    for (rotation, what) in [(facing(), "head-on"), (turned, "turned 70°")] {
        let lone = view_turned(
            &mut r,
            "shade_lone",
            shapes::plane([2.0, 2.0]),
            ViewMode::uv1,
            rotation,
        );
        let row = drawn_row(&lone, 0.3);
        assert!(
            row.len() >= 10,
            "{what}: the quad is drawn ({} pixels)",
            row.len()
        );
        for p in row {
            assert_eq!(p, [255, 0, 255, 255], "{what}: exact flat magenta");
        }
    }
}

/// Adding the `uv1` view leaves the `uv` view alone: it still shows the first set, so a mesh with
/// a distinct second set draws exactly as one without (the goldens of
/// `uv_and_texel_density_view_modes_render` hold it, unchanged, too).
#[test]
fn uv_view_unchanged() {
    let Some(mut r) = renderer() else { return };
    let with = view_of(&mut r, "uv_with_uv1", scaled_uv1_plane(), ViewMode::uv);
    let without = view_of(
        &mut r,
        "uv_without_uv1",
        shapes::plane([2.0, 2.0]),
        ViewMode::uv,
    );
    assert_eq!(
        differing(&with, &without, 0),
        0,
        "uv ignores the second set"
    );
    // uv1 cells 0 and 1 share one 8-cell uv0 cell, so the `uv` view doesn't alternate there.
    let (a, b) = (uv1_cell(&with, 0, 4), uv1_cell(&with, 1, 4));
    assert!(
        brightness(a).abs_diff(brightness(b)) < 30,
        "the uv view shows uv0's cells: {a:?} vs {b:?}"
    );
}

/// A ground under a sun travelling (1, −1, 0), and out of view up the sun a cut-out plane whose
/// alpha (opaque then clear along u) it reads through `uv`; its second set is mirrored along u.
/// Returns the ground's brightness at x = −0.25 and x = +0.25, where the two halves' shadows
/// fall.
fn cut_out_shadow(r: &mut Renderer, uv: UvSet) -> (u32, u32) {
    let mut s = Scene::new();
    let alpha = texture(2, 1, &[[255, 255, 255, 255], [255, 255, 255, 0]]);
    let map = s.assets.insert_texture(&unique("alpha"), alpha);
    let mut caster = shapes::plane([1.0, 1.0]);
    caster.uv1 = caster.uv0.iter().map(|&[u, v]| [1.0 - u, v]).collect();
    let caster = s.assets.insert_mesh(&unique("caster"), caster);
    let cut = s.material(
        &unique("cut"),
        Material {
            alpha_mode: concordia_assets::AlphaMode::Mask { cutoff: 0.5 },
            cull: concordia_assets::FaceCull::Disabled,
            ..one(Slab {
                base_color_texture: Some(map),
                base_color_uv: set(uv),
                ..white()
            })
        },
    );
    place(
        &mut s,
        &caster,
        &cut,
        Vec3::new(-2.0, 2.0, 0.0),
        Quat::IDENTITY,
    );
    let ground = s
        .assets
        .insert_mesh(&unique("ground"), shapes::plane([6.0, 6.0]));
    let grey = s.material(&unique("ground"), one(white()));
    place(&mut s, &ground, &grey, Vec3::ZERO, Quat::IDENTITY);
    let id = s.entity(
        Vec3::ZERO,
        Quat::from_rotation_arc(Vec3::NEG_Z, Vec3::new(1.0, -1.0, 0.0).normalize()),
        Vec3::ONE,
    );
    let light = DirectionalLight {
        color: [1.0; 3],
        illuminance_lux: 3.0,
        shadows: Some(Default::default()),
        ..Default::default()
    };
    s.world.insert(id, light).unwrap();
    let eye = Vec3::new(0.0, 6.0, 4.0);
    s.camera(eye, Vec3::ZERO, camera());
    let image = s.render(r, W, H);
    let view = concordia_render::View {
        eye,
        target: Vec3::ZERO,
        projection: camera().projection,
    };
    let luma = |x: f32| {
        let [px, py] = view
            .project(Vec3::new(x, 0.0, 0.0), W as f32, H as f32)
            .expect("in view");
        let p = pixel(&image, px as u32, py as u32);
        u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2])
    };
    (luma(-0.25), luma(0.25))
}

/// A cut-out shadow caster reads its alpha through its slot's UV set on both shadow techniques
/// (the shadow pushes' `uv1s`).
#[test]
fn cut_out_shadow_casters_read_their_slots_uv_set() {
    use concordia_render::vsm::ShadowTechnique;
    let Some(mut r) = renderer() else { return };
    for technique in [ShadowTechnique::csm, ShadowTechnique::vsm] {
        r.set_shadows(technique);
        let (left, right) = cut_out_shadow(&mut r, UvSet::Uv0);
        assert!(
            left * 2 < right,
            "{technique:?} uv0: the left half casts ({left} vs {right})"
        );
        let (left, right) = cut_out_shadow(&mut r, UvSet::Uv1);
        assert!(
            right * 2 < left,
            "{technique:?} uv1: mirrored, the right half casts ({left} vs {right})"
        );
    }
}
