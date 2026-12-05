//! Chart merging after flattening: neighbouring pieces join, longest shared border first, while the
//! union still flattens within the limits (the bottom-up merging of Sander et al. 2003 and Julius et al. 2005).

use std::collections::BTreeSet;
use std::num::NonZeroUsize;

use concordia_core::jobs::JobSystem;

use crate::flatten::{FlatPiece, PieceLimits, flatten_piece, is_good};
use crate::geom::{length, sub};
use crate::lscm::SolverLimits;
use crate::topology::{NONE, Topology};

/// Two neighbouring pieces (`a < b`) and the 3D length of the border they share.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Candidate {
    /// The lower piece id.
    pub a: u32,
    /// The higher piece id.
    pub b: u32,
    /// Total 3D length of the edges the two pieces share.
    pub shared: f64,
}

/// Every pair of pieces that share an edge: longest shared border first, ties by `(a, b)`.
pub(crate) fn candidates(topo: &Topology, piece_of: &[u32]) -> Vec<Candidate> {
    let _ = (topo, piece_of);
    Vec::new()
}

/// 3D length of face `f`'s edge `k` (corner `k` to `k + 1`).
fn edge_length(topo: &Topology, f: usize, k: usize) -> f64 {
    let t = topo.faces[f];
    length(sub(
        topo.positions[t[(k + 1) % 3] as usize],
        topo.positions[t[k] as usize],
    ))
}

/// One round's attempts: candidates in order, each piece at most once, skipping pairs that already failed.
pub(crate) fn pick_round(
    candidates: &[Candidate],
    failed: &BTreeSet<(u32, u32)>,
    pieces: usize,
) -> Vec<Candidate> {
    let _ = (candidates, failed, pieces);
    Vec::new()
}

/// Merges neighbouring pieces while the union stays within `keep`; the result is in the order of each piece's first part.
///
/// Rounds of disjoint attempts are flattened in parallel and applied in candidate order, so the output is the same at any thread count.
pub(crate) fn merge_pieces(
    topo: &Topology,
    pieces: Vec<FlatPiece>,
    limits: SolverLimits,
    keep: PieceLimits,
    jobs: &JobSystem,
) -> Vec<FlatPiece> {
    let _ = (topo, limits, keep, jobs);
    pieces
}

/// Flattens each candidate's union on the job system; `Some` where it is good enough to keep.
fn attempt_all(
    topo: &Topology,
    slots: &[Option<FlatPiece>],
    round: &[Candidate],
    limits: SolverLimits,
    keep: PieceLimits,
    jobs: &JobSystem,
) -> Vec<Option<FlatPiece>> {
    let mut work: Vec<(Candidate, Option<FlatPiece>)> = round.iter().map(|&c| (c, None)).collect();
    jobs.par_chunks_mut(&mut work, NonZeroUsize::MIN, |_, chunk| {
        for (c, out) in chunk {
            let (Some(a), Some(b)) = (&slots[c.a as usize], &slots[c.b as usize]) else {
                continue;
            };
            *out = attempt(topo, a, b, limits, keep);
        }
    });
    work.into_iter().map(|(_, out)| out).collect()
}

