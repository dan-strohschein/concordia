//! Chart masks on a texel grid (`asset.uv_layout`, M15 15.4d): which chart each texel belongs to,
//! the padding around the charts, and where each chart is on the model.

use super::topology::Topology;
use super::{MetricSettings, MetricsError, Tri, UvMesh, coverage};

/// A UV set's charts rasterised with utilisation's texel rule.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartLayout {
    /// Texels per side.
    pub resolution: u32,
    /// Per texel, row-major from v = 0: 0 where no chart touches it, else 1 + the lowest chart that does.
    pub texel_chart: Vec<u32>,
    /// Per texel: within `padding_texels` of a touched texel (a square dilation, as utilisation counts).
    pub padded: Vec<bool>,
    /// Each chart, numbered as [`crate::measure`] counts them.
    pub charts: Vec<ChartInfo>,
}

/// Where one chart is on the model.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChartInfo {
    /// Total 3D area of its triangles.
    pub area: f64,
    /// Area-weighted 3D centroid (the plain mean of its triangles' centroids when it has no area).
    pub centroid: [f64; 3],
    /// Texels marked with this chart in [`ChartLayout::texel_chart`].
    pub texels: u32,
}

/// Rasterises `mesh`'s charts on a `settings.resolution²` grid, padded by `settings.padding_texels`.
pub fn chart_layout(
    mesh: &UvMesh<'_>,
    settings: &MetricSettings,
) -> Result<ChartLayout, MetricsError> {
    super::validate(mesh, settings)?;
    let res = settings.resolution as usize;
    let tris = super::triangles(mesh);
    let topo = Topology::build(mesh);
    let texel_chart = mark_charts(&tris, &topo.chart_of, res);
    let touched: Vec<bool> = texel_chart.iter().map(|c| *c != 0).collect();
    let padded = coverage::dilate(&touched, res, settings.padding_texels as usize);
    let charts = chart_infos(mesh, &tris, &topo, &texel_chart);
    Ok(ChartLayout {
        resolution: settings.resolution,
        texel_chart,
        padded,
        charts,
    })
}

/// Each texel's chart label (1 + chart), the lowest where charts overlap, so the order is irrelevant.
fn mark_charts(tris: &[Tri], chart_of: &[u32], res: usize) -> Vec<u32> {
    let mut texel_chart = vec![0u32; res * res];
    for (t, chart) in tris.iter().zip(chart_of) {
        let label = chart + 1;
        coverage::for_each_touched(t.uv, res, |i| {
            let cell = &mut texel_chart[i];
            if *cell == 0 || label < *cell {
                *cell = label;
            }
        });
    }
    texel_chart
}

/// Each chart's area, centroid and owned texels, summed in face order.
fn chart_infos(
    mesh: &UvMesh<'_>,
    tris: &[Tri],
    topo: &Topology,
    texel_chart: &[u32],
) -> Vec<ChartInfo> {
    let n = topo.charts as usize;
    let mut area = vec![0.0f64; n];
    let mut weighted = vec![[0.0f64; 3]; n];
    let mut mean = vec![[0.0f64; 3]; n];
    let mut faces = vec![0u32; n];
    for (t, chart) in tris.iter().zip(&topo.chart_of) {
        let c = *chart as usize;
        let centre = triangle_centroid(t.corners.map(|i| mesh.positions[i as usize]));
        area[c] += t.area3d;
        faces[c] += 1;
        for k in 0..3 {
            weighted[c][k] += centre[k] * t.area3d;
            mean[c][k] += centre[k];
        }
    }
    let mut texels = vec![0u32; n];
    for label in texel_chart.iter().filter(|l| **l != 0) {
        texels[*label as usize - 1] += 1;
    }
    (0..n)
        .map(|c| {
            debug_assert!(faces[c] > 0, "every chart has a face");
            let centroid = match area[c] > 0.0 {
                true => weighted[c].map(|v| v / area[c]),
                false => mean[c].map(|v| v / f64::from(faces[c])),
            };
            ChartInfo {
                area: area[c],
                centroid,
                texels: texels[c],
            }
        })
        .collect()
}

