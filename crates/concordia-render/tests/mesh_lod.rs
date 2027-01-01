//! Mesh levels of detail (M21 21.89, ADR-0525): the fidelity check against Godot's documented
//! rule (draw the coarsest level whose screen-space error stays within `threshold_pixels`, 1 by
//! default, over `lod_bias`). A dense sphere is drawn at several distances in full and with its
//! levels; the chosen level must be the one that rule picks, its triangles must be what the GPU
//! drew, and its silhouette must stay within a pixel of the full mesh's.

mod common;

use common::{Scene, pixel, renderer, unlit};
use concordia_assets::{MeshData, MeshLod, MeshRenderer};
use concordia_cluster::{ClusterInput, build_lods};
use concordia_core::math::{Quat, Vec3};
use concordia_render::{Camera, LodBias, LodView, Msaa, Projection, Renderer, Tonemap};

const SIZE: u32 = 256;
const FOV: f32 = std::f32::consts::FRAC_PI_3;

/// A unit sphere of 4096 triangles with its levels of detail.
fn sphere() -> MeshData {
    let mut mesh = concordia_assets::shapes::sphere(1.0, 64, 32);
    let input = ClusterInput::new(&mesh.positions, &mesh.indices, None).unwrap();
    mesh.lods = build_lods(&input)
        .unwrap()
        .into_iter()
        .map(|l| MeshLod {
            indices: l.indices,
            error: l.error,
        })
        .collect();
    mesh
}

fn camera() -> Camera {
    Camera {
        projection: Projection::Perspective {
            fov_y: FOV,
            near: 0.1,
            far: 500.0,
        },
        clear: [0.0, 0.0, 0.0, 1.0],
        msaa: Msaa::Off,
        tonemap: Tonemap::Linear,
        exposure_ev100: 0.0,
        ..Camera::reference()
    }
}

/// An unlit white sphere at the origin seen from `distance` along +Z, with `bias` if any.
fn stage(mesh: &MeshData, distance: f32, bias: Option<f32>) -> Scene {
    let mut s = Scene::new();
    let material = s.material("white", unlit([1.0; 4]));
    let mesh = s.assets.insert_mesh("sphere", mesh.clone());
    let id = s.entity(Vec3::ZERO, Quat::IDENTITY, Vec3::ONE);
    let r = MeshRenderer {
        mesh,
        material,
        cast_shadows: false,
        ..Default::default()
    };
    s.world.insert(id, r).unwrap();
    if let Some(bias) = bias {
        s.world.insert(id, LodBias { bias }).unwrap();
    }
    s.camera(Vec3::new(0.0, 0.0, distance), Vec3::ZERO, camera());
    s
}

/// The covered pixels and the triangles drawn, at `threshold` pixels of allowed error.
fn draw(r: &mut Renderer, s: &mut Scene, threshold: f32) -> (Vec<bool>, u64) {
    r.set_lod_threshold(threshold).unwrap();
    let image = s.render(r, SIZE, SIZE);
    let mask = (0..SIZE * SIZE)
        .map(|i| pixel(&image, i % SIZE, i / SIZE)[0] > 127)
        .collect();
    (mask, r.stats().triangles)
}

/// The most pixels any differing pixel lies from the full mesh's silhouette (0: none differ).
fn silhouette_error(full: &[bool], lod: &[bool]) -> u32 {
    let at = |x: i64, y: i64| full[(y * SIZE as i64 + x) as usize];
    let n = SIZE as i64;
    let mut worst = 0;
    for (i, _) in full
        .iter()
        .zip(lod)
        .enumerate()
        .filter(|(_, (a, b))| a != b)
    {
        let (x, y) = (i as i64 % n, i as i64 / n);
        let reach = (1..8)
            .find(|r| {
                (-r..=*r).any(|dy| {
                    (-r..=*r).any(|dx| {
                        let (qx, qy) = (x + dx, y + dy);
                        (0..n).contains(&qx) && (0..n).contains(&qy) && at(qx, qy) == lod[i]
                    })
                })
            })
            .unwrap_or(8) as u32;
        worst = worst.max(reach);
    }
    worst
}

