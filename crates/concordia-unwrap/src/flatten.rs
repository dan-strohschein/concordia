//! Flattens one chart, splitting it in two and retrying while the result flips or overlaps itself.

use crate::geom::{
    V2, V3, add, convex_hull, cross, dot, length, polygon_area2, scale, signed_area2, sub,
};
use crate::lscm::{ChartMesh, SolverLimits, flatten};
use crate::stretch::max_stretch;
use crate::topology::{NONE, Topology};

/// A flattened, valid piece of a chart.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FlatPiece {
    /// Source faces (ascending).
    pub faces: Vec<u32>,
    /// Welded vertex of each local vertex.
    pub vertices: Vec<u32>,
    /// Local triangles (same order as `faces`).
    pub triangles: Vec<[u32; 3]>,
    /// UV of each local vertex, in 3D units.
    pub uvs: Vec<V2>,
    /// Total 3D area of the faces.
    pub area: f64,
}

/// When a flattened piece is good enough to keep.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PieceLimits {
    /// Largest worst-triangle stretch.
    pub max_stretch: f64,
    /// Smallest ratio of the piece's UV area to its convex hull's area (packability).
    pub min_hull_fill: f64,
    /// Pieces with less 3D area than this skip the hull-fill test (small pieces pack anywhere).
    pub hull_fill_min_area: f64,
    /// Splits deeper than this keep any valid piece; an invalid one becomes single triangles.
    pub max_split_depth: u32,
}

/// No limits beyond validity.
#[cfg(test)]
const ANY: PieceLimits = PieceLimits {
    max_stretch: f64::INFINITY,
    min_hull_fill: 0.0,
    hull_fill_min_area: 0.0,
    max_split_depth: 64,
};

/// Flattens `faces` (ascending) into valid pieces within `keep`, in a deterministic order.
///
/// Past `keep.max_split_depth` splits a valid piece is kept as it is and an invalid one becomes single triangles.
pub(crate) fn flatten_chart(
    topo: &Topology,
    faces: &[u32],
    limits: SolverLimits,
    keep: PieceLimits,
) -> Vec<FlatPiece> {
    let mut pieces = Vec::new();
    let mut pending = vec![(faces.to_vec(), 0u32)];
    while let Some((faces, depth)) = pending.pop() {
        let piece = flatten_piece(topo, faces, limits);
        if piece.faces.len() == 1 {
            pieces.push(ensure_valid_single(topo, piece));
        } else if is_good(topo, &piece, keep) {
            pieces.push(piece);
        } else if depth >= keep.max_split_depth {
            if is_valid(&piece) {
                pieces.push(piece);
            } else {
                // Reverse so the lowest face is processed (and emitted) first.
                pending.extend(piece.faces.iter().rev().map(|&f| (vec![f], depth)));
            }
        } else {
            // Reverse so the first half is processed (and emitted) first.
            pending.extend(
                split(topo, &piece.faces)
                    .into_iter()
                    .rev()
                    .map(|part| (part, depth + 1)),
            );
        }
    }
    pieces
}

/// A one-triangle piece, laid out exactly when LSCM left a solid triangle invalid.
fn ensure_valid_single(topo: &Topology, mut piece: FlatPiece) -> FlatPiece {
    debug_assert_eq!(piece.faces.len(), 1);
    let finite = piece.uvs.iter().flatten().all(|c| c.is_finite());
    if !finite || (piece.area > 0.0 && !is_valid(&piece)) {
        let layout = lay_out_triangle(
            topo.faces[piece.faces[0] as usize].map(|w| topo.positions[w as usize]),
        );
        for (k, &local) in piece.triangles[0].iter().enumerate() {
            piece.uvs[local as usize] = layout[k];
        }
    }
    piece
}

/// Builds the local mesh of `faces` and flattens it with LSCM.
fn flatten_piece(topo: &Topology, faces: Vec<u32>, limits: SolverLimits) -> FlatPiece {
    let mut local = std::collections::BTreeMap::new();
    let mut vertices = Vec::new();
    let mut triangles = Vec::with_capacity(faces.len());
    for &f in &faces {
        triangles.push(topo.faces[f as usize].map(|w| {
            *local.entry(w).or_insert_with(|| {
                vertices.push(w);
                (vertices.len() - 1) as u32
            })
        }));
    }
    let chart = ChartMesh {
        positions: vertices
            .iter()
            .map(|&w| topo.positions[w as usize])
            .collect(),
        triangles,
    };
    let uvs = flatten(&chart, limits);
    let area = chart
        .triangles
        .iter()
        .map(|t| triangle_area(&chart, *t))
        .sum();
    FlatPiece {
        faces,
        vertices,
        triangles: chart.triangles,
        uvs,
        area,
    }
}

