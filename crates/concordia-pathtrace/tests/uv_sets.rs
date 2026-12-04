//! The second UV set in the path tracer's scene (M5 5.0): kept per triangle corner when every
//! vertex has one, the first set standing in otherwise, and a point carries both.

use concordia_assets::{Material, MeshData, Slab};
use concordia_core::math::{Mat4, Vec2, Vec3};
use concordia_pathtrace::{Scene, SceneBuilder};
use concordia_render_types::Camera;

/// One triangle: uv0 its corners on the unit square, `uv1` as given.
fn triangle(uv1: Vec<[f32; 2]>) -> MeshData {
    MeshData {
        positions: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        uv0: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]],
        uv1,
        indices: vec![0, 1, 2],
        ..MeshData::default()
    }
}

fn scene(mesh: &MeshData) -> Scene {
    let mut b = SceneBuilder::new();
    let id = b.mesh(mesh).unwrap();
    let m = b.material(&Material::from_slab(Slab::default())).unwrap();
    b.instance(id, Mat4::from_translation(Vec3::new(2.0, 0.0, 0.0)), m);
    b.camera(
        Mat4::from_translation(Vec3::new(0.0, 5.0, 0.0)),
        &Camera::default(),
    );
    b.build().unwrap()
}

/// Barycentrics of corners 1 and 2 at the point (u, w) = (0.25, 0.5).
const AT: (f32, f32) = (0.25, 0.5);

#[test]
fn a_point_carries_both_uv_sets() {
    let s = scene(&triangle(vec![[0.5, 0.5], [0.9, 0.5], [0.5, 0.1]]));
    let (u, w) = AT;
    assert_eq!(s.uv(0, 0, u, w), Vec2::new(0.25, 0.5));
    let uv1 = s.uv1(0, 0, u, w);
    assert!((uv1 - Vec2::new(0.6, 0.3)).length() < 1e-6, "{uv1}");
    let p = s.uv_point(0, 0, u, w);
    assert_eq!((p.uv0, p.uv1), (s.uv(0, 0, u, w), uv1));
    assert!(
        (p.world - Vec3::new(2.25, 0.0, 0.5)).length() < 1e-6,
        "{}",
        p.world
    );
    assert!(
        (p.object - Vec3::new(0.25, 0.0, 0.5)).length() < 1e-6,
        "{}",
        p.object
    );
}

#[test]
fn a_mesh_without_a_second_set_reads_its_first() {
    let (u, w) = AT;
    let s = scene(&triangle(Vec::new()));
    assert!(s.uv1s[0].is_empty());
    assert_eq!(s.uv1(0, 0, u, w), s.uv(0, 0, u, w));
    // A second set short of the vertices is no set at all (never read past its end).
    let s = scene(&triangle(vec![[0.5, 0.5]]));
    assert!(s.uv1s[0].is_empty(), "{:?}", s.uv1s[0]);
    assert_eq!(s.uv1(0, 0, u, w), s.uv(0, 0, u, w));
}