/// The level Godot's rule picks and its error in pixels, at `distance` with `bias`.
fn expected(mesh: &MeshData, distance: f32, bias: f32) -> (usize, f32) {
    let view = LodView::new(
        Vec3::new(0.0, 0.0, distance),
        &camera().projection,
        SIZE,
        1.0,
    );
    let bounds = (Vec3::splat(-1.0), Vec3::splat(1.0));
    let level = view.pick(mesh.lods.iter().map(|l| l.error), bounds, 1.0, bias);
    let px = match level {
        0 => 0.0,
        k => mesh.lods[k - 1].error * view.pixels_per_unit(bounds),
    };
    (level, px)
}

fn triangles_at(mesh: &MeshData, level: usize) -> u64 {
    match level {
        0 => mesh.indices.len() as u64 / 3,
        k => mesh.lods[k - 1].indices.len() as u64 / 3,
    }
}

#[test]
fn levels_follow_godots_pixel_threshold_and_keep_the_silhouette_within_a_pixel() {
    let Some(mut r) = renderer() else { return };
    let mesh = sphere();
    assert!(mesh.lods.len() >= 3, "{} levels", mesh.lods.len());
    let full_triangles = triangles_at(&mesh, 0);
    let mut coarsest = 0;
    for distance in [3.0, 6.0, 12.0, 24.0, 48.0, 96.0] {
        let mut s = stage(&mesh, distance, None);
        let (full, drawn_full) = draw(&mut r, &mut s, 0.0);
        let (lod, drawn_lod) = draw(&mut r, &mut s, 1.0);
        let (level, px) = expected(&mesh, distance, 1.0);
        let err = silhouette_error(&full, &lod);
        eprintln!(
            "distance {distance}: level {level} ({px:.2} px), triangles {drawn_full} -> \
             {drawn_lod}, silhouette {err} px"
        );
        assert_eq!(drawn_full, full_triangles, "before: always in full");
        assert_eq!(drawn_lod, triangles_at(&mesh, level), "at {distance}");
        assert!(px <= 1.0, "level {level} shows {px} px at {distance}");
        assert!(err <= 1, "silhouette moved {err} px at {distance}");
        coarsest = coarsest.max(level);
    }
    assert!(coarsest >= 2, "far away the sphere should drop detail");
}

#[test]
fn lod_bias_trades_detail_as_godots_lod_bias_does() {
    let Some(mut r) = renderer() else { return };
    let mesh = sphere();
    let distance = 12.0;
    let neutral = expected(&mesh, distance, 1.0).0;
    let low = expected(&mesh, distance, 0.25);
    assert!(low.0 > neutral, "bias 0.25 keeps {} vs {neutral}", low.0);
    assert!(low.1 <= 4.0, "bias 0.25 allows 4 px, got {}", low.1);
    let mut s = stage(&mesh, distance, Some(0.25));
    let (full, _) = draw(&mut r, &mut s, 0.0);
    let (lod, drawn) = draw(&mut r, &mut s, 1.0);
    assert_eq!(drawn, triangles_at(&mesh, low.0));
    assert!(silhouette_error(&full, &lod) <= 4);
    let mut s = stage(&mesh, distance, Some(0.0));
    let (_, coarsest) = draw(&mut r, &mut s, 1.0);
    assert_eq!(
        coarsest,
        triangles_at(&mesh, mesh.lods.len()),
        "bias 0: the coarsest"
    );
    let mut s = stage(&mesh, distance, Some(4.0));
    let (_, kept) = draw(&mut r, &mut s, 1.0);
    assert!(
        kept >= triangles_at(&mesh, neutral),
        "bias 4 keeps more detail"
    );
}

/// An object covering fewer pixels than `min_object_pixels` isn't drawn (M7 7.0d); by default
/// every size is.
#[test]
fn objects_below_the_least_size_are_not_drawn() {
    let Some(mut r) = renderer() else { return };
    // 222 px per unit one unit away: 40 m off the sphere's box (√3 m round) is 19 px across.
    let mut s = stage(&sphere(), 40.0, None);
    assert!(draw(&mut r, &mut s, 1.0).1 > 0, "drawn by default");
    r.set_min_object_pixels(18.0).unwrap();
    assert!(draw(&mut r, &mut s, 1.0).1 > 0, "just large enough");
    r.set_min_object_pixels(21.0).unwrap();
    let (covered, triangles) = draw(&mut r, &mut s, 1.0);
    assert_eq!(triangles, 0, "too small");
    assert!(!covered.contains(&true));
    assert!(r.set_min_object_pixels(-1.0).is_err());
}
