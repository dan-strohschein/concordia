//! Convex hull and compound colliders (M8 8.0a): the shapes fracture pieces need, with the same
//! hull navigation sees; triangle meshes and height fields (M21 21.41).

mod common;

use common::{DT, Sim};
use concordia_core::math::Vec3;
use concordia_physics::{
    BodyKind, Collider, ColliderShape, HEIGHT_FIELD_MAX, MeshError, RigidBody, check_height_field,
    check_triangle_mesh, height_field_mesh, hull_triangles,
};

fn cube(centre: Vec3, half: f32) -> Vec<Vec3> {
    (0..8)
        .map(|i| {
            let s = |bit: i32| if i & bit == 0 { -half } else { half };
            centre + Vec3::new(s(1), s(2), s(4))
        })
        .collect()
}

#[test]
fn a_convex_hull_collider_rests_like_its_box() {
    let mut sim = Sim::new();
    sim.ground();
    let hull = sim.spawn(
        Vec3::new(0.0, 3.0, 0.0),
        RigidBody::dynamic(),
        Collider::new(ColliderShape::ConvexHull {
            points: cube(Vec3::ZERO, 0.5),
        }),
    );
    let boxed = sim.cube(Vec3::new(3.0, 3.0, 0.0));
    sim.step(240);
    let (h, b) = (sim.pos(hull).y, sim.pos(boxed).y);
    assert!((h - b).abs() < 0.02, "hull {h}, box {b}");
}

#[test]
fn a_compound_collider_rests_on_its_lowest_part() {
    let mut sim = Sim::new();
    sim.ground();
    let parts = vec![cube(Vec3::ZERO, 0.5), cube(Vec3::new(0.0, 1.0, 0.0), 0.5)];
    let tower = sim.spawn(
        Vec3::new(0.0, 4.0, 0.0),
        RigidBody::dynamic(),
        Collider::new(ColliderShape::Compound { parts }),
    );
    let lone = sim.cube(Vec3::new(3.0, 4.0, 0.0));
    sim.step(240);
    let (t, c) = (sim.pos(tower).y, sim.pos(lone).y);
    assert!(
        (t - c).abs() < 0.02,
        "the lower part rests where a cube does: {t} vs {c}"
    );
}

#[test]
fn degenerate_hulls_and_compounds_are_reported_and_skipped() {
    let flat = vec![Vec3::ZERO, Vec3::X, Vec3::Z, Vec3::new(1.0, 0.0, 1.0)];
    let mut nan = cube(Vec3::ZERO, 0.5);
    nan[3].y = f32::NAN;
    let shapes = [
        ColliderShape::ConvexHull {
            points: flat.clone(),
        },
        ColliderShape::ConvexHull { points: nan },
        ColliderShape::ConvexHull {
            points: vec![Vec3::ZERO; 3],
        },
        ColliderShape::Compound { parts: vec![] },
        ColliderShape::Compound {
            parts: vec![cube(Vec3::ZERO, 0.5), flat],
        },
    ];
    let mut sim = Sim::new();
    let bad: Vec<_> = shapes
        .into_iter()
        .map(|shape| sim.spawn(Vec3::ZERO, RigidBody::dynamic(), Collider::new(shape)))
        .collect();
    let report = sim.physics.tick(&mut sim.world, DT).unwrap();
    let rejected: Vec<_> = report.rejected.iter().map(|(id, _)| *id).collect();
    assert_eq!(rejected.len(), bad.len(), "{report:?}");
    assert!(bad.iter().all(|id| rejected.contains(id)), "{report:?}");
    assert_eq!(sim.physics.body_count(), 0);
}

#[test]
fn hull_triangles_are_the_colliders_faces() {
    let tris = hull_triangles(&cube(Vec3::ZERO, 0.5)).unwrap();
    assert_eq!(tris.len(), 12);
    assert!(
        tris.iter()
            .flatten()
            .all(|v| (v.abs() - Vec3::splat(0.5)).abs().max_element() < 1e-3)
    );
    assert!(hull_triangles(&[Vec3::ZERO, Vec3::X, Vec3::Z, Vec3::ONE.with_y(0.0)]).is_err());
}

/// A 4 × 4 m floor as two triangles at `y`, wound to face up.
fn floor_mesh(y: f32) -> ColliderShape {
    ColliderShape::TriMesh {
        vertices: vec![
            Vec3::new(-2.0, y, -2.0),
            Vec3::new(2.0, y, -2.0),
            Vec3::new(2.0, y, 2.0),
            Vec3::new(-2.0, y, 2.0),
        ],
        triangles: vec![[0, 2, 1], [0, 3, 2]],
    }
}

/// A triangle mesh (M5 5.4b, Godot's concave shapes) holds what falls on it when static.
#[test]
fn a_static_triangle_mesh_holds_a_falling_body() {
    let mut sim = Sim::new();
    sim.spawn(
        Vec3::ZERO,
        RigidBody::fixed(),
        Collider::new(floor_mesh(0.0)),
    );
    let ball = sim.spawn(
        Vec3::new(0.0, 2.0, 0.0),
        RigidBody::dynamic(),
        Collider::new(ColliderShape::Sphere { radius: 0.5 }),
    );
    sim.step(240);
    let y = sim.pos(ball).y;
    assert!((y - 0.5).abs() < 0.05, "the ball rests on the mesh: {y}");
}

