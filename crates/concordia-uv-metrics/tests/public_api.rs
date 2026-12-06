//! The public API from outside the crate: the functions agree with each other on one layout
//! (`measure`, `utilisation_of`, `touched_texels`, `chart_layout`), share one validation, and
//! `uv_hash` hashes exactly the documented bytes. The metrics' own definitions are tested in
//! `concordia-unwrap/tests/metrics.rs` (through the re-export) and in the unit tests.

use concordia_uv_metrics::{
    MetricSettings, MetricsError, UvMesh, chart_layout, measure, touched_texels, utilisation_of,
    uv_hash,
};

/// Two unit-square quads in 3D (z = 0 and z = 1, so they don't weld), laid out as two
/// separate charts: one in the lower-left quarter, one in the upper-right quarter.
fn two_charts() -> (Vec<[f32; 3]>, Vec<u32>, Vec<[f32; 2]>) {
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    for (z, origin) in [(0.0, [0.0625, 0.0625]), (1.0, [0.5625, 0.5625])] {
        let base = positions.len() as u32;
        for [x, y] in [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]] {
            positions.push([x, y, z]);
            uvs.push([origin[0] + x * 0.375, origin[1] + y * 0.375]);
        }
        indices.extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    (positions, indices, uvs)
}

fn settings() -> MetricSettings {
    MetricSettings {
        resolution: 64,
        padding_texels: 2,
    }
}

/// The mesh's UV triangles, as `touched_texels` takes them.
fn uv_triangles(indices: &[u32], uvs: &[[f32; 2]]) -> Vec<[[f32; 2]; 3]> {
    indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| t.map(|i| uvs[i as usize]))
        .collect()
}

#[test]
fn measure_reports_a_known_two_chart_layout() {
    let (positions, indices, uvs) = two_charts();
    let mesh = UvMesh {
        positions: &positions,
        indices: &indices,
        uvs: &uvs,
    };
    let m = measure(&mesh, &settings()).unwrap();
    assert_eq!(m.charts, 2);
    assert_eq!((m.flips, m.overlaps, m.out_of_unit_square), (0, 0, 0));
    // Each chart is a uniformly scaled copy of its square: no stretch at all.
    assert!((m.l2_stretch - 1.0).abs() < 1e-9, "{m:?}");
    assert!((m.linf_stretch - 1.0).abs() < 1e-9, "{m:?}");
    // Every edge of a chart is its own boundary, and the quads don't share one: no seams.
    assert_eq!(m.seam_length, 0.0);
    // Each chart covers 24 × 24 texels from texel 4, so with 2 texels of padding 28 × 28 each.
    let expected = 2.0 * 28.0 * 28.0 / (64.0 * 64.0);
    assert!((m.utilisation - expected).abs() < 1e-12, "{m:?}");
}

#[test]
fn utilisation_of_is_measures_utilisation() {
    let (positions, indices, uvs) = two_charts();
    let mesh = UvMesh {
        positions: &positions,
        indices: &indices,
        uvs: &uvs,
    };
    for padding_texels in [0, 1, 2, 5] {
        let s = MetricSettings {
            padding_texels,
            ..settings()
        };
        let m = measure(&mesh, &s).unwrap();
        assert_eq!(utilisation_of(&mesh, &s).unwrap(), m.utilisation);
    }
}

#[test]
fn chart_layout_agrees_with_measure_and_touched_texels() {
    let (positions, indices, uvs) = two_charts();
    let mesh = UvMesh {
        positions: &positions,
        indices: &indices,
        uvs: &uvs,
    };
    let s = settings();
    let m = measure(&mesh, &s).unwrap();
    let layout = chart_layout(&mesh, &s).unwrap();
    let touched = touched_texels(&uv_triangles(&indices, &uvs), s.resolution).unwrap();

    assert_eq!(layout.resolution, s.resolution);
    assert_eq!(layout.charts.len() as u32, m.charts);
    let marked: Vec<bool> = layout.texel_chart.iter().map(|c| *c != 0).collect();
    assert_eq!(marked, touched, "a chart marks exactly the touched texels");
    let texels: u32 = layout.charts.iter().map(|c| c.texels).sum();
    assert_eq!(texels as usize, touched.iter().filter(|t| **t).count());
    for chart in &layout.charts {
        assert_eq!(chart.texels, 24 * 24, "{chart:?}");
        assert!((chart.area - 1.0).abs() < 1e-12, "{chart:?}");
    }
    let padded = layout.padded.iter().filter(|p| **p).count() as f64;
    assert_eq!(
        padded / f64::from(s.resolution * s.resolution),
        m.utilisation,
        "the padded texels are what utilisation counts"
    );
    for z in [0.0, 1.0] {
        let near = |c: &[f64; 3]| {
            c.iter()
                .zip([0.5, 0.5, z])
                .all(|(a, b)| (a - b).abs() < 1e-12)
        };
        assert!(
            layout.charts.iter().any(|c| near(&c.centroid)),
            "a chart centred on its quad at z = {z}: {:?}",
            layout.charts
        );
    }
}

#[test]
fn every_entry_point_refuses_the_same_bad_input() {
    let (positions, indices, mut uvs) = two_charts();
    uvs[5] = [f32::NAN, 0.5];
    let mesh = UvMesh {
        positions: &positions,
        indices: &indices,
        uvs: &uvs,
    };
    let s = settings();
    let want = MetricsError::NonFiniteUv(5);
    assert_eq!(measure(&mesh, &s).unwrap_err(), want);
    assert_eq!(utilisation_of(&mesh, &s).unwrap_err(), want);
    assert_eq!(chart_layout(&mesh, &s).unwrap_err(), want);

    let (positions, indices, uvs) = two_charts();
    let mesh = UvMesh {
        positions: &positions,
        indices: &indices,
        uvs: &uvs,
    };
    let too_big = MetricSettings {
        resolution: concordia_uv_metrics::MAX_RESOLUTION + 1,
        padding_texels: 2,
    };
    for err in [
        measure(&mesh, &too_big).unwrap_err(),
        utilisation_of(&mesh, &too_big).unwrap_err(),
        chart_layout(&mesh, &too_big).unwrap_err(),
        touched_texels(&uv_triangles(&indices, &uvs), too_big.resolution).unwrap_err(),
    ] {
        assert!(
            matches!(
                err,
                MetricsError::BadSettings {
                    field: "resolution",
                    ..
                }
            ),
            "{err:?}"
        );
    }
}

#[test]
fn uv_hash_hashes_the_documented_bytes() {
    let (_, indices, uvs) = two_charts();
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&(uvs.len() as u64).to_le_bytes());
    for c in uvs.iter().flatten() {
        bytes.extend_from_slice(&c.to_bits().to_le_bytes());
    }
    bytes.extend_from_slice(&(indices.len() as u64).to_le_bytes());
    for i in &indices {
        bytes.extend_from_slice(&i.to_le_bytes());
    }
    assert_eq!(uv_hash(&uvs, &indices), *blake3::hash(&bytes).as_bytes());

    // Bits, not values: -0.0 and 0.0 hash differently even though `measure` treats them alike.
    let mut negated = uvs.clone();
    negated[0][0] = -0.0;
    let mut zero = uvs.clone();
    zero[0][0] = 0.0;
    assert_ne!(uv_hash(&negated, &indices), uv_hash(&zero, &indices));
}