/// The union of two pieces flattened afresh, if it is good enough to keep.
fn attempt(
    topo: &Topology,
    a: &FlatPiece,
    b: &FlatPiece,
    limits: SolverLimits,
    keep: PieceLimits,
) -> Option<FlatPiece> {
    let mut faces: Vec<u32> = a.faces.iter().chain(&b.faces).copied().collect();
    faces.sort_unstable();
    let piece = flatten_piece(topo, faces, limits);
    is_good(topo, &piece, keep).then_some(piece)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flatten::flatten_chart;
    use crate::topology::build;

    const LIMITS: SolverLimits = SolverLimits {
        tolerance: 1e-10,
        max_iterations: 2000,
    };

    const KEEP: PieceLimits = PieceLimits {
        max_stretch: 2.0,
        min_hull_fill: 0.7,
        hull_fill_min_area: 0.0,
        max_split_depth: 16,
    };

    /// An `n`×`n` flat grid of unit squares, two triangles each.
    fn grid(n: u32) -> (Vec<[f32; 3]>, Vec<u32>) {
        let p = (0..=n)
            .flat_map(|y| (0..=n).map(move |x| [x as f32, y as f32, 0.0]))
            .collect();
        let i = (0..n)
            .flat_map(|y| {
                (0..n).flat_map(move |x| {
                    let v = y * (n + 1) + x;
                    [v, v + 1, v + n + 2, v, v + n + 2, v + n + 1]
                })
            })
            .collect();
        (p, i)
    }

    /// One flattened piece per group of faces.
    fn pieces_of(topo: &Topology, groups: &[Vec<u32>]) -> Vec<FlatPiece> {
        groups
            .iter()
            .flat_map(|g| flatten_chart(topo, g, LIMITS, KEEP))
            .collect()
    }

    fn jobs(threads: usize) -> JobSystem {
        JobSystem::new(NonZeroUsize::new(threads).unwrap()).unwrap()
    }

    #[test]
    fn merge_order_is_deterministic() {
        // A 2×2 grid cut into its four squares: piece 0 borders 1 and 2 by one unit each, and so on.
        let (p, i) = grid(2);
        let topo = build(&p, &i);
        let mut piece_of = vec![0u32; 8];
        for (f, piece) in piece_of.iter_mut().enumerate() {
            *piece = (f / 2) as u32;
        }
        let c = candidates(&topo, &piece_of);
        let order: Vec<(u32, u32)> = c.iter().map(|c| (c.a, c.b)).collect();
        // Every shared border is one unit long, so ties fall back to (a, b).
        assert_eq!(order, vec![(0, 1), (0, 2), (1, 3), (2, 3)]);
        assert!(c.iter().all(|c| (c.shared - 1.0).abs() < 1e-12));
        // A longer border goes first: merge squares 0 and 1 into one piece (id 0) of two units against 2 and 3.
        let joined: Vec<u32> = [0, 0, 0, 0, 2, 2, 3, 3].to_vec();
        let c = candidates(&topo, &joined);
        assert_eq!((c[0].a, c[0].b), (0, 2));
        assert!((c[0].shared - 1.0).abs() < 1e-12);
        let (p, i) = grid(6);
        let topo = build(&p, &i);
        let groups: Vec<Vec<u32>> = (0..12).map(|k| (k * 6..k * 6 + 6).collect()).collect();
        let runs: Vec<Vec<FlatPiece>> = [1, 2, 8]
            .iter()
            .map(|&t| merge_pieces(&topo, pieces_of(&topo, &groups), LIMITS, KEEP, &jobs(t)))
            .collect();
        assert!(runs.windows(2).all(|w| w[0] == w[1]));
    }

    #[test]
    fn a_round_takes_each_piece_once_and_skips_failed_pairs() {
        let c = |a, b, shared| Candidate { a, b, shared };
        let all = [c(0, 1, 3.0), c(1, 2, 2.0), c(2, 3, 1.5), c(0, 3, 1.0)];
        let round = pick_round(&all, &BTreeSet::new(), 4);
        assert_eq!(round, vec![all[0], all[2]]);
        let failed = BTreeSet::from([(0, 1)]);
        let round = pick_round(&all, &failed, 4);
        assert_eq!(round, vec![all[1], all[3]]);
    }

    #[test]
    fn a_flat_grid_cut_into_strips_merges_back_into_one_piece() {
        let (p, i) = grid(6);
        let topo = build(&p, &i);
        let groups: Vec<Vec<u32>> = (0..6).map(|k| (k * 12..k * 12 + 12).collect()).collect();
        let merged = merge_pieces(&topo, pieces_of(&topo, &groups), LIMITS, KEEP, &jobs(2));
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].faces, (0..72).collect::<Vec<_>>());
    }

    #[test]
    fn a_union_that_would_stretch_past_the_limit_is_not_merged() {
        // Two faces of a cube folded flat stay isometric; a closed cube cannot merge into one piece.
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
        let i: Vec<u32> = quads
            .iter()
            .flat_map(|q| [q[0], q[1], q[2], q[0], q[2], q[3]])
            .collect();
        let topo = build(&p, &i);
        let groups: Vec<Vec<u32>> = (0..6).map(|k| vec![2 * k, 2 * k + 1]).collect();
        let merged = merge_pieces(&topo, pieces_of(&topo, &groups), LIMITS, KEEP, &jobs(2));
        assert!(merged.len() > 1 && merged.len() < 6, "{}", merged.len());
        assert!(merged.iter().all(|p| is_good(&topo, p, KEEP)));
        let mut faces: Vec<u32> = merged.iter().flat_map(|p| p.faces.clone()).collect();
        faces.sort_unstable();
        assert_eq!(faces, (0..12).collect::<Vec<_>>());
    }
}
