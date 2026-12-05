//! UV quality metrics (M15 15.0a): stretch, flips, overlaps, charts, utilisation, seams.

use concordia_unwrap::metrics::STRETCH_CAP;
use concordia_unwrap::{MetricSettings, MetricsError, UvMesh, UvMetrics, measure, uv_hash};
use proptest::prelude::*;

const EPS: f64 = 1e-9;

fn metrics(positions: &[[f32; 3]], indices: &[u32], uvs: &[[f32; 2]]) -> UvMetrics {
    let mesh = UvMesh {
        positions,
        indices,
        uvs,
    };
    measure(&mesh, &MetricSettings::default()).expect("valid mesh")
}

/// A unit square in XY split into two triangles, with UVs equal to XY.
fn unit_quad() -> (Vec<[f32; 3]>, Vec<u32>, Vec<[f32; 2]>) {
    let p = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.0, 1.0, 0.0],
    ];
    let uv = p.iter().map(|q: &[f32; 3]| [q[0], q[1]]).collect();
    (p, vec![0, 1, 2, 0, 2, 3], uv)
}

/// An n×n grid of quads over [0,1]² in XY, UVs from `f(x, y)`.
fn grid(n: u32, f: impl Fn(f32, f32) -> [f32; 2]) -> (Vec<[f32; 3]>, Vec<u32>, Vec<[f32; 2]>) {
    let mut p = Vec::new();
    for j in 0..=n {
        for i in 0..=n {
            p.push([i as f32 / n as f32, j as f32 / n as f32, 0.0]);
        }
    }
    let mut idx = Vec::new();
    for j in 0..n {
        for i in 0..n {
            let a = j * (n + 1) + i;
            idx.extend_from_slice(&[a, a + 1, a + n + 2, a, a + n + 2, a + n + 1]);
        }
    }
    let uv = p.iter().map(|q| f(q[0], q[1])).collect();
    (p, idx, uv)
}