/// An isometric layout of one triangle: corner 0 at the origin, corner 1 on +u, counter-clockwise.
fn lay_out_triangle([p0, p1, p2]: [V3; 3]) -> [V2; 3] {
    let (e1, e2) = (sub(p1, p0), sub(p2, p0));
    let x2 = length(e1);
    if !(x2 > 0.0 && x2.is_finite()) {
        return [[0.0, 0.0], [0.0, 0.0], [length(e2), 0.0]];
    }
    [
        [0.0, 0.0],
        [x2, 0.0],
        [dot(e2, e1) / x2, length(cross(e1, e2)) / x2],
    ]
}

/// 3D area of a local triangle.
fn triangle_area(chart: &ChartMesh, t: [u32; 3]) -> f64 {
    let [a, b, c] = t.map(|v| chart.positions[v as usize]);
    0.5 * length(cross(sub(b, a), sub(c, a)))
}

/// Valid, within the stretch limit and compact enough to pack well.
fn is_good(topo: &Topology, piece: &FlatPiece, keep: PieceLimits) -> bool {
    is_valid(piece)
        && piece_stretch(topo, piece) <= keep.max_stretch
        && (piece.area < keep.hull_fill_min_area || hull_fill(piece) >= keep.min_hull_fill)
}

/// The piece's UV area over its convex hull's area (1 for convex pieces).
fn hull_fill(piece: &FlatPiece) -> f64 {
    let area2: f64 = piece
        .triangles
        .iter()
        .map(|t| {
            signed_area2(
                piece.uvs[t[0] as usize],
                piece.uvs[t[1] as usize],
                piece.uvs[t[2] as usize],
            )
            .abs()
        })
        .sum();
    let hull = polygon_area2(&convex_hull(&piece.uvs));
    if hull > 0.0 { area2 / hull } else { 1.0 }
}

/// The piece's worst-triangle stretch.
fn piece_stretch(topo: &Topology, piece: &FlatPiece) -> f64 {
    let positions: Vec<V3> = piece
        .vertices
        .iter()
        .map(|&w| topo.positions[w as usize])
        .collect();
    max_stretch(&positions, &piece.triangles, &piece.uvs)
}

/// True when every non-degenerate triangle keeps its orientation and the boundary does not cross itself.
fn is_valid(piece: &FlatPiece) -> bool {
    piece
        .uvs
        .iter()
        .all(|uv| uv[0].is_finite() && uv[1].is_finite())
        && !has_flips(piece)
        && !boundary_self_intersects(&piece.uvs, &boundary_edges(&piece.triangles))
}

/// A triangle with distinct corners whose UV area is not positive.
fn has_flips(piece: &FlatPiece) -> bool {
    piece.triangles.iter().any(|t| {
        let distinct = t[0] != t[1] && t[1] != t[2] && t[0] != t[2];
        let [a, b, c] = t.map(|v| piece.uvs[v as usize]);
        distinct && signed_area2(a, b, c) <= 0.0
    })
}

/// Edges used by exactly one triangle, sorted.
fn boundary_edges(triangles: &[[u32; 3]]) -> Vec<(u32, u32)> {
    let mut edges: Vec<(u32, u32)> = triangles
        .iter()
        .flat_map(|t| (0..3).map(move |k| (t[k].min(t[(k + 1) % 3]), t[k].max(t[(k + 1) % 3]))))
        .filter(|e| e.0 != e.1)
        .collect();
    edges.sort_unstable();
    edges
        .chunk_by(|a, b| a == b)
        .filter(|g| g.len() == 1)
        .map(|g| g[0])
        .collect()
}

/// Whether two boundary edges without a shared vertex cross, found through a uniform grid.
fn boundary_self_intersects(uvs: &[V2], edges: &[(u32, u32)]) -> bool {
    if edges.len() < 2 {
        return false;
    }
    let (lo, hi) = bounds(uvs, edges);
    let side = (edges.len() as f64).sqrt().ceil().clamp(1.0, 512.0) as usize;
    let extent = [
        (hi[0] - lo[0]).max(f64::MIN_POSITIVE),
        (hi[1] - lo[1]).max(f64::MIN_POSITIVE),
    ];
    let cell = |p: f64, axis: usize| {
        (((p - lo[axis]) / extent[axis] * side as f64) as usize).min(side - 1)
    };
    let mut grid: Vec<Vec<u32>> = vec![Vec::new(); side * side];
    for (e, &(a, b)) in edges.iter().enumerate() {
        let (pa, pb) = (uvs[a as usize], uvs[b as usize]);
        for y in cell(pa[1].min(pb[1]), 1)..=cell(pa[1].max(pb[1]), 1) {
            for x in cell(pa[0].min(pb[0]), 0)..=cell(pa[0].max(pb[0]), 0) {
                grid[y * side + x].push(e as u32);
            }
        }
    }
    grid.iter().any(|bucket| {
        bucket.iter().enumerate().any(|(i, &e)| {
            bucket[i + 1..]
                .iter()
                .any(|&f| edges_cross(uvs, edges[e as usize], edges[f as usize]))
        })
    })
}

