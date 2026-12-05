//! Chart segmentation: greedy growth from seeds by normal deviation (after Sander et al. 2003, Lévy et al. 2002).

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::geom::{V3, add, cross, dot, length, normalize, scale, sub};
use crate::topology::{NONE, Topology};

/// Per-face unit normals (`None` when degenerate) and 3D areas.
#[derive(Debug, Clone)]
pub(crate) struct FaceGeometry {
    /// Unit normal, or `None` for a zero-area face.
    pub normals: Vec<Option<V3>>,
    /// Triangle area.
    pub areas: Vec<f64>,
    /// Triangle centroid.
    pub centroids: Vec<V3>,
}

/// Computes every face's normal and area.
pub(crate) fn face_geometry(topo: &Topology) -> FaceGeometry {
    let centroids = topo
        .faces
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|v| topo.positions[v as usize]);
            scale(add(add(a, b), c), 1.0 / 3.0)
        })
        .collect();
    let (normals, areas) = topo
        .faces
        .iter()
        .map(|t| {
            let [a, b, c] = t.map(|v| topo.positions[v as usize]);
            let n = cross(sub(b, a), sub(c, a));
            let degenerate = t[0] == t[1] || t[1] == t[2] || t[0] == t[2];
            let unit = if degenerate { None } else { normalize(n) };
            (unit, if unit.is_some() { 0.5 * length(n) } else { 0.0 })
        })
        .unzip();
    FaceGeometry {
        normals,
        areas,
        centroids,
    }
}

/// Limits on how a chart grows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct GrowLimits {
    /// Largest normal deviation from the chart's average normal, in degrees.
    pub max_angle_degrees: f64,
    /// A face joins only within this many radii (of a disk with the chart's area) of the seed.
    pub compactness: f64,
}

/// Splits the faces into charts; each chart is an ascending face list, charts in seed order.
pub(crate) fn segment(topo: &Topology, geo: &FaceGeometry, limits: GrowLimits) -> Vec<Vec<u32>> {
    debug_assert!(
        limits.max_angle_degrees > 0.0
            && limits.max_angle_degrees < 90.0
            && limits.compactness > 0.0
    );
    let max_cost = 1.0 - libm::cos(limits.max_angle_degrees.to_radians());
    let mut chart_of = vec![NONE; topo.faces.len()];
    let mut charts: Vec<Vec<u32>> = Vec::new();
    for seed in seed_order(geo) {
        if chart_of[seed as usize] == NONE {
            let id = charts.len() as u32;
            charts.push(grow(
                seed,
                id,
                topo,
                geo,
                (max_cost, limits.compactness),
                &mut chart_of,
            ));
        }
    }
    adopt_degenerate_faces(topo, &mut chart_of, &mut charts);
    for chart in &mut charts {
        chart.sort_unstable();
    }
    charts
}

/// Non-degenerate faces by area, largest first, ties by face index.
fn seed_order(geo: &FaceGeometry) -> Vec<u32> {
    let mut order: Vec<u32> = (0..geo.areas.len() as u32)
        .filter(|&f| geo.normals[f as usize].is_some())
        .collect();
    order.sort_by(|&a, &b| {
        geo.areas[b as usize]
            .total_cmp(&geo.areas[a as usize])
            .then(a.cmp(&b))
    });
    order
}

/// Grows chart `id` from `seed` over neighbours whose normal stays within the cone and that keep the chart compact.
fn grow(
    seed: u32,
    id: u32,
    topo: &Topology,
    geo: &FaceGeometry,
    (max_cost, compactness): (f64, f64),
    chart_of: &mut [u32],
) -> Vec<u32> {
    let mut faces = Vec::new();
    let mut normal_sum = [0.0; 3];
    let mut area = 0.0;
    let origin = geo.centroids[seed as usize];
    let mut heap = BinaryHeap::new();
    heap.push(Reverse((0u64, seed)));
    while let Some(Reverse((_, f))) = heap.pop() {
        if chart_of[f as usize] != NONE {
            continue;
        }
        let Some(n) = geo.normals[f as usize] else {
            continue;
        };
        let cost = deviation(n, normal_sum);
        let radius = ((area + geo.areas[f as usize]) / std::f64::consts::PI).sqrt();
        if cost > max_cost || length(sub(geo.centroids[f as usize], origin)) > compactness * radius
        {
            continue;
        }
        area += geo.areas[f as usize];
        chart_of[f as usize] = id;
        faces.push(f);
        normal_sum = add(normal_sum, scale(n, geo.areas[f as usize]));
        for &g in &topo.neighbours[f as usize] {
            if g != NONE
                && chart_of[g as usize] == NONE
                && let Some(m) = geo.normals[g as usize]
            {
                heap.push(Reverse((deviation(m, normal_sum).to_bits(), g)));
            }
        }
    }
    faces
}

/// `1 - cos` of the angle between `n` and the chart's average normal, never negative.
fn deviation(n: V3, normal_sum: V3) -> f64 {
    normalize(normal_sum).map_or(0.0, |avg| (1.0 - dot(n, avg)).max(0.0))
}

