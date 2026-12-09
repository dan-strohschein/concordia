//! Parametric primitives (M21 21.4): vertex counts, bounds, outward normals agreeing with the
//! winding, UVs in range, refused parameters and byte-stable output.

use concordia_assets::{MAX_PRIMITIVE_VERTICES, MeshData, PlaneFacing, Primitive, flip_faces};

fn all() -> Vec<(&'static str, Primitive)> {
    vec![
        (
            "box",
            Primitive::Box {
                size: [1.0, 2.0, 3.0],
                subdivide: [1, 2, 0],
            },
        ),
        (
            "sphere",
            Primitive::Sphere {
                radius: 0.5,
                height: 1.0,
                radial_segments: 16,
                // Eight bands: a row on the equator.
                rings: 7,
                hemisphere: false,
            },
        ),
        (
            "hemisphere",
            Primitive::Sphere {
                radius: 0.5,
                height: 0.5,
                radial_segments: 16,
                // Godot flattens the lower half; a row on the equator gives the full width.
                rings: 7,
                hemisphere: true,
            },
        ),
        (
            "capsule",
            Primitive::Capsule {
                radius: 0.5,
                height: 2.0,
                radial_segments: 16,
                rings: 4,
            },
        ),
        (
            "cylinder",
            Primitive::Cylinder {
                top_radius: 0.5,
                bottom_radius: 0.5,
                height: 2.0,
                radial_segments: 16,
                rings: 2,
                cap_top: true,
                cap_bottom: true,
            },
        ),
        (
            "cone",
            Primitive::Cylinder {
                top_radius: 0.0,
                bottom_radius: 1.0,
                height: 1.0,
                radial_segments: 12,
                rings: 0,
                cap_top: true,
                cap_bottom: true,
            },
        ),
        (
            "plane",
            Primitive::Plane {
                size: [2.0, 2.0],
                subdivide: [3, 1],
                center_offset: [0.0; 3],
                facing: PlaneFacing::Y,
            },
        ),
        (
            "quad",
            Primitive::Plane {
                size: [1.0, 1.0],
                subdivide: [0, 0],
                center_offset: [0.0; 3],
                facing: PlaneFacing::Z,
            },
        ),
        (
            "prism",
            Primitive::Prism {
                left_to_right: 0.5,
                size: [1.0, 1.0, 1.0],
            },
        ),
        (
            "torus",
            Primitive::Torus {
                inner_radius: 0.5,
                outer_radius: 1.0,
                rings: 24,
                ring_segments: 12,
            },
        ),
    ]
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Triangles whose geometric normal points against their vertices' normals.
fn misfacing(m: &MeshData) -> usize {
    m.indices
        .as_chunks::<3>()
        .0
        .iter()
        .filter(|t| {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| m.positions[i as usize]);
            let face = cross(sub(b, a), sub(c, a));
            let n = t
                .iter()
                .map(|&i| m.normals[i as usize])
                .fold([0.0; 3], |s, n| [s[0] + n[0], s[1] + n[1], s[2] + n[2]]);
            dot(face, n) < 0.0
        })
        .count()
}

#[test]
fn every_primitive_has_its_vertex_count_unit_normals_and_uvs_in_range() {
    for (name, p) in all() {
        let m = p.build().unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(m.positions.len() as u64, p.vertex_count(), "{name}");
        assert_eq!(m.normals.len(), m.positions.len(), "{name}");
        assert_eq!(m.uv0.len(), m.positions.len(), "{name}");
        assert!(m.tangents.is_empty(), "{name}: tangents are the caller's");
        assert!(!m.indices.is_empty() && m.indices.len() % 3 == 0, "{name}");
        assert!(
            m.indices.iter().all(|&i| (i as usize) < m.positions.len()),
            "{name}"
        );
        for n in &m.normals {
            assert!((dot(*n, *n).sqrt() - 1.0).abs() < 1e-4, "{name}: {n:?}");
        }
        for uv in &m.uv0 {
            assert!(
                uv.iter().all(|c| (-1e-6..=1.0 + 1e-6).contains(c)),
                "{name}: {uv:?}"
            );
        }
        assert_eq!(
            misfacing(&m),
            0,
            "{name}: triangles agree with their normals"
        );
    }
}