/// Meshes have no volume, so a dynamic one is refused, as are bad indices and empty meshes.
#[test]
fn dynamic_and_malformed_triangle_meshes_are_rejected() {
    let ColliderShape::TriMesh {
        vertices,
        triangles,
    } = floor_mesh(0.0)
    else {
        unreachable!()
    };
    let last = vertices.len() as u32;
    let mut nan = vertices.clone();
    nan[2].y = f32::NAN;
    let cases = [
        (
            BodyKind::Dynamic,
            vertices.clone(),
            triangles.clone(),
            MeshError::Dynamic,
        ),
        (
            BodyKind::Static,
            vertices.clone(),
            vec![[0, 1, last]],
            MeshError::IndexOutOfRange {
                triangle: 0,
                index: last,
                vertices: vertices.len(),
            },
        ),
        (BodyKind::Static, vertices.clone(), vec![], MeshError::Empty),
        (
            BodyKind::Kinematic,
            nan.clone(),
            triangles.clone(),
            MeshError::NonFinite(2),
        ),
    ];
    for (kind, v, t, expected) in &cases {
        assert_eq!(check_triangle_mesh(v, t, *kind), Err(expected.clone()));
    }
    // The highest valid index, and a kinematic body, are fine.
    let edge = vec![[0, 1, last - 1]];
    assert_eq!(
        check_triangle_mesh(&vertices, &edge, BodyKind::Kinematic),
        Ok(())
    );
    // The runtime rejects each such body with that error's message, and builds none of them.
    let mut sim = Sim::new();
    let ids = cases.clone().map(|(kind, v, t, _)| {
        let body = RigidBody {
            kind,
            ..RigidBody::default()
        };
        let shape = ColliderShape::TriMesh {
            vertices: v,
            triangles: t,
        };
        sim.spawn(Vec3::ZERO, body, Collider::new(shape))
    });
    let report = sim.physics.tick(&mut sim.world, DT).unwrap();
    for (id, (_, _, _, expected)) in ids.iter().zip(&cases) {
        let reason = report
            .rejected
            .iter()
            .find(|(e, _)| e == id)
            .map(|(_, r)| r.as_str())
            .unwrap_or_else(|| panic!("{expected:?} not rejected: {report:?}"));
        assert!(reason.contains(&expected.to_string()), "{reason}");
    }
    assert_eq!(sim.physics.body_count(), 0);
}

/// A height field (M21 21.41, Godot's `HeightMapShape3D`): a 3 × 3 grid, 2 m cells, centred, a
/// 1 m bump in the middle. Its mesh faces up and a ball rests on its height where it lands.
#[test]
fn a_static_height_field_holds_bodies_at_its_heights() {
    let heights = vec![0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0];
    let (vertices, triangles) = height_field_mesh(3, 3, 2.0, &heights);
    assert_eq!(vertices.len(), 9);
    assert_eq!(triangles.len(), 8);
    assert_eq!(vertices[0], Vec3::new(-2.0, 0.0, -2.0));
    assert_eq!(vertices[4], Vec3::new(0.0, 1.0, 0.0));
    for t in &triangles {
        let [a, b, c] = t.map(|i| vertices[i as usize]);
        assert!((b - a).cross(c - a).y > 0.0, "{t:?} faces up");
    }
    let mut sim = Sim::new();
    let field = ColliderShape::HeightField {
        width: 3,
        depth: 3,
        cell_size: 2.0,
        heights,
    };
    sim.spawn(Vec3::ZERO, RigidBody::fixed(), Collider::new(field));
    let ball = sim.spawn(
        Vec3::new(1.9, 3.0, 1.9),
        RigidBody::dynamic(),
        Collider::new(ColliderShape::Sphere { radius: 0.2 }),
    );
    sim.step(120);
    let p = sim.pos(ball);
    assert!(
        p.y > 0.1 && p.y < 1.0,
        "it rests on the slope, not through it: {p}"
    );
}

/// Bad height fields are refused: dynamic, sides out of range, a wrong height count, a bad
/// cell size, a non-finite height.
#[test]
fn malformed_height_fields_are_rejected() {
    let ok = vec![0.0; 4];
    let check = |w, d, cell, h: &[f32], kind| check_height_field(w, d, cell, h, kind);
    assert_eq!(check(2, 2, 1.0, &ok, BodyKind::Static), Ok(()));
    assert_eq!(
        check(2, 2, 1.0, &ok, BodyKind::Dynamic),
        Err(MeshError::Dynamic)
    );
    let shape = |w, d, n| MeshError::HeightField {
        width: w,
        depth: d,
        heights: n,
    };
    assert_eq!(check(1, 4, 1.0, &ok, BodyKind::Static), Err(shape(1, 4, 4)));
    assert_eq!(check(2, 3, 1.0, &ok, BodyKind::Static), Err(shape(2, 3, 4)));
    let too_big = HEIGHT_FIELD_MAX + 1;
    assert_eq!(
        check(too_big, 2, 1.0, &ok, BodyKind::Static),
        Err(shape(too_big, 2, 4))
    );
    assert_eq!(
        check(2, 2, 0.0, &ok, BodyKind::Static),
        Err(MeshError::CellSize)
    );
    assert_eq!(
        check(2, 2, f32::NAN, &ok, BodyKind::Static),
        Err(MeshError::CellSize)
    );
    let nan = vec![0.0, 0.0, f32::INFINITY, 0.0];
    assert_eq!(
        check(2, 2, 1.0, &nan, BodyKind::Static),
        Err(MeshError::NonFinite(2))
    );
}
