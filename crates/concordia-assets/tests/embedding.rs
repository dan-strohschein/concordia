//! The render surface of an embedded mesh (M8 8.10a): `Embedding::deform`, the CPU reference of
//! the renderer's GPU pass.

use concordia_assets::{Embedded, Embedding, vertex_normals};
use concordia_core::math::Vec3;

/// A 2 × 1 m strip of two squares in the XY plane (six vertices, four triangles, facing +z).
fn strip() -> (Vec<Vec3>, Vec<u32>) {
    let positions = vec![
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(1.0, 0.0, 0.0),
        Vec3::new(2.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
        Vec3::new(1.0, 1.0, 0.0),
        Vec3::new(2.0, 1.0, 0.0),
    ];
    let indices = vec![0, 1, 4, 0, 4, 3, 1, 2, 5, 1, 5, 4];
    (positions, indices)
}

/// Render vertices: the left square's centre lifted 1 cm, the crease's middle, and the right
/// square's centre.
fn on_strip() -> Embedding {
    let third = 1.0 / 3.0;
    Embedding(vec![
        Embedded {
            triangle: 0,
            weights: [third, third, third],
            offset: 0.01,
        },
        Embedded {
            triangle: 2,
            weights: [0.5, 0.0, 0.5],
            offset: 0.0,
        },
        Embedded {
            triangle: 2,
            weights: [third, third, third],
            offset: 0.0,
        },
    ])
}

const TANGENTS: [[f32; 4]; 3] = [
    [1.0, 0.0, 0.0, 1.0],
    [1.0, 0.0, 0.0, -1.0],
    [0.0, 1.0, 1.0, 1.0],
];

fn close(a: Vec3, b: Vec3) -> bool {
    a.distance(b) < 1e-5
}

#[test]
fn deform_at_rest_gives_the_embedded_surface_facing_the_sheet() {
    let (sim, indices) = strip();
    let embedding = on_strip();
    let out = embedding.deform(&sim, &indices, &TANGENTS);
    assert_eq!(out.positions, embedding.apply(&sim, &indices));
    assert!(close(
        out.positions[0],
        Vec3::new(2.0 / 3.0, 1.0 / 3.0, 0.01)
    ));
    assert!(
        out.normals.iter().all(|n| close(*n, Vec3::Z)),
        "{:?}",
        out.normals
    );
    assert_eq!(out.tangents[0], [1.0, 0.0, 0.0, 1.0]);
    assert_eq!(out.tangents[1][3], -1.0, "the bitangent sign is kept");
    let t = Vec3::new(out.tangents[2][0], out.tangents[2][1], out.tangents[2][2]);
    assert!(
        close(t, Vec3::Y),
        "the part along the normal is removed: {t}"
    );
}

#[test]
fn deform_follows_a_folded_sheet_with_smooth_normals() {
    let (mut sim, indices) = strip();
    // Fold the right square up to stand along +z: it now faces -x.
    sim[2] = Vec3::new(1.0, 0.0, 1.0);
    sim[5] = Vec3::new(1.0, 1.0, 1.0);
    let out = on_strip().deform(&sim, &indices, &TANGENTS);
    assert!(close(
        out.positions[2],
        Vec3::new(1.0, 1.0 / 3.0, 2.0 / 3.0)
    ));
    // Each render normal is its corners' area-weighted normals blended by its weights.
    let points: Vec<[f32; 3]> = sim.iter().map(|p| p.to_array()).collect();
    let smooth: Vec<Vec3> = vertex_normals(&points, &indices)
        .into_iter()
        .map(Vec3::from_array)
        .collect();
    let third = 1.0 / 3.0;
    let expected = [
        (smooth[0] + smooth[1] + smooth[4]) * third,
        (smooth[1] + smooth[5]) * 0.5,
        (smooth[1] + smooth[2] + smooth[5]) * third,
    ];
    for (got, want) in out.normals.iter().zip(expected) {
        assert!(close(*got, want.normalize()), "{got} {want}");
    }
    assert!(
        out.normals[1].x < -0.5 && out.normals[1].z > 0.1,
        "between the faces at the crease"
    );
    for (n, t) in out.normals.iter().zip(&out.tangents) {
        let t = Vec3::new(t[0], t[1], t[2]);
        assert!(
            n.dot(t).abs() < 1e-5 && (t.length() - 1.0).abs() < 1e-5,
            "{n} {t}"
        );
    }
}

#[test]
fn vertex_normals_weigh_each_triangle_by_its_area() {
    // A big triangle facing +z and a small one facing +x share vertex 0.
    let positions = [
        [0.0, 0.0, 0.0],
        [2.0, 0.0, 0.0],
        [0.0, 2.0, 0.0],
        [0.0, 0.0, 1.0],
        [0.0, 1.0, 0.0],
    ];
    let normals = vertex_normals(&positions, &[0, 1, 2, 0, 4, 3]);
    let n0 = Vec3::from_array(normals[0]);
    assert!(close(n0, Vec3::new(1.0, 0.0, 4.0).normalize()), "{n0}");
    assert_eq!(normals[1], [0.0, 0.0, 1.0]);
}