/// The bounding box of the edges' endpoints.
fn bounds(uvs: &[V2], edges: &[(u32, u32)]) -> (V2, V2) {
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for &(a, b) in edges {
        for p in [uvs[a as usize], uvs[b as usize]] {
            lo = [lo[0].min(p[0]), lo[1].min(p[1])];
            hi = [hi[0].max(p[0]), hi[1].max(p[1])];
        }
    }
    (lo, hi)
}

/// Proper crossing of two segments that share no vertex.
fn edges_cross(uvs: &[V2], e: (u32, u32), f: (u32, u32)) -> bool {
    if e.0 == f.0 || e.0 == f.1 || e.1 == f.0 || e.1 == f.1 {
        return false;
    }
    let [a, b, c, d] = [e.0, e.1, f.0, f.1].map(|v| uvs[v as usize]);
    let (d1, d2) = (signed_area2(a, b, c), signed_area2(a, b, d));
    let (d3, d4) = (signed_area2(c, d, a), signed_area2(c, d, b));
    d1 * d2 < 0.0 && d3 * d4 < 0.0
}

/// Halves `faces` at the median face centroid along the longest axis, then splits each half into connected parts.
fn split(topo: &Topology, faces: &[u32]) -> Vec<Vec<u32>> {
    let centroids: Vec<V3> = faces.iter().map(|&f| centroid(topo, f)).collect();
    let axis = longest_axis(&centroids);
    let mut order: Vec<usize> = (0..faces.len()).collect();
    order.sort_by(|&i, &j| {
        centroids[i][axis]
            .total_cmp(&centroids[j][axis])
            .then(faces[i].cmp(&faces[j]))
    });
    let half = faces.len() / 2;
    let mut low: Vec<u32> = order[..half].iter().map(|&i| faces[i]).collect();
    let mut high: Vec<u32> = order[half..].iter().map(|&i| faces[i]).collect();
    low.sort_unstable();
    high.sort_unstable();
    let mut parts = connected_parts(topo, &low);
    parts.extend(connected_parts(topo, &high));
    parts
}

/// Face centroid.
fn centroid(topo: &Topology, f: u32) -> V3 {
    let [a, b, c] = topo.faces[f as usize].map(|v| topo.positions[v as usize]);
    scale(add(add(a, b), c), 1.0 / 3.0)
}

/// The axis (0, 1 or 2) along which the points spread most.
fn longest_axis(points: &[V3]) -> usize {
    let spread = |k: usize| {
        let (lo, hi) = points
            .iter()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
                (lo.min(p[k]), hi.max(p[k]))
            });
        hi - lo
    };
    let s = [spread(0), spread(1), spread(2)];
    if s[0] >= s[1] && s[0] >= s[2] {
        0
    } else if s[1] >= s[2] {
        1
    } else {
        2
    }
}

