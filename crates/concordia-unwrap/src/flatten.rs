//! Flattens one chart, splitting it in two and retrying while the result flips or overlaps itself.

use crate::geom::{
    V2, V3, convex_hull, cross, dot, length, normalize, polygon_area2, signed_area2, sub,
};
use crate::lscm::{ChartMesh, SolverLimits, flatten};
use crate::split::split;
use crate::stretch::{l2_stretch, max_stretch};
use crate::topology::Topology;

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
            if is_valid(&piece) && !has_flat_face(topo, &piece) {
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
pub(crate) fn flatten_piece(topo: &Topology, faces: Vec<u32>, limits: SolverLimits) -> FlatPiece {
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
    let mut uvs = flatten(&chart, limits);
    pin_free_vertices(&chart, &mut uvs);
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

/// Moves each vertex that no solid triangle uses onto a nearer corner of a collapsed triangle it shares.
///
/// LSCM gives such a vertex no energy, so its UV is arbitrary and could poke into a neighbour; on a corner the collapsed triangle stays collapsed.
fn pin_free_vertices(chart: &ChartMesh, uvs: &mut [V2]) {
    let mut anchored = vec![false; uvs.len()];
    for t in &chart.triangles {
        if triangle_area(chart, *t) > 0.0 {
            t.iter().for_each(|&v| anchored[v as usize] = true);
        }
    }
    let mut changed = true;
    while changed {
        changed = false;
        for t in &chart.triangles {
            for k in 0..3 {
                let v = t[k] as usize;
                let (a, b) = (t[(k + 1) % 3] as usize, t[(k + 2) % 3] as usize);
                if anchored[v] || !(anchored[a] || anchored[b]) {
                    continue;
                }
                let near = nearer_anchor(chart, v, [a, b], &anchored);
                uvs[v] = uvs[near];
                anchored[v] = true;
                changed = true;
            }
        }
    }
}

/// Of the anchored corners `a` and `b`, the one nearer to `v` in 3D (ties to `a`).
fn nearer_anchor(chart: &ChartMesh, v: usize, [a, b]: [usize; 2], anchored: &[bool]) -> usize {
    if !anchored[b] {
        return a;
    }
    if !anchored[a] {
        return b;
    }
    let p = chart.positions[v];
    let (da, db) = (
        length(sub(chart.positions[a], p)),
        length(sub(chart.positions[b], p)),
    );
    if db < da { b } else { a }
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

/// Valid, free of flat faces, within the stretch limit and compact enough to pack well.
pub(crate) fn is_good(topo: &Topology, piece: &FlatPiece, keep: PieceLimits) -> bool {
    is_valid(piece)
        && !has_flat_face(topo, piece)
        && piece_stretch(topo, piece) <= keep.max_stretch
        && (piece.area < keep.hull_fill_min_area || hull_fill(piece) >= keep.min_hull_fill)
}

/// Whether the piece has a flat face: valid UVs make it a sliver, which f32 rounding at packing can turn over.
fn has_flat_face(topo: &Topology, piece: &FlatPiece) -> bool {
    piece.faces.iter().any(|&f| is_flat(topo, f))
}

/// A face with distinct corners but no area in 3D.
fn is_flat(topo: &Topology, f: u32) -> bool {
    let t = topo.faces[f as usize];
    let [a, b, c] = t.map(|v| topo.positions[v as usize]);
    let distinct = t[0] != t[1] && t[1] != t[2] && t[0] != t[2];
    distinct && normalize(cross(sub(b, a), sub(c, a))).is_none()
}

/// The piece's UV area over its convex hull's area (1 for convex pieces).
pub(crate) fn hull_fill(piece: &FlatPiece) -> f64 {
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
    max_stretch(&piece_positions(topo, piece), &piece.triangles, &piece.uvs)
}

/// The piece's area-weighted L2 stretch.
pub(crate) fn piece_l2_stretch(topo: &Topology, piece: &FlatPiece) -> f64 {
    l2_stretch(&piece_positions(topo, piece), &piece.triangles, &piece.uvs)
}

/// 3D position of each local vertex.
fn piece_positions(topo: &Topology, piece: &FlatPiece) -> Vec<V3> {
    piece
        .vertices
        .iter()
        .map(|&w| topo.positions[w as usize])
        .collect()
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

/// Edges used by exactly one triangle with distinct corners, sorted (a collapsed triangle bounds nothing).
fn boundary_edges(triangles: &[[u32; 3]]) -> Vec<(u32, u32)> {
    let mut edges: Vec<(u32, u32)> = triangles
        .iter()
        .filter(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2])
        .flat_map(|t| (0..3).map(move |k| (t[k].min(t[(k + 1) % 3]), t[k].max(t[(k + 1) % 3]))))
        .collect();
    edges.sort_unstable();
    edges
        .chunk_by(|a, b| a == b)
        .filter(|g| g.len() == 1)
        .map(|g| g[0])
        .collect()
}

/// Boundary gaps narrower than this share of the piece's extent count as touching (packing's `f32` rounding can close them).
const TOUCH_TOLERANCE: f64 = 1e-4;

/// Whether two boundary edges without a shared vertex cross or touch, found through a uniform grid.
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
    let tol = TOUCH_TOLERANCE * extent[0].max(extent[1]);
    let cell = |p: f64, axis: usize| {
        (((p - lo[axis]).max(0.0) / extent[axis] * side as f64) as usize).min(side - 1)
    };
    let mut grid: Vec<Vec<u32>> = vec![Vec::new(); side * side];
    for (e, &(a, b)) in edges.iter().enumerate() {
        let (pa, pb) = (uvs[a as usize], uvs[b as usize]);
        for y in cell(pa[1].min(pb[1]) - tol, 1)..=cell(pa[1].max(pb[1]) + tol, 1) {
            for x in cell(pa[0].min(pb[0]) - tol, 0)..=cell(pa[0].max(pb[0]) + tol, 0) {
                grid[y * side + x].push(e as u32);
            }
        }
    }
    grid.iter().any(|bucket| {
        bucket.iter().enumerate().any(|(i, &e)| {
            bucket[i + 1..]
                .iter()
                .any(|&f| edges_meet(uvs, edges[e as usize], edges[f as usize], tol))
        })
    })
}

/// Whether two boundary edges that share no vertex cross, or one's endpoint lies within `tol` of the other.
fn edges_meet(uvs: &[V2], e: (u32, u32), f: (u32, u32), tol: f64) -> bool {
    if e.0 == f.0 || e.0 == f.1 || e.1 == f.0 || e.1 == f.1 {
        return false;
    }
    let [a, b, c, d] = [e.0, e.1, f.0, f.1].map(|v| uvs[v as usize]);
    edges_cross(a, b, c, d)
        || [(a, c, d), (b, c, d), (c, a, b), (d, a, b)]
            .iter()
            .any(|&(p, s, t)| point_segment_distance(p, s, t) <= tol)
}

/// Proper crossing of segments `ab` and `cd`.
fn edges_cross(a: V2, b: V2, c: V2, d: V2) -> bool {
    let (d1, d2) = (signed_area2(a, b, c), signed_area2(a, b, d));
    let (d3, d4) = (signed_area2(c, d, a), signed_area2(c, d, b));
    d1 * d2 < 0.0 && d3 * d4 < 0.0
}

/// Distance from `p` to segment `st`.
fn point_segment_distance(p: V2, s: V2, t: V2) -> f64 {
    let (dx, dy) = (t[0] - s[0], t[1] - s[1]);
    let len2 = dx * dx + dy * dy;
    let along = if len2 > 0.0 {
        (((p[0] - s[0]) * dx + (p[1] - s[1]) * dy) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (ex, ey) = (s[0] + along * dx - p[0], s[1] + along * dy - p[1]);
    (ex * ex + ey * ey).sqrt()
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

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::topology::build;

    pub(crate) const LIMITS: SolverLimits = SolverLimits {
        tolerance: 1e-10,
        max_iterations: 2000,
    };

    /// A closed-ish hemisphere-like cap of `rings` latitude rings; deep caps cannot flatten without overlap.
    pub(crate) fn cap(rings: u32, segments: u32, max_polar: f64) -> (Vec<[f32; 3]>, Vec<u32>) {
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

    /// Four faces from a random soup: face 1 (`2 1 3`) is flat, its corners on one line in 3D, between solid faces.
    pub(crate) fn fan_with_a_flat_triangle() -> (Vec<[f32; 3]>, Vec<u32>) {
        let p = vec![
            [-1.0, -1.0, -1.5],
            [0.0, 0.0, -0.5],
            [0.0, 0.0, -1.0],
            [0.0, 0.0, 0.0],
            [1.0, -1.0, -0.5],
        ];
        (p, vec![0, 1, 2, 2, 1, 3, 3, 0, 4, 1, 0, 3])
    }

    #[test]
    fn a_piece_with_a_flat_face_is_not_good() {
        // f32 rounding at packing can turn its UV sliver over, onto its neighbours.
        let (p, i) = fan_with_a_flat_triangle();
        let topo = build(&p, &i);
        let piece = flatten_piece(&topo, vec![0, 1, 2, 3], LIMITS);
        assert!(is_valid(&piece), "valid in f64");
        assert!(has_flat_face(&topo, &piece));
        assert!(!is_good(&topo, &piece, ANY));
    }

    #[test]
    fn flattening_sets_a_flat_face_apart() {
        // By splitting, and past the split cap by falling to single triangles.
        let (p, i) = fan_with_a_flat_triangle();
        let topo = build(&p, &i);
        let capped = PieceLimits {
            max_split_depth: 0,
            ..ANY
        };
        for keep in [ANY, capped] {
            let pieces = flatten_chart(&topo, &[0, 1, 2, 3], LIMITS, keep);
            let holder = pieces.iter().find(|q| q.faces.contains(&1)).unwrap();
            assert_eq!(holder.faces, [1]);
            assert_eq!(pieces.iter().map(|q| q.faces.len()).sum::<usize>(), 4);
        }
    }

    #[test]
    fn only_distinct_corners_on_a_line_make_a_face_flat() {
        // A collapsed face repeats a corner, so its UVs repeat one too.
        let (mut p, mut i) = fan_with_a_flat_triangle();
        p.push([0.0, 1.0, 0.0]);
        i.extend([4, 4, 5]);
        let topo = build(&p, &i);
        let flat: Vec<bool> = (0..5).map(|f| is_flat(&topo, f)).collect();
        assert_eq!(flat, [false, true, false, false, false]);
    }

    #[test]
    fn a_collapsed_triangle_does_not_hide_a_boundary_edge() {
        // Triangle (0, 0, 1) runs along edge 0-1 both ways; it must not make that edge interior.
        let edges = boundary_edges(&[[0, 1, 2], [0, 0, 1]]);
        assert_eq!(edges, vec![(0, 1), (0, 2), (1, 2)]);
    }

    #[test]
    fn a_vertex_only_in_collapsed_triangles_lands_on_a_corner() {
        // A solid triangle and a collapsed one (corner 3 on the line through 1 and 2) sharing edge 1-2.
        let p = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [2.0, -1.0, 0.0],
        ];
        let topo = build(&p, &[0, 1, 2, 2, 1, 3]);
        let piece = flatten_piece(&topo, vec![0, 1], LIMITS);
        let free = piece.vertices.iter().position(|&w| w == 3).unwrap();
        let corner = piece.vertices.iter().position(|&w| w == 1).unwrap();
        assert_eq!(piece.uvs[free], piece.uvs[corner]);
    }

    #[test]
    fn a_triangle_folded_back_on_its_first_corner_does_not_hide_a_boundary_edge() {
        // (0, 1, 0) repeats its first corner: the t[0] != t[2] case.
        let edges = boundary_edges(&[[0, 1, 2], [0, 1, 0]]);
        assert_eq!(edges, vec![(0, 1), (0, 2), (1, 2)]);
    }

    #[test]
    fn a_chain_of_free_vertices_is_pinned_one_anchor_at_a_time() {
        // Collapsed triangle (1, 3, 4) runs along x from corner 1: vertex 3 has one anchor (1), vertex 4 gets 3 once it is pinned.
        let p = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [2.0, 0.0, 0.0],
            [3.0, 0.0, 0.0],
        ];
        let topo = build(&p, &[0, 1, 2, 1, 3, 4]);
        let piece = flatten_piece(&topo, vec![0, 1], LIMITS);
        let uv_of = |w: u32| piece.uvs[piece.vertices.iter().position(|&v| v == w).unwrap()];
        assert_eq!(uv_of(3), uv_of(1));
        assert_eq!(uv_of(4), uv_of(1));
    }

    /// Triangle (0, 1, 2) over [0, 2] and, below it, triangle (3, 4, 5) whose top corner is `gap` under edge 0-1's
    /// middle; x is scaled by `width` (the extents are then `2 width` by 2).
    fn touching_pair(gap: f64, width: f64) -> FlatPiece {
        let uvs: Vec<V2> = [
            [0.0, 0.0],
            [2.0, 0.0],
            [1.0, 1.0],
            [1.0, -gap],
            [0.5, -1.0],
            [1.5, -1.0],
        ]
        .iter()
        .map(|&[x, y]| [x * width, y])
        .collect();
        FlatPiece {
            faces: vec![0, 1],
            vertices: (0..6).collect(),
            triangles: vec![[0, 1, 2], [3, 4, 5]],
            uvs,
            area: 1.0,
        }
    }

    #[test]
    fn a_boundary_that_touches_itself_is_not_valid() {
        // f32 rounding after packing can push a touching corner through the edge it rests on.
        assert!(!is_valid(&touching_pair(0.0, 1.0)));
        assert!(!is_valid(&touching_pair(1e-6, 1.0)));
        assert!(is_valid(&touching_pair(0.01, 1.0)));
    }

    #[test]
    fn the_touch_tolerance_scales_with_the_larger_extent() {
        // Extents 20 by 2: a 1e-3 gap is under 1e-4 of 20 but over 1e-4 of 2.
        assert!(!is_valid(&touching_pair(1e-3, 10.0)));
        assert!(is_valid(&touching_pair(3e-3, 10.0)));
    }

    /// `edges_meet` for edge (0, 1) = `ab` against (2, 3) = `cd`.
    fn meet(ab: [V2; 2], cd: [V2; 2], tol: f64) -> bool {
        edges_meet(&[ab[0], ab[1], cd[0], cd[1]], (0, 1), (2, 3), tol)
    }

    #[test]
    fn an_endpoint_on_the_other_edge_meets_it() {
        let flat = [[0.0, 0.0], [2.0, 0.0]];
        let up = [[1.0, 0.0], [1.0, 1.0]];
        let down = [[1.0, 1.0], [1.0, 0.0]];
        assert!(meet(up, flat, 1e-3), "a on cd");
        assert!(meet(down, flat, 1e-3), "b on cd");
        assert!(meet(flat, up, 1e-3), "c on ab");
        assert!(meet(flat, down, 1e-3), "d on ab");
        assert!(!meet([[1.0, 0.1], [1.0, 1.0]], flat, 1e-3));
    }

    #[test]
    fn crossing_edges_meet_with_every_endpoint_far_away() {
        assert!(meet(
            [[0.0, 0.0], [2.0, 2.0]],
            [[0.0, 2.0], [2.0, 0.0]],
            1e-3
        ));
    }

    #[test]
    fn a_gap_of_exactly_the_tolerance_meets() {
        // Corner (1, 0.5) is 0.5 above (1, 0) on cd, exactly.
        assert!(meet(
            [[1.0, 0.5], [1.0, 2.0]],
            [[0.0, 0.0], [2.0, 0.0]],
            0.5
        ));
        assert!(!meet(
            [[1.0, 0.5], [1.0, 2.0]],
            [[0.0, 0.0], [2.0, 0.0]],
            0.25
        ));
    }

    #[test]
    fn edges_sharing_a_vertex_never_meet() {
        let uvs = [[0.0, 0.0], [1.0, 0.0], [1.0, 1e-9]];
        assert!(!edges_meet(&uvs, (0, 1), (0, 2), 1e-3));
        assert!(!edges_meet(&uvs, (0, 1), (2, 1), 1e-3));
    }

    #[test]
    fn distance_to_a_segment_clamps_past_its_ends() {
        assert_eq!(
            point_segment_distance([3.0, 0.0], [0.0, 0.0], [1.0, 0.0]),
            2.0
        );
        assert_eq!(
            point_segment_distance([-1.0, 0.0], [0.0, 0.0], [1.0, 0.0]),
            1.0
        );
    }

    #[test]
    fn distance_to_a_degenerate_segment_is_to_its_point() {
        assert_eq!(
            point_segment_distance([4.0, 5.0], [1.0, 1.0], [1.0, 1.0]),
            5.0
        );
    }

    #[test]
    fn distance_to_a_slanted_segment_is_perpendicular() {
        // (0, 2) projects onto (1, 1) of the diagonal from (0, 0) to (2, 2).
        let d = point_segment_distance([0.0, 2.0], [0.0, 0.0], [2.0, 2.0]);
        assert!((d - 2f64.sqrt()).abs() < 1e-15, "{d}");
    }

    /// 16 boundary edges over [0, 4]² (a 4 × 4 grid of unit cells; tolerance 4e-4): 14 short far-apart fillers on
    /// y = 0 and y = 4 plus the two `pair` edges.
    fn sixteen_edges(pair: [[V2; 2]; 2]) -> (Vec<V2>, Vec<(u32, u32)>) {
        let mut uvs: Vec<V2> = Vec::new();
        for k in 0..7 {
            let x = 0.6 * k as f64;
            uvs.extend([[x, 0.0], [x + 0.1, 0.0]]);
            uvs.extend([[x + 0.3, 4.0], [x + 0.4, 4.0]]);
        }
        for e in pair {
            uvs.extend(e);
        }
        let edges = (0..16).map(|e| (2 * e, 2 * e + 1)).collect();
        (uvs, edges)
    }

    #[test]
    fn touching_edges_in_neighbouring_grid_cells_are_found() {
        // Vertical edges 3e-4 apart in column 0 (x = 0.9995 and 0.9998): only the left one's widening keeps a shared
        // cell; shifted right by the tolerance, they land in columns 0 and 1.
        let (uvs, edges) = sixteen_edges([
            [[0.9995, 1.2], [0.9995, 1.8]],
            [[0.9998, 1.2], [0.9998, 1.8]],
        ]);
        assert!(boundary_self_intersects(&uvs, &edges));
        // Horizontal edges 3e-4 apart across y = 2, in different rows.
        let (uvs, edges) = sixteen_edges([
            [[1.2, 1.9999], [1.8, 1.9999]],
            [[1.2, 2.0002], [1.8, 2.0002]],
        ]);
        assert!(boundary_self_intersects(&uvs, &edges));
        // And across x = 2, in different columns.
        let (uvs, edges) = sixteen_edges([
            [[1.9999, 1.2], [1.9999, 1.8]],
            [[2.0002, 1.2], [2.0002, 1.8]],
        ]);
        assert!(boundary_self_intersects(&uvs, &edges));
        let (uvs, edges) = sixteen_edges([[[1.2, 1.2], [1.8, 1.2]], [[1.2, 1.8], [1.8, 1.8]]]);
        assert!(!boundary_self_intersects(&uvs, &edges));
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
}