/// The mean of a triangle's three corners, in `f64`.
fn triangle_centroid(p: [[f32; 3]; 3]) -> [f64; 3] {
    let [a, b, c] = p.map(|q| q.map(f64::from));
    [0, 1, 2].map(|k| (a[k] + b[k] + c[k]) / 3.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::touched_texels;

    /// Two unit squares side by side in 3D, each a chart: A maps to the lower-left quarter of UV
    /// space, B to the upper-right quarter.
    fn two_charts() -> (Vec<[f32; 3]>, Vec<[f32; 2]>, Vec<u32>) {
        let square = |x: f32| {
            [
                [x, 0.0, 0.0],
                [x + 1.0, 0.0, 0.0],
                [x + 1.0, 1.0, 0.0],
                [x, 1.0, 0.0],
            ]
        };
        let positions = [square(0.0), square(2.0)].concat();
        let uvs = vec![
            [0.0, 0.0],
            [0.5, 0.0],
            [0.5, 0.5],
            [0.0, 0.5],
            [0.5, 0.5],
            [1.0, 0.5],
            [1.0, 1.0],
            [0.5, 1.0],
        ];
        (positions, uvs, vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7])
    }

    fn layout(positions: &[[f32; 3]], uvs: &[[f32; 2]], indices: &[u32]) -> ChartLayout {
        let mesh = UvMesh {
            positions,
            indices,
            uvs,
        };
        let settings = MetricSettings {
            resolution: 16,
            padding_texels: 1,
        };
        chart_layout(&mesh, &settings).unwrap()
    }

    fn corners(uvs: &[[f32; 2]], indices: &[u32]) -> Vec<[[f32; 2]; 3]> {
        indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| t.map(|i| uvs[i as usize]))
            .collect()
    }

    #[test]
    fn every_touched_texel_has_its_chart_and_no_other_does() {
        let (p, uv, idx) = two_charts();
        let l = layout(&p, &uv, &idx);
        let touched = touched_texels(&corners(&uv, &idx), 16).unwrap();
        assert_eq!(l.texel_chart.len(), 256);
        for (i, (chart, t)) in l.texel_chart.iter().zip(&touched).enumerate() {
            assert_eq!(*chart != 0, *t, "texel {i}");
        }
        // Row 0 is v = 0: A's lower-left texel; B's upper-right one.
        assert_eq!(l.texel_chart[0], 1);
        assert_eq!(l.texel_chart[255], 2);
        assert_eq!(l.charts.len(), 2);
        let marked = |c: u32| l.texel_chart.iter().filter(|t| **t == c).count() as u32;
        assert_eq!(l.charts[0].texels, marked(1));
        assert_eq!(l.charts[1].texels, marked(2));
    }

    #[test]
    fn overlapping_texels_take_the_lowest_chart() {
        let (p, mut uv, idx) = two_charts();
        // B now covers the same quarter as A.
        for q in &mut uv[4..] {
            *q = [q[0] - 0.5, q[1] - 0.5];
        }
        let l = layout(&p, &uv, &idx);
        assert!(
            l.texel_chart.iter().all(|c| *c != 2),
            "A wins every shared texel"
        );
        assert_eq!(l.charts[1].texels, 0);
        assert!(l.charts[0].texels > 0);
    }

    #[test]
    fn the_lowest_chart_wins_even_when_a_higher_one_is_drawn_first() {
        let (p, mut uv, _) = two_charts();
        for q in &mut uv[4..] {
            *q = [q[0] - 0.5, q[1] - 0.5];
        }
        // A's second triangle comes after B's two, so B touches the shared texels first.
        let idx = [0, 1, 2, 4, 5, 6, 4, 6, 7, 0, 2, 3];
        let l = layout(&p, &uv, &idx);
        assert_eq!(l.charts.len(), 2);
        assert!(
            l.texel_chart.iter().all(|c| *c != 2),
            "A wins every shared texel"
        );
        assert_eq!(l.charts[1].texels, 0);
    }

    #[test]
    fn the_centroid_is_weighted_by_triangle_area() {
        // Triangle areas 2 and 0.5: the weighted centroid is (1.4, 0.4), the plain mean (1, 0.5).
        let positions = vec![
            [0.0, 0.0, 0.0],
            [4.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ];
        let uvs: Vec<[f32; 2]> = positions.iter().map(|q| [q[0] / 4.0, q[1] / 4.0]).collect();
        let l = layout(&positions, &uvs, &[0, 1, 2, 0, 2, 3]);
        assert_eq!(l.charts.len(), 1);
        assert!((l.charts[0].area - 2.5).abs() < 1e-12, "{:?}", l.charts[0]);
        let [x, y, z] = l.charts[0].centroid;
        assert!(
            (x - 1.4).abs() < 1e-12 && (y - 0.4).abs() < 1e-12 && z == 0.0,
            "{x} {y} {z}"
        );
    }

    #[test]
    fn padding_lands_beside_an_asymmetric_chart() {
        // A strip over texels x 2..=9 of row 12 (16², padding 1): far from the diagonal, so a
        // padding written at its transpose (rows 1..=10 of columns 11..=13) would show.
        let t = 1.0 / 16.0;
        let positions = vec![
            [0.0, 0.0, 0.0],
            [8.0, 0.0, 0.0],
            [8.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ];
        let uvs = vec![
            [2.0 * t, 12.0 * t],
            [10.0 * t, 12.0 * t],
            [10.0 * t, 13.0 * t],
            [2.0 * t, 13.0 * t],
        ];
        let l = layout(&positions, &uvs, &[0, 1, 2, 0, 2, 3]);
        for y in 0..16 {
            for x in 0..16 {
                let i = y * 16 + x;
                let chart = y == 12 && (2..=9).contains(&x);
                let padded = (11..=13).contains(&y) && (1..=10).contains(&x);
                assert_eq!(l.texel_chart[i] != 0, chart, "chart at ({x}, {y})");
                assert_eq!(l.padded[i], padded, "padding at ({x}, {y})");
            }
        }
    }

    #[test]
    fn padding_rings_the_charts() {
        let (p, uv, idx) = two_charts();
        let l = layout(&p, &uv, &idx);
        let at = |x: usize, y: usize| y * 16 + x;
        // A covers texels 0..8 on both axes (its edge at u = 0.5 touches no texel past 7).
        assert!(l.padded[at(7, 7)] && l.texel_chart[at(7, 7)] != 0);
        assert!(l.padded[at(8, 0)], "one texel of padding right of A");
        assert_eq!(l.texel_chart[at(8, 0)], 0);
        assert!(
            !l.padded[at(9, 0)],
            "two texels away is outside the padding"
        );
        for (i, (chart, pad)) in l.texel_chart.iter().zip(&l.padded).enumerate() {
            assert!(*chart == 0 || *pad, "a chart texel is padded too: {i}");
        }
    }

    #[test]
    fn charts_report_their_area_and_centroid() {
        let (p, uv, idx) = two_charts();
        let l = layout(&p, &uv, &idx);
        let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-12);
        assert_eq!(l.charts[0].area, 1.0);
        assert_eq!(l.charts[1].area, 1.0);
        assert!(
            near(l.charts[0].centroid, [0.5, 0.5, 0.0]),
            "{:?}",
            l.charts[0]
        );
        assert!(
            near(l.charts[1].centroid, [2.5, 0.5, 0.0]),
            "{:?}",
            l.charts[1]
        );
    }

    #[test]
    fn a_chart_without_area_is_placed_at_its_triangles_mean() {
        let positions = vec![[1.0, 2.0, 3.0]; 3];
        let uvs = vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        let l = layout(&positions, &uvs, &[0, 1, 2]);
        assert_eq!(l.charts.len(), 1);
        assert_eq!(l.charts[0].area, 0.0);
        assert_eq!(l.charts[0].centroid, [1.0, 2.0, 3.0]);
    }

    #[test]
    fn bad_input_is_refused() {
        let (p, uv, idx) = two_charts();
        let mesh = UvMesh {
            positions: &p,
            indices: &idx,
            uvs: &uv[..7],
        };
        assert!(matches!(
            chart_layout(&mesh, &MetricSettings::default()),
            Err(MetricsError::LengthMismatch { .. })
        ));
        let mesh = UvMesh { uvs: &uv, ..mesh };
        let zero = MetricSettings {
            resolution: 0,
            padding_texels: 0,
        };
        assert!(matches!(
            chart_layout(&mesh, &zero),
            Err(MetricsError::BadSettings {
                field: "resolution",
                ..
            })
        ));
    }
}