/// A unit cube with each face its own chart: 24 vertices, face k's UVs in its own cell.
fn cut_cube() -> (Vec<[f32; 3]>, Vec<u32>, Vec<[f32; 2]>) {
    let faces: [[[f32; 3]; 4]; 6] = [
        [[0., 0., 0.], [0., 1., 0.], [1., 1., 0.], [1., 0., 0.]],
        [[0., 0., 1.], [1., 0., 1.], [1., 1., 1.], [0., 1., 1.]],
        [[0., 0., 0.], [1., 0., 0.], [1., 0., 1.], [0., 0., 1.]],
        [[0., 1., 0.], [0., 1., 1.], [1., 1., 1.], [1., 1., 0.]],
        [[0., 0., 0.], [0., 0., 1.], [0., 1., 1.], [0., 1., 0.]],
        [[1., 0., 0.], [1., 1., 0.], [1., 1., 1.], [1., 0., 1.]],
    ];
    let corners = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
    let (mut p, mut idx, mut uv) = (Vec::new(), Vec::new(), Vec::new());
    for (k, face) in faces.iter().enumerate() {
        let base = p.len() as u32;
        let (cx, cy) = ((k % 3) as f32 / 3.0, (k / 3) as f32 / 2.0);
        for (q, c) in face.iter().zip(corners) {
            p.push(*q);
            uv.push([cx + c[0] * 0.3, cy + c[1] * 0.3]);
        }
        idx.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    (p, idx, uv)
}

#[test]
fn isometric_map_has_unit_stretch() {
    let (p, i, uv) = grid(4, |x, y| [x, y]);
    let m = metrics(&p, &i, &uv);
    assert!((m.l2_stretch - 1.0).abs() < EPS, "{m:?}");
    assert!((m.linf_stretch - 1.0).abs() < EPS, "{m:?}");
    assert_eq!(
        (m.flips, m.overlaps, m.charts, m.out_of_unit_square),
        (0, 0, 1, 0)
    );
}

#[test]
fn stretch_is_scale_invariant() {
    // A similarity (rotation and scale) has unit stretch.
    let (p, i, _) = grid(4, |x, y| [x, y]);
    let rotated = |q: &[f32; 3]| {
        [
            0.1 + 0.3 * (0.6 * q[0] - 0.8 * q[1] + 0.8),
            0.1 + 0.3 * (0.8 * q[0] + 0.6 * q[1]),
        ]
    };
    let similar = metrics(&p, &i, &p.iter().map(rotated).collect::<Vec<_>>());
    assert!((similar.l2_stretch - 1.0).abs() < 1e-6, "{similar:?}");
    // A sheared, anisotropic map keeps its stretch when the mesh or its UVs are scaled.
    let sheared = |q: &[f32; 3]| [0.1 + 0.2 * q[0] + 0.05 * q[1], 0.1 + 0.4 * q[1]];
    let uv: Vec<[f32; 2]> = p.iter().map(sheared).collect();
    let base = metrics(&p, &i, &uv);
    assert!(base.l2_stretch > 1.01, "{base:?}");
    let big: Vec<[f32; 3]> = p
        .iter()
        .map(|q| [q[0] * 37.0, q[1] * 37.0, q[2] * 37.0])
        .collect();
    let small_uv: Vec<[f32; 2]> = uv.iter().map(|u| [u[0] * 0.5, u[1] * 0.5]).collect();
    for scaled in [metrics(&big, &i, &uv), metrics(&p, &i, &small_uv)] {
        assert!(
            (scaled.l2_stretch - base.l2_stretch).abs() < 1e-6,
            "{scaled:?} vs {base:?}"
        );
        assert!((scaled.linf_stretch - base.linf_stretch).abs() < 1e-6);
    }
}

#[test]
fn anisotropic_map_has_known_stretch() {
    // 3D is twice as wide as the UVs: after area normalisation Γ = √2 and γ = 1/√2.
    let (flat, i, uv) = grid(2, |x, y| [x, y]);
    let p: Vec<[f32; 3]> = flat.iter().map(|q| [q[0] * 2.0, q[1], 0.0]).collect();
    let m = metrics(&p, &i, &uv);
    let gamma_max = 2f64.sqrt();
    let gamma_min = 1.0 / 2f64.sqrt();
    let l2 = ((gamma_max * gamma_max + gamma_min * gamma_min) / 2.0).sqrt();
    assert!((m.linf_stretch - gamma_max).abs() < 1e-6, "{m:?}");
    assert!((m.l2_stretch - l2).abs() < 1e-6, "{m:?}");
}

#[test]
fn flipped_triangle_is_counted() {
    let (p, i, mut uv) = grid(3, |x, y| [x, y]);
    // Pull the centre-ish vertex (1,1) across its neighbours so some triangles fold over.
    let v = 4 + 1; // (1, 1) on a 4×4 vertex grid
    uv[v] = [0.9, 0.9];
    let m = metrics(&p, &i, &uv);
    assert!(m.flips > 0, "{m:?}");
    assert!(m.overlaps > 0, "a fold overlaps its neighbours: {m:?}");

    // A triangle collapsed to a line in UV with non-zero 3D area is a flip with capped stretch.
    let (p, i, mut uv) = unit_quad();
    uv[2] = [0.5, 0.0];
    let m = metrics(&p, &i, &uv);
    assert!(m.flips >= 1, "{m:?}");
    assert_eq!(m.linf_stretch, STRETCH_CAP);
    assert!(m.l2_stretch.is_finite() && m.l2_stretch <= STRETCH_CAP);
}

#[test]
fn mirrored_chart_is_not_a_flip() {
    let (p, i, uv) = grid(3, |x, y| [1.0 - x, y]);
    let m = metrics(&p, &i, &uv);
    assert_eq!(m.flips, 0, "{m:?}");
    assert!((m.l2_stretch - 1.0).abs() < EPS);
}

#[test]
fn coincident_charts_overlap() {
    // Two separate quads (not sharing vertices) mapped onto the same UV square.
    let (p, i, uv) = unit_quad();
    let p2: Vec<[f32; 3]> = p
        .iter()
        .chain(
            p.iter()
                .map(|q| [q[0], q[1], 1.0])
                .collect::<Vec<_>>()
                .iter(),
        )
        .copied()
        .collect();
    let mut i2 = i.clone();
    i2.extend(i.iter().map(|k| k + 4));
    let uv2: Vec<[f32; 2]> = uv.iter().chain(uv.iter()).copied().collect();
    let m = metrics(&p2, &i2, &uv2);
    assert_eq!(m.charts, 2, "{m:?}");
    // Each triangle overlaps its twin; across the shared diagonal they only touch.
    assert_eq!(m.overlaps, 2, "{m:?}");
}

#[test]
fn shared_edges_do_not_overlap() {
    let (p, i, uv) = grid(8, |x, y| [x, y]);
    assert_eq!(metrics(&p, &i, &uv).overlaps, 0);
    // Separate charts touching along an edge or at one vertex don't overlap either.
    let p = [
        [0., 0., 0.],
        [1., 0., 0.],
        [0., 1., 0.],
        [0., 0., 1.],
        [1., 0., 1.],
        [0., 1., 1.],
        [5., 5., 5.],
        [6., 5., 5.],
        [5., 6., 5.],
    ];
    let uv = [
        [0.0, 0.0],
        [0.5, 0.0],
        [0.0, 0.5],
        [0.5, 0.0],
        [0.0, 0.5],
        [0.5, 0.5],
        [0.5, 0.5],
        [1.0, 0.5],
        [0.5, 1.0],
    ];
    let m = metrics(&p, &[0, 1, 2, 3, 5, 4, 6, 7, 8], &uv);
    assert_eq!((m.charts, m.overlaps), (3, 0), "{m:?}");
}

#[test]
fn cut_cube_seam_length() {
    let (p, i, uv) = cut_cube();
    let m = metrics(&p, &i, &uv);
    assert_eq!(m.charts, 6, "{m:?}");
    assert!((m.seam_length - 12.0).abs() < EPS, "{m:?}");
    assert!(
        (m.seam_length_normalised - 12.0 / 6f64.sqrt()).abs() < EPS,
        "{m:?}"
    );
    assert_eq!((m.flips, m.overlaps), (0, 0), "{m:?}");
}

#[test]
fn full_square_utilisation_is_one() {
    let (p, i, uv) = unit_quad();
    let m = metrics(&p, &i, &uv);
    assert!((m.utilisation - 1.0).abs() < EPS, "{m:?}");
    // A quarter of the square, padding off, at a resolution that aligns with it: exactly 0.25.
    let quarter: Vec<[f32; 2]> = uv.iter().map(|u| [u[0] * 0.5, u[1] * 0.5]).collect();
    let mesh = UvMesh {
        positions: &p,
        indices: &i,
        uvs: &quarter,
    };
    let m = measure(
        &mesh,
        &MetricSettings {
            resolution: 64,
            padding_texels: 0,
        },
    )
    .unwrap();
    assert!((m.utilisation - 0.25).abs() < EPS, "{m:?}");
    // Padding counts as used: 2 texels around a 32×32 block at 64² makes 34×34.
    let m = measure(
        &mesh,
        &MetricSettings {
            resolution: 64,
            padding_texels: 2,
        },
    )
    .unwrap();
    assert!(
        (m.utilisation - (34.0 * 34.0) / (64.0 * 64.0)).abs() < EPS,
        "{m:?}"
    );
    // Charts outside the unit square are counted, not used.
    let outside: Vec<[f32; 2]> = uv.iter().map(|u| [u[0] + 1.5, u[1]]).collect();
    let m = metrics(&p, &i, &outside);
    assert_eq!((m.out_of_unit_square, m.utilisation), (2, 0.0), "{m:?}");
}

#[test]
fn charts_are_counted() {
    let (p, i, uv) = cut_cube();
    assert_eq!(metrics(&p, &i, &uv).charts, 6);
    // Faces 0 and 2 share the cube edge (0,0,0)-(1,0,0): give them the same UVs there to join them.
    let (p, i, mut uv) = cut_cube();
    uv[8] = uv[0]; // (0,0,0)
    uv[9] = uv[3]; // (1,0,0)
    let m = metrics(&p, &i, &uv);
    assert_eq!(m.charts, 5, "{m:?}");
    assert!((m.seam_length - 11.0).abs() < EPS, "{m:?}");
    let (p, i, uv) = grid(5, |x, y| [x, y]);
    assert_eq!(metrics(&p, &i, &uv).charts, 1);
}

#[test]
fn bad_input_is_refused_not_panicked() {
    let (p, i, uv) = unit_quad();
    let s = MetricSettings::default();
    let check = |positions: &[[f32; 3]], indices: &[u32], uvs: &[[f32; 2]], s: &MetricSettings| {
        measure(
            &UvMesh {
                positions,
                indices,
                uvs,
            },
            s,
        )
        .unwrap_err()
    };
    assert!(matches!(
        check(&p, &i[..5], &uv, &s),
        MetricsError::IndicesNotTriangles(5)
    ));
    assert!(matches!(
        check(&p, &[0, 1, 9], &uv, &s),
        MetricsError::IndexOutOfRange {
            at: 2,
            index: 9,
            ..
        }
    ));
    assert!(matches!(
        check(&p, &i, &uv[..3], &s),
        MetricsError::LengthMismatch {
            positions: 4,
            uvs: 3
        }
    ));
    let mut bad_p = p.clone();
    bad_p[1][2] = f32::NAN;
    assert!(matches!(
        check(&bad_p, &i, &uv, &s),
        MetricsError::NonFinitePosition(1)
    ));
    let mut bad_uv = uv.clone();
    bad_uv[3][0] = f32::INFINITY;
    assert!(matches!(
        check(&p, &i, &bad_uv, &s),
        MetricsError::NonFiniteUv(3)
    ));
    assert!(matches!(check(&p, &[], &uv, &s), MetricsError::NoTriangles));
    let zero_res = MetricSettings {
        resolution: 0,
        padding_texels: 0,
    };
    assert!(matches!(
        check(&p, &i, &uv, &zero_res),
        MetricsError::BadSettings {
            field: "resolution",
            ..
        }
    ));
    let huge_pad = MetricSettings {
        resolution: 16,
        padding_texels: 16,
    };
    assert!(matches!(
        check(&p, &i, &uv, &huge_pad),
        MetricsError::BadSettings {
            field: "padding_texels",
            ..
        }
    ));
    let huge_res = MetricSettings {
        resolution: 1 << 20,
        padding_texels: 0,
    };
    assert!(matches!(
        check(&p, &i, &uv, &huge_res),
        MetricsError::BadSettings {
            field: "resolution",
            ..
        }
    ));
    // Every message names its field.
    assert!(
        check(&p, &[0, 1, 9], &uv, &s)
            .to_string()
            .starts_with("indices")
    );
}

#[test]
fn degenerate_triangles_do_not_poison_results() {
    // Zero 3D area (repeated vertex) and zero UV area: skipped for stretch, no NaN anywhere.
    let p = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.], [0., 0., 0.]];
    let uv = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [0.0, 0.0]];
    let m = metrics(&p, &[0, 1, 2, 0, 3, 3, 0, 1, 3], &uv);
    for v in [
        m.l2_stretch,
        m.linf_stretch,
        m.utilisation,
        m.seam_length,
        m.seam_length_normalised,
    ] {
        assert!(v.is_finite(), "{m:?}");
    }
    assert_eq!(m.flips, 0, "zero 3D area is skipped, not a flip: {m:?}");
}

