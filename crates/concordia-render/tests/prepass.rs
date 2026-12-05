//! The camera prepass's normals and roughness target (M9 9.0b4): what it holds against the
//! forward pass's debug views, on both meshlet routes.

mod common;

use common::{M1, Scene, meshlet_renderers, renderer};
use concordia_core::math::{Quat, Vec3};
use concordia_render::{Camera, Msaa, Renderer, ViewMode};

const W: u32 = 192;
const H: u32 = 128;

/// A ground, a cube and a sphere of three roughnesses, seen from above at an angle.
fn scene() -> Scene {
    let mut s = Scene::new();
    let material = |s: &mut Scene, name: &str, roughness: f32, metallic: f32| {
        s.material(
            name,
            M1 {
                base_color: [0.6, 0.5, 0.4, 1.0],
                roughness,
                metallic,
                ..M1::default()
            },
        )
    };
    let ground = material(&mut s, "ground", 0.9, 0.0);
    let cube = material(&mut s, "cube", 0.45, 0.0);
    let ball = material(&mut s, "ball", 0.2, 1.0);
    s.mesh(
        "plane",
        ground,
        Vec3::ZERO,
        Quat::IDENTITY,
        Vec3::splat(12.0),
    );
    s.mesh(
        "cube",
        cube,
        Vec3::new(-1.0, 0.5, 0.0),
        Quat::from_rotation_y(0.5),
        Vec3::ONE,
    );
    // The ball takes the meshlet path, so the routes' buckets write the target too.
    let sphere = s.assets.insert_mesh(
        "ball",
        common::with_meshlets(concordia_assets::shapes::sphere(0.65, 48, 24)),
    );
    let id = s.entity(Vec3::new(1.2, 0.7, 0.3), Quat::IDENTITY, Vec3::ONE);
    s.world
        .insert(
            id,
            concordia_assets::MeshRenderer {
                mesh: sphere,
                material: ball,
                ..Default::default()
            },
        )
        .unwrap();
    s.sun(Vec3::new(-0.3, -1.0, -0.4), 20_000.0);
    s.camera(
        Vec3::new(0.0, 4.0, 6.0),
        Vec3::new(0.0, 0.3, 0.0),
        Camera {
            msaa: Msaa::Off,
            ..Camera::reference()
        },
    );
    s
}

fn prepass(r: &mut Renderer, s: &mut Scene) -> concordia_render::PrepassImage {
    r.set_prepass_readback(true);
    let _ = s.render(r, W, H);
    let target = r.read_prepass().expect("the prepass was read back").clone();
    r.set_prepass_readback(false);
    target
}

#[test]
fn prepass_normals_match_forward_shading_normals_on_simple_shapes() {
    let Some(mut r) = renderer() else { return };
    let mut s = scene();
    let view = s.render_mode(&mut r, W, H, ViewMode::normals);
    let target = prepass(&mut r, &mut s);
    common::prepass::assert_normals_match(&target, &view, 1.0, 0.99);
}

#[test]
fn prepass_roughness_matches_the_material() {
    let Some(mut r) = renderer() else { return };
    let mut s = scene();
    let view = s.render_mode(&mut r, W, H, ViewMode::roughness_metallic);
    let target = prepass(&mut r, &mut s);
    common::prepass::assert_roughness_matches(&target, &view, 0.99);
}

/// The mesh-shader and the compute-indirect routes write the same target, byte for byte.
#[test]
fn prepass_normals_agree_across_draw_paths() {
    let targets: Vec<_> = meshlet_renderers()
        .into_iter()
        .map(|mut r| {
            let target = prepass(&mut r, &mut scene());
            assert_eq!(
                r.stats().raster_path,
                common::meshlet_path(&r),
                "the ball takes meshlets"
            );
            target
        })
        .collect();
    if let [a, b] = targets.as_slice() {
        assert_eq!(a.raw, b.raw, "both routes write the same prepass");
    }
}

/// The `prepass_normals` view shows the target: on the shapes, it is the `normals` view.
#[test]
fn the_prepass_normals_view_shows_the_target() {
    let Some(mut r) = renderer() else { return };
    let mut s = scene();
    let normals = s.render_mode(&mut r, W, H, ViewMode::normals);
    let shown = s.render_mode(&mut r, W, H, ViewMode::prepass_normals);
    let differing = normals
        .rgba
        .chunks(4)
        .zip(shown.rgba.chunks(4))
        .filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 3))
        .count();
    assert!(
        differing * 100 < normals.rgba.len() / 4,
        "{differing} pixels differ"
    );
}