#[test]
fn bounds_match_the_parameters() {
    let cases: [(&str, [f32; 3], [f32; 3]); 7] = [
        ("box", [-0.5, -1.0, -1.5], [0.5, 1.0, 1.5]),
        ("sphere", [-0.5, -0.5, -0.5], [0.5, 0.5, 0.5]),
        ("hemisphere", [-0.5, 0.0, -0.5], [0.5, 0.5, 0.5]),
        ("capsule", [-0.5, -1.0, -0.5], [0.5, 1.0, 0.5]),
        ("cylinder", [-0.5, -1.0, -0.5], [0.5, 1.0, 0.5]),
        ("plane", [-1.0, 0.0, -1.0], [1.0, 0.0, 1.0]),
        ("quad", [-0.5, -0.5, 0.0], [0.5, 0.5, 0.0]),
    ];
    let shapes = all();
    for (name, lo, hi) in cases {
        let p = &shapes.iter().find(|s| s.0 == name).unwrap().1;
        let (min, max) = p.build().unwrap().aabb;
        for k in 0..3 {
            assert!((min[k] - lo[k]).abs() < 1e-3, "{name} min {min:?}");
            assert!((max[k] - hi[k]).abs() < 1e-3, "{name} max {max:?}");
        }
    }
    let (min, max) = Primitive::Torus {
        inner_radius: 0.5,
        outer_radius: 1.0,
        rings: 64,
        ring_segments: 32,
    }
    .build()
    .unwrap()
    .aabb;
    assert!(
        (max[0] - 1.0).abs() < 1e-3 && (max[1] - 0.25).abs() < 1e-3,
        "{min:?} {max:?}"
    );
}

/// The box's faces sit in Godot's 3×2 atlas: front (+Z) in the top-left cell, top (+Y) in the
/// bottom middle.
#[test]
fn the_box_uses_the_three_by_two_atlas() {
    let m = Primitive::Box {
        size: [1.0; 3],
        subdivide: [0; 3],
    }
    .build()
    .unwrap();
    let cell_of = |want: [f32; 3]| {
        let (lo, hi) = m
            .normals
            .iter()
            .zip(&m.uv0)
            .filter(|(n, _)| **n == want)
            .fold(([1.0f32; 2], [0.0f32; 2]), |(lo, hi), (_, uv)| {
                (
                    [lo[0].min(uv[0]), lo[1].min(uv[1])],
                    [hi[0].max(uv[0]), hi[1].max(uv[1])],
                )
            });
        (
            (lo[0] * 3.0).round() as u32,
            (lo[1] * 2.0).round() as u32,
            hi,
        )
    };
    assert_eq!(cell_of([0.0, 0.0, 1.0]).0, 0);
    assert_eq!(cell_of([0.0, 0.0, 1.0]).1, 0);
    assert_eq!(
        (cell_of([1.0, 0.0, 0.0]).0, cell_of([1.0, 0.0, 0.0]).1),
        (1, 0)
    );
    assert_eq!(
        (cell_of([0.0, 1.0, 0.0]).0, cell_of([0.0, 1.0, 0.0]).1),
        (1, 1)
    );
    assert_eq!(
        (cell_of([0.0, -1.0, 0.0]).0, cell_of([0.0, -1.0, 0.0]).1),
        (2, 1)
    );
}

#[test]
fn degenerate_parameters_are_refused() {
    let bad = [
        Primitive::Box {
            size: [0.0, 1.0, 1.0],
            subdivide: [0; 3],
        },
        Primitive::Sphere {
            radius: f32::NAN,
            height: 1.0,
            radial_segments: 8,
            rings: 4,
            hemisphere: false,
        },
        Primitive::Sphere {
            radius: 1.0,
            height: 1.0,
            radial_segments: 2,
            rings: 4,
            hemisphere: false,
        },
        Primitive::Capsule {
            radius: 2.0,
            height: 1.0,
            radial_segments: 8,
            rings: 1,
        },
        Primitive::Cylinder {
            top_radius: 0.0,
            bottom_radius: 0.0,
            height: 1.0,
            radial_segments: 8,
            rings: 0,
            cap_top: true,
            cap_bottom: true,
        },
        Primitive::Torus {
            inner_radius: 1.0,
            outer_radius: 1.0,
            rings: 8,
            ring_segments: 8,
        },
        Primitive::Plane {
            size: [1.0, 1.0],
            subdivide: [u32::MAX, u32::MAX],
            center_offset: [0.0; 3],
            facing: PlaneFacing::Y,
        },
    ];
    for p in bad {
        let err = p.build().expect_err("refused");
        assert!(!err.reason.is_empty(), "{p:?}");
    }
    assert!(
        Primitive::Box {
            size: [1.0; 3],
            subdivide: [5000; 3]
        }
        .vertex_count()
            > MAX_PRIMITIVE_VERTICES
    );
}

#[test]
fn building_twice_gives_identical_meshes_and_flipping_turns_them_inside_out() {
    for (name, p) in all() {
        let a = p.build().unwrap();
        assert_eq!(a, p.build().unwrap(), "{name}");
        let mut f = a.clone();
        flip_faces(&mut f);
        assert_eq!(f.indices.len(), a.indices.len());
        assert_eq!(
            misfacing(&f),
            0,
            "{name}: flipped triangles agree with flipped normals"
        );
        assert!(
            f.normals
                .iter()
                .zip(&a.normals)
                .all(|(x, y)| *x == y.map(|c| -c))
        );
    }
}