#[test]
fn measure_is_deterministic() {
    let (p, i, uv) = grid(16, |x, y| [x * x, y + 0.1 * x]);
    assert_eq!(metrics(&p, &i, &uv), metrics(&p, &i, &uv));
}

#[test]
fn uv_hash_is_stable() {
    let (_, i, uv) = unit_quad();
    let hex: String = uv_hash(&uv, &i)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(
        hex,
        "4999d59e652c3ac43e06116b3d4de76776164f9adbb87050fad8e9ba57d129a0"
    );
    let mut moved = uv.clone();
    moved[0][0] = f32::from_bits(moved[0][0].to_bits() + 1);
    assert_ne!(uv_hash(&moved, &i), uv_hash(&uv, &i));
    // The split between UVs and indices is part of the hash.
    assert_ne!(uv_hash(&uv[..3], &i), uv_hash(&uv, &i));
}

proptest! {
    /// Any non-singular affine UV map of a mesh keeps L2 stretch finite and ≥ 1.
    #[test]
    fn affine_maps_keep_l2_stretch_finite_and_at_least_one(
        m00 in -4.0f32..4.0, m01 in -4.0f32..4.0, m10 in -4.0f32..4.0, m11 in -4.0f32..4.0,
        tx in -2.0f32..2.0, ty in -2.0f32..2.0, bend in 0.0f32..1.0,
    ) {
        prop_assume!((m00 * m11 - m01 * m10).abs() > 1e-2);
        let (mut p, i, _) = grid(6, |x, y| [x, y]);
        for q in &mut p { q[2] = bend * (q[0] * 3.0).sin() * q[1]; }
        let uv: Vec<[f32; 2]> = p.iter().map(|q| [m00 * q[0] + m01 * q[1] + tx, m10 * q[0] + m11 * q[1] + ty]).collect();
        let m = metrics(&p, &i, &uv);
        prop_assert!(m.l2_stretch.is_finite(), "{m:?}");
        prop_assert!(m.l2_stretch >= 1.0 - 1e-9, "{m:?}");
        prop_assert!(m.linf_stretch >= m.l2_stretch - 1e-9, "{m:?}");
        prop_assert_eq!(m.flips, 0);
        prop_assert_eq!(m.overlaps, 0);
    }
}