/// Gives each degenerate face to its first charted neighbour (repeating until stable), else its own chart.
fn adopt_degenerate_faces(topo: &Topology, chart_of: &mut [u32], charts: &mut Vec<Vec<u32>>) {
    loop {
        let mut changed = false;
        for f in 0..chart_of.len() {
            if chart_of[f] != NONE {
                continue;
            }
            if let Some(&g) = topo.neighbours[f]
                .iter()
                .find(|&&g| g != NONE && chart_of[g as usize] != NONE)
            {
                chart_of[f] = chart_of[g as usize];
                charts[chart_of[f] as usize].push(f as u32);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    for (f, chart) in chart_of.iter_mut().enumerate() {
        if *chart == NONE {
            *chart = charts.len() as u32;
            charts.push(vec![f as u32]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::topology::build;

    fn cube() -> (Vec<[f32; 3]>, Vec<u32>) {
        let p: Vec<[f32; 3]> = (0..8)
            .map(|i| [(i & 1) as f32, ((i >> 1) & 1) as f32, ((i >> 2) & 1) as f32])
            .collect();
        let quads = [
            [0, 2, 3, 1],
            [4, 5, 7, 6],
            [0, 1, 5, 4],
            [2, 6, 7, 3],
            [0, 4, 6, 2],
            [1, 3, 7, 5],
        ];
        let i = quads
            .iter()
            .flat_map(|q| [q[0], q[1], q[2], q[0], q[2], q[3]])
            .collect();
        (p, i)
    }

    fn charts_of(p: &[[f32; 3]], i: &[u32]) -> Vec<Vec<u32>> {
        let topo = build(p, i);
        segment(
            &topo,
            &face_geometry(&topo),
            GrowLimits {
                max_angle_degrees: 60.0,
                compactness: f64::INFINITY,
            },
        )
    }

    #[test]
    fn a_cube_has_one_chart_per_side() {
        let (p, i) = cube();
        let charts = charts_of(&p, &i);
        assert_eq!(charts.len(), 6);
        // Equal areas: seeds go in face order, so the first chart is the first side.
        assert_eq!(charts[0], vec![0, 1]);
        assert_eq!(charts[5], vec![10, 11]);
        assert!(
            charts
                .iter()
                .all(|c| c.len() == 2 && c[1] == c[0] + 1 && c[0] % 2 == 0)
        );
    }

    #[test]
    fn a_flat_grid_is_one_chart() {
        let n = 5u32;
        let p: Vec<[f32; 3]> = (0..=n)
            .flat_map(|y| (0..=n).map(move |x| [x as f32, y as f32, 0.0]))
            .collect();
        let i: Vec<u32> = (0..n)
            .flat_map(|y| {
                (0..n).flat_map(move |x| {
                    let v = y * (n + 1) + x;
                    [v, v + 1, v + n + 2, v, v + n + 2, v + n + 1]
                })
            })
            .collect();
        assert_eq!(charts_of(&p, &i), vec![(0..2 * n * n).collect::<Vec<_>>()]);
    }

    #[test]
    fn degenerate_faces_join_a_neighbouring_chart() {
        // A quad plus a zero-area sliver on its bottom edge.
        let p = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.5, 0.0, 0.0],
        ];
        let charts = charts_of(&p, &[0, 1, 2, 0, 2, 3, 1, 0, 4, 4, 4, 0]);
        assert_eq!(charts.iter().map(Vec::len).sum::<usize>(), 4);
        assert_eq!(charts[0], vec![0, 1, 2]);
    }

    #[test]
    fn compactness_cuts_a_ring_into_pieces() {
        let n = 64u32;
        let p: Vec<[f32; 3]> = (0..n)
            .flat_map(|k| {
                let a = std::f64::consts::TAU * f64::from(k) / f64::from(n);
                [1.0f64, 1.3].map(|r| [(r * a.cos()) as f32, (r * a.sin()) as f32, 0.0])
            })
            .collect();
        let i: Vec<u32> = (0..n)
            .flat_map(|k| {
                let (a, b) = (2 * k, 2 * ((k + 1) % n));
                [a, b, b + 1, a, b + 1, a + 1]
            })
            .collect();
        let topo = build(&p, &i);
        let geo = face_geometry(&topo);
        let loose = segment(
            &topo,
            &geo,
            GrowLimits {
                max_angle_degrees: 60.0,
                compactness: f64::INFINITY,
            },
        );
        let compact = segment(
            &topo,
            &geo,
            GrowLimits {
                max_angle_degrees: 60.0,
                compactness: 2.5,
            },
        );
        assert_eq!(loose.len(), 1);
        assert!(compact.len() > 1, "{}", compact.len());
    }

    #[test]
    fn a_degenerate_face_behind_another_is_adopted_too() {
        // Face 0 (E A F) touches only face 1 (B A E), which touches the quad; both are collinear slivers.
        let p = [
            [0.0, 0.0, 0.0],  // A
            [1.0, 0.0, 0.0],  // B
            [1.0, 1.0, 0.0],  // C
            [0.0, 1.0, 0.0],  // D
            [0.5, 0.0, 0.0],  // E
            [0.25, 0.0, 0.0], // F
        ];
        let charts = charts_of(&p, &[4, 0, 5, 1, 0, 4, 0, 1, 2, 0, 2, 3]);
        assert_eq!(charts, vec![vec![0, 1, 2, 3]]);
    }
}