/// Connected components of `faces` (ascending) over manifold links, each ascending, ordered by first face.
fn connected_parts(topo: &Topology, faces: &[u32]) -> Vec<Vec<u32>> {
    let member = |f: u32| faces.binary_search(&f).is_ok();
    let mut seen = vec![false; faces.len()];
    let mut parts = Vec::new();
    for start in 0..faces.len() {
        if seen[start] {
            continue;
        }
        seen[start] = true;
        let mut part = vec![faces[start]];
        let mut stack = vec![faces[start]];
        while let Some(f) = stack.pop() {
            for &g in &topo.neighbours[f as usize] {
                if g != NONE && member(g) {
                    let i = faces.binary_search(&g).expect("member");
                    if !seen[i] {
                        seen[i] = true;
                        part.push(g);
                        stack.push(g);
                    }
                }
            }
        }
        part.sort_unstable();
        parts.push(part);
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::topology::build;

    const LIMITS: SolverLimits = SolverLimits {
        tolerance: 1e-10,
        max_iterations: 2000,
    };

    /// A closed-ish hemisphere-like cap of `rings` latitude rings; deep caps cannot flatten without overlap.
    fn cap(rings: u32, segments: u32, max_polar: f64) -> (Vec<[f32; 3]>, Vec<u32>) {
        let mut p = vec![[0.0f32, 0.0, 1.0]];
        for r in 1..=rings {
            let polar = max_polar * f64::from(r) / f64::from(rings);
            for s in 0..segments {
                let az = std::f64::consts::TAU * f64::from(s) / f64::from(segments);
                p.push([
                    (polar.sin() * az.cos()) as f32,
                    (polar.sin() * az.sin()) as f32,
                    polar.cos() as f32,
                ]);
            }
        }
        let ring = |r: u32, s: u32| 1 + (r - 1) * segments + s % segments;
        let mut i = Vec::new();
        for s in 0..segments {
            i.extend([0, ring(1, s), ring(1, s + 1)]);
        }
        for r in 1..rings {
            for s in 0..segments {
                i.extend([
                    ring(r, s),
                    ring(r + 1, s),
                    ring(r + 1, s + 1),
                    ring(r, s),
                    ring(r + 1, s + 1),
                    ring(r, s + 1),
                ]);
            }
        }
        (p, i)
    }

    #[test]
    fn a_shallow_cap_is_one_valid_piece() {
        let (p, i) = cap(4, 12, 0.6);
        let topo = build(&p, &i);
        let faces: Vec<u32> = (0..(i.len() / 3) as u32).collect();
        let pieces = flatten_chart(&topo, &faces, LIMITS, ANY);
        assert_eq!(pieces.len(), 1);
        assert!(is_valid(&pieces[0]));
    }

    #[test]
    fn crossing_boundary_edges_are_found() {
        let uvs = [[0.0, 0.0], [1.0, 1.0], [0.0, 1.0], [1.0, 0.0]];
        assert!(boundary_self_intersects(&uvs, &[(0, 1), (2, 3)]));
        assert!(!boundary_self_intersects(&uvs, &[(0, 2), (1, 3)]));
    }

    /// A flat spiral ramp turning 1.5 times: any flattening that keeps it conformal overlaps itself.
    fn ramp(steps: u32) -> (Vec<[f32; 3]>, Vec<u32>) {
        let mut p = Vec::new();
        for s in 0..=steps {
            let a = 3.0 * std::f64::consts::PI * f64::from(s) / f64::from(steps);
            for r in [1.0f64, 2.0] {
                p.push([
                    (r * a.cos()) as f32,
                    (r * a.sin()) as f32,
                    (0.05 * a) as f32,
                ]);
            }
        }
        let i = (0..steps).flat_map(|s| {
            let v = 2 * s;
            [v, v + 2, v + 3, v, v + 3, v + 1]
        });
        (p, i.collect())
    }

    #[test]
    fn an_invalid_chart_is_split_into_valid_pieces_covering_every_face() {
        let (p, i) = ramp(60);
        let topo = build(&p, &i);
        let faces: Vec<u32> = (0..(i.len() / 3) as u32).collect();
        assert!(!is_valid(&flatten_piece(&topo, faces.clone(), LIMITS)));
        let pieces = flatten_chart(&topo, &faces, LIMITS, ANY);
        assert!(pieces.len() > 1);
        assert!(pieces.iter().all(is_valid));
        let mut all: Vec<u32> = pieces.iter().flat_map(|p| p.faces.clone()).collect();
        all.sort_unstable();
        assert_eq!(all, faces);
    }

    #[test]
    fn a_chart_stretched_past_the_limit_is_split() {
        let (p, i) = cap(6, 16, 1.4);
        let topo = build(&p, &i);
        let faces: Vec<u32> = (0..(i.len() / 3) as u32).collect();
        assert_eq!(flatten_chart(&topo, &faces, LIMITS, ANY).len(), 1);
        let pieces = flatten_chart(
            &topo,
            &faces,
            LIMITS,
            PieceLimits {
                max_stretch: 1.2,
                ..ANY
            },
        );
        assert!(pieces.len() > 1);
        assert!(
            pieces
                .iter()
                .all(|p| p.faces.len() == 1 || piece_stretch(&topo, p) <= 1.2)
        );
    }

    #[test]
    fn a_hooked_chart_is_split_for_packing() {
        // The ramp turned only 0.9 times is valid but wraps around an empty middle.
        let (p, i) = ramp(36);
        let topo = build(&p, &i);
        let faces: Vec<u32> = (0..(i.len() / 3) as u32 / 5 * 3).collect();
        let whole = flatten_chart(&topo, &faces, LIMITS, ANY);
        assert_eq!(whole.len(), 1);
        assert!(hull_fill(&whole[0]) < 0.75, "{}", hull_fill(&whole[0]));
        let pieces = flatten_chart(
            &topo,
            &faces,
            LIMITS,
            PieceLimits {
                min_hull_fill: 0.75,
                ..ANY
            },
        );
        assert!(
            pieces.len() > 1
                && pieces
                    .iter()
                    .all(|p| p.faces.len() == 1 || hull_fill(p) >= 0.75)
        );
    }

    #[test]
    fn at_the_split_depth_cap_valid_pieces_are_kept_despite_their_stretch() {
        let (p, i) = cap(6, 16, 1.4);
        let topo = build(&p, &i);
        let faces: Vec<u32> = (0..(i.len() / 3) as u32).collect();
        let strict = PieceLimits {
            max_stretch: 1.0,
            ..ANY
        };
        let uncapped = flatten_chart(&topo, &faces, LIMITS, strict);
        assert!(uncapped.len() > 100, "{} pieces", uncapped.len());
        let capped = flatten_chart(
            &topo,
            &faces,
            LIMITS,
            PieceLimits {
                max_split_depth: 2,
                ..strict
            },
        );
        assert!(capped.len() <= 8, "{} pieces", capped.len());
        assert!(capped.iter().all(is_valid));
        let mut all: Vec<u32> = capped.iter().flat_map(|p| p.faces.clone()).collect();
        all.sort_unstable();
        assert_eq!(all, faces);
    }

    #[test]
    fn an_invalid_piece_at_the_cap_falls_to_single_triangles() {
        let (p, i) = ramp(60);
        let topo = build(&p, &i);
        let faces: Vec<u32> = (0..(i.len() / 3) as u32).collect();
        let pieces = flatten_chart(
            &topo,
            &faces,
            LIMITS,
            PieceLimits {
                max_split_depth: 0,
                ..ANY
            },
        );
        assert_eq!(pieces.len(), faces.len());
        assert!(pieces.iter().all(|p| p.faces.len() == 1 && is_valid(p)));
        // Emitted in face order.
        assert!(
            pieces
                .iter()
                .enumerate()
                .all(|(k, p)| p.faces == [k as u32])
        );
    }

    #[test]
    fn a_single_triangle_is_laid_out_exactly() {
        let positions = [[0.0, 0.0, 0.0], [3.0, 0.0, 4.0], [0.0, 2.0, 0.0]];
        let uvs = lay_out_triangle(positions);
        assert_eq!(uvs[0], [0.0, 0.0]);
        assert_eq!(uvs[1], [5.0, 0.0]);
        assert!(signed_area2(uvs[0], uvs[1], uvs[2]) > 0.0);
        let d02 = (uvs[2][0].powi(2) + uvs[2][1].powi(2)).sqrt();
        assert!((d02 - 2.0).abs() < 1e-12, "{d02}");
    }

    #[test]
    fn collinear_uvs_are_a_flip() {
        let piece = FlatPiece {
            faces: vec![0],
            vertices: vec![0, 1, 2],
            triangles: vec![[0, 1, 2]],
            uvs: vec![[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]],
            area: 1.0,
        };
        assert!(has_flips(&piece));
        assert!(!is_valid(&piece));
    }

    #[test]
    fn an_axis_tie_splits_along_x() {
        let square = [[0.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.5, 0.5, 0.0]];
        assert_eq!(longest_axis(&square), 0);
        let yz = [[0.0, 0.0, 0.0], [0.0, 1.0, 1.0]];
        assert_eq!(longest_axis(&yz), 1);
    }

    #[test]
    fn a_median_tie_goes_by_face_index() {
        // Faces 0..3 share one centroid x (stacked strips); face 4 lies left of them all.
        let mut p = Vec::new();
        let mut i = Vec::new();
        for k in 0..4u32 {
            let y = k as f32 * 2.0;
            p.extend([[0.0, y, 0.0], [3.0, y, 0.0], [0.0, y + 1.0, 0.0]]);
            i.extend([3 * k, 3 * k + 1, 3 * k + 2]);
        }
        p.extend([[-9.0, 0.0, 0.0], [-8.0, 0.0, 0.0], [-9.0, 1.0, 0.0]]);
        i.extend([12, 13, 14]);
        let topo = build(&p, &i);
        // x spread 12 > y spread 7: split along x; the low half (two faces) is face 4 and the lowest tied face.
        let parts = split(&topo, &[0, 1, 2, 3, 4]);
        assert_eq!(parts, vec![vec![0], vec![4], vec![1], vec![2], vec![3]]);
    }
}
