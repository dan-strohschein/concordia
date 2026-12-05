//! Chart merging after flattening: neighbouring pieces join, longest shared border first, while the
//! union still flattens within the limits (the bottom-up merging of Sander et al. 2003 and Julius et al. 2005).

use std::num::NonZeroUsize;

use concordia_core::jobs::JobSystem;

use crate::flatten::{FlatPiece, PieceLimits, flatten_piece, hull_fill, is_good, piece_l2_stretch};
use crate::geom::{length, sub};
use crate::input::Tuning;
use crate::lscm::SolverLimits;
use crate::topology::{NONE, Topology};

/// When a merged piece is kept: the split limits, an L2 stretch limit, and a hull fill no worse than its parts' together.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct MergeLimits {
    /// The limits every piece meets.
    pub keep: PieceLimits,
    /// Largest area-weighted L2 stretch.
    pub max_l2_stretch: f64,
    /// Most faces a merged piece may have (bounds each solve).
    pub max_faces: usize,
}

impl MergeLimits {
    /// The merge limits of `tuning`, on top of the split's `keep`.
    pub(crate) fn from_tuning(tuning: &Tuning, keep: PieceLimits) -> Self {
        Self {
            keep,
            max_l2_stretch: tuning.merge_max_l2_stretch,
            max_faces: tuning.merge_max_faces,
        }
    }
}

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
    debug_assert_eq!(piece_of.len(), topo.faces.len());
    let mut edges: Vec<(u32, u32, f64)> = Vec::new();
    for (f, links) in topo.neighbours.iter().enumerate() {
        for (k, &g) in links.iter().enumerate() {
            let (p, q) = (
                piece_of[f],
                piece_of.get(g as usize).copied().unwrap_or(NONE),
            );
            if g == NONE || (f as u32) > g || p == q || p == NONE || q == NONE {
                continue;
            }
            edges.push((p.min(q), p.max(q), edge_length(topo, f, k)));
        }
    }
    // Stable: lengths are summed in face order, so the totals are the same on every run.
    edges.sort_by_key(|e| (e.0, e.1));
    let mut pairs: Vec<Candidate> = edges
        .chunk_by(|x, y| (x.0, x.1) == (y.0, y.1))
        .map(|group| Candidate {
            a: group[0].0,
            b: group[0].1,
            shared: group.iter().fold(0.0, |sum, e| sum + e.2),
        })
        .collect();
    pairs.sort_by(|x, y| {
        y.shared
            .total_cmp(&x.shared)
            .then(x.a.cmp(&y.a))
            .then(x.b.cmp(&y.b))
    });
    pairs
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
///
/// `failed_with[p]` lists the pieces `p` (or a piece merged into it) failed to merge with.
pub(crate) fn pick_round(candidates: &[Candidate], failed_with: &[Vec<u32>]) -> Vec<Candidate> {
    let pieces = failed_with.len();
    let mut busy = vec![false; pieces];
    let mut round = Vec::new();
    for c in candidates {
        let (a, b) = (c.a as usize, c.b as usize);
        debug_assert!(a < b && b < pieces);
        if busy[a] || busy[b] || failed_with[a].contains(&c.b) {
            continue;
        }
        busy[a] = true;
        busy[b] = true;
        round.push(*c);
    }
    round
}

/// Every piece a merge made, with the round it appeared in and the round it was merged away in.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MergeHistory {
    /// The input pieces, then each merged piece in the order it was made.
    pieces: Vec<FlatPiece>,
    /// Output order: the input index of each piece's first part.
    rank: Vec<u32>,
    /// The round that made each piece (0 for the input).
    born: Vec<u32>,
    /// The round that merged each piece away (`u32::MAX` while it lives).
    died: Vec<u32>,
    /// Rounds that ran.
    rounds: u32,
}

impl MergeHistory {
    /// Number of merge rounds that merged at least one pair.
    pub(crate) fn rounds(&self) -> u32 {
        self.rounds
    }

    /// The pieces after the first `rounds` rounds, in the order of each piece's first input part.
    pub(crate) fn pieces_after(&self, rounds: u32) -> Vec<FlatPiece> {
        let mut alive: Vec<usize> = (0..self.pieces.len())
            .filter(|&i| self.born[i] <= rounds && self.died[i] > rounds)
            .collect();
        alive.sort_by_key(|&i| self.rank[i]);
        alive.into_iter().map(|i| self.pieces[i].clone()).collect()
    }

    /// The pieces after every round.
    #[cfg(test)]
    fn last(&self) -> Vec<FlatPiece> {
        self.pieces_after(self.rounds)
    }
}

/// Merges neighbouring pieces while the union stays within `merge`, round by round.
///
/// Rounds of disjoint attempts are flattened in parallel and applied in candidate order, so the output is the same at any thread count.
pub(crate) fn merge_pieces(
    topo: &Topology,
    pieces: Vec<FlatPiece>,
    limits: SolverLimits,
    merge: MergeLimits,
    jobs: &JobSystem,
) -> MergeHistory {
    let mut piece_of = vec![NONE; topo.faces.len()];
    for (id, piece) in pieces.iter().enumerate() {
        for &f in &piece.faces {
            piece_of[f as usize] = id as u32;
        }
    }
    let n = pieces.len();
    let mut h = MergeHistory {
        pieces,
        rank: (0..n as u32).collect(),
        born: vec![0; n],
        died: vec![u32::MAX; n],
        rounds: 0,
    };
    let mut failed_with: Vec<Vec<u32>> = vec![Vec::new(); n];
    loop {
        let round = pick_round(&candidates(topo, &piece_of), &failed_with);
        if round.is_empty() {
            break;
        }
        let merged = attempt_all(topo, &h.pieces, &round, limits, merge, jobs);
        // A round in which every attempt fails changes no layout, so it isn't counted.
        let this = h.rounds + 1;
        for (c, result) in round.iter().zip(merged) {
            let Some(piece) = result else {
                failed_with[c.a as usize].push(c.b);
                failed_with[c.b as usize].push(c.a);
                continue;
            };
            let id = h.pieces.len() as u32;
            inherit_failures(&mut failed_with, c, id);
            for &f in &piece.faces {
                piece_of[f as usize] = id;
            }
            h.rank.push(h.rank[c.a as usize].min(h.rank[c.b as usize]));
            h.born.push(this);
            h.died.push(u32::MAX);
            h.died[c.a as usize] = this;
            h.died[c.b as usize] = this;
            h.pieces.push(piece);
            h.rounds = this;
        }
    }
    h
}

/// Gives merged piece `id` the failures of both its parts: a union that failed stays failed when either side grows.
fn inherit_failures(failed_with: &mut Vec<Vec<u32>>, c: &Candidate, id: u32) {
    debug_assert_eq!(failed_with.len(), id as usize);
    let mut inherited: Vec<u32> = failed_with[c.a as usize]
        .iter()
        .chain(&failed_with[c.b as usize])
        .copied()
        .collect();
    inherited.sort_unstable();
    inherited.dedup();
    for &other in &inherited {
        failed_with[other as usize].push(id);
    }
    failed_with.push(inherited);
}

/// Flattens each candidate's union on the job system; `Some` where it is good enough to keep.
fn attempt_all(
    topo: &Topology,
    pieces: &[FlatPiece],
    round: &[Candidate],
    limits: SolverLimits,
    merge: MergeLimits,
    jobs: &JobSystem,
) -> Vec<Option<FlatPiece>> {
    let mut work: Vec<(Candidate, Option<FlatPiece>)> = round.iter().map(|&c| (c, None)).collect();
    jobs.par_chunks_mut(&mut work, NonZeroUsize::MIN, |_, chunk| {
        for (c, out) in chunk {
            *out = attempt(
                topo,
                &pieces[c.a as usize],
                &pieces[c.b as usize],
                limits,
                merge,
            );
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
    merge: MergeLimits,
) -> Option<FlatPiece> {
    if a.faces.len() + b.faces.len() > merge.max_faces {
        return None;
    }
    let mut faces: Vec<u32> = a.faces.iter().chain(&b.faces).copied().collect();
    faces.sort_unstable();
    let piece = flatten_piece(topo, faces, limits);
    let good = is_good(topo, &piece, merge.keep)
        && piece_l2_stretch(topo, &piece) <= merge.max_l2_stretch
        && keeps_hull_fill(hull_fill(&piece), joint_hull_fill(a, b));
    good.then_some(piece)
}

/// Hull fills closer than this count as equal: two exactly solved rectangles and their union all fill 1, up to rounding.
const HULL_FILL_SLACK: f64 = 1e-9;

/// Whether a union's hull fill is no lower than its parts' joint hull fill, up to rounding.
fn keeps_hull_fill(union: f64, joint: f64) -> bool {
    union >= joint - HULL_FILL_SLACK
}

/// The hull fill two pieces have together: their area over the sum of their hull areas, at uniform density.
fn joint_hull_fill(a: &FlatPiece, b: &FlatPiece) -> f64 {
    let hull = |p: &FlatPiece| p.area / hull_fill(p).max(f64::MIN_POSITIVE);
    let total = a.area + b.area;
    let hulls = hull(a) + hull(b);
    if hulls > 0.0 { total / hulls } else { 1.0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flatten::flatten_chart;
    use crate::flatten::tests::fan_with_a_flat_triangle;
    use crate::input::TUNING;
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

    const MERGE: MergeLimits = MergeLimits {
        keep: KEEP,
        max_l2_stretch: 1.1,
        max_faces: usize::MAX,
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
        let runs: Vec<MergeHistory> = [1, 2, 8]
            .iter()
            .map(|&t| merge_pieces(&topo, pieces_of(&topo, &groups), LIMITS, MERGE, &jobs(t)))
            .collect();
        assert!(runs.windows(2).all(|w| w[0] == w[1]));
        assert!(runs[0].rounds() > 0);
        assert_eq!(runs[0].pieces_after(0), pieces_of(&topo, &groups));
    }

    #[test]
    fn a_round_takes_each_piece_once_and_skips_failed_pairs() {
        let c = |a, b, shared| Candidate { a, b, shared };
        let all = [c(0, 1, 3.0), c(1, 2, 2.0), c(2, 3, 1.5), c(0, 3, 1.0)];
        let round = pick_round(&all, &vec![Vec::new(); 4]);
        assert_eq!(round, vec![all[0], all[2]]);
        let failed = vec![vec![1], vec![0], Vec::new(), Vec::new()];
        let round = pick_round(&all, &failed);
        assert_eq!(round, vec![all[1], all[3]]);
    }

    #[test]
    fn a_failed_pair_is_not_retried_after_either_side_grows() {
        let mut failed = vec![vec![2], Vec::new(), vec![0]];
        let c = Candidate {
            a: 0,
            b: 1,
            shared: 1.0,
        };
        inherit_failures(&mut failed, &c, 3);
        assert_eq!(failed[3], vec![2]);
        assert!(failed[2].contains(&3));
        let retry = Candidate {
            a: 2,
            b: 3,
            shared: 2.0,
        };
        assert!(pick_round(&[retry], &failed).is_empty());
    }

    #[test]
    fn a_merged_piece_inherits_the_failures_of_its_second_part() {
        // Piece 1 (the `b` side) failed with 2; their union 3 must not retry 2.
        let mut failed = vec![Vec::new(), vec![2], vec![1]];
        let c = Candidate {
            a: 0,
            b: 1,
            shared: 1.0,
        };
        inherit_failures(&mut failed, &c, 3);
        assert_eq!(failed[3], vec![2]);
        assert!(failed[2].contains(&3));
    }

    /// The split's limits as the unwrapper sets them, for a mesh this small.
    fn tuned(tuning: &Tuning) -> MergeLimits {
        MergeLimits::from_tuning(
            tuning,
            PieceLimits {
                max_stretch: tuning.max_stretch,
                min_hull_fill: tuning.min_hull_fill,
                hull_fill_min_area: 0.0,
                max_split_depth: tuning.max_split_depth,
            },
        )
    }

    #[test]
    fn the_tuned_l2_limit_refuses_a_deep_cap_that_a_looser_one_takes() {
        // A cap 1.6 rad deep flattens with L2 ≈ 1.086 and Γ ≈ 1.42: inside the split's limits, over 1.05.
        let (p, i) = crate::flatten::tests::cap(6, 16, 1.6);
        let topo = build(&p, &i);
        let segment_of = |f: u32| if f < 16 { f } else { ((f - 16) % 32) / 2 };
        let (west, east): (Vec<u32>, Vec<u32>) =
            (0..(i.len() / 3) as u32).partition(|&f| segment_of(f) < 8);
        let [a, b] = [west, east].map(|faces| flatten_piece(&topo, faces, LIMITS));
        assert!(attempt(&topo, &a, &b, LIMITS, tuned(&TUNING)).is_none());
        let loose = Tuning {
            merge_max_l2_stretch: 1.5,
            ..TUNING
        };
        assert!(attempt(&topo, &a, &b, LIMITS, tuned(&loose)).is_some());
    }

    #[test]
    fn the_tuned_face_cap_takes_4096_faces_and_no_more() {
        let piece = |n: u32| FlatPiece {
            faces: (0..n).collect(),
            vertices: Vec::new(),
            triangles: Vec::new(),
            uvs: Vec::new(),
            area: 1.0,
        };
        let (p, i) = grid(1);
        let topo = build(&p, &i);
        // Refused before any solve, so these placeholder pieces are never flattened.
        assert!(attempt(&topo, &piece(2049), &piece(2048), LIMITS, tuned(&TUNING)).is_none());
        // Two 100-face strips of a flat grid merge well under the cap.
        let (p, i) = grid(10);
        let topo = build(&p, &i);
        let groups: Vec<Vec<u32>> = vec![(0..100).collect(), (100..200).collect()];
        let merged = merge_pieces(
            &topo,
            pieces_of(&topo, &groups),
            LIMITS,
            tuned(&TUNING),
            &jobs(1),
        )
        .last();
        assert_eq!(merged.len(), 1);
    }

    #[test]
    fn a_face_cap_of_zero_turns_merging_off_and_counts_no_rounds() {
        let (p, i) = grid(4);
        let topo = build(&p, &i);
        let groups: Vec<Vec<u32>> = (0..4).map(|r| (8 * r..8 * r + 8).collect()).collect();
        let off = MergeLimits {
            max_faces: 0,
            ..MERGE
        };
        let h = merge_pieces(&topo, pieces_of(&topo, &groups), LIMITS, off, &jobs(1));
        assert_eq!(h.rounds(), 0);
        assert_eq!(h.last().len(), 4);
    }

    #[test]
    fn a_round_whose_solved_attempts_all_fail_is_not_counted() {
        // No union can reach an L2 stretch under 1, so every attempt is solved and refused.
        let (p, i) = grid(4);
        let topo = build(&p, &i);
        let groups: Vec<Vec<u32>> = (0..4).map(|r| (8 * r..8 * r + 8).collect()).collect();
        let strict = MergeLimits {
            max_l2_stretch: 0.5,
            ..MERGE
        };
        let h = merge_pieces(&topo, pieces_of(&topo, &groups), LIMITS, strict, &jobs(1));
        assert_eq!(h.rounds(), 0);
        assert_eq!(h.last().len(), 4);
    }

    #[test]
    fn failed_rounds_after_a_merge_leave_the_count_at_the_merges() {
        // Round 1 pairs four 8-face strips into two 16-face pieces; their 32-face union is over the cap and fails.
        let (p, i) = grid(4);
        let topo = build(&p, &i);
        let groups: Vec<Vec<u32>> = (0..4).map(|r| (8 * r..8 * r + 8).collect()).collect();
        let capped = MergeLimits {
            max_faces: 16,
            ..MERGE
        };
        let h = merge_pieces(&topo, pieces_of(&topo, &groups), LIMITS, capped, &jobs(1));
        assert_eq!(h.rounds(), 1);
        assert_eq!(h.pieces_after(1).len(), 2);
    }

    #[test]
    fn a_union_with_a_flat_triangle_is_refused() {
        // f32 rounding at packing can turn a flat triangle's UV sliver over, onto its neighbours.
        let (p, i) = fan_with_a_flat_triangle();
        let topo = build(&p, &i);
        let piece = |faces: Vec<u32>| flatten_piece(&topo, faces, LIMITS);
        for (a, b) in [
            (vec![0, 1], vec![2, 3]),
            (vec![1, 3], vec![0, 2]),
            (vec![1], vec![0, 2, 3]),
        ] {
            assert!(attempt(&topo, &piece(a), &piece(b), LIMITS, MERGE).is_none());
        }
    }

    #[test]
    fn a_union_without_flat_triangles_is_kept() {
        let (p, i) = fan_with_a_flat_triangle();
        let topo = build(&p, &i);
        let piece = |faces: Vec<u32>| flatten_piece(&topo, faces, LIMITS);
        assert!(attempt(&topo, &piece(vec![0]), &piece(vec![3]), LIMITS, MERGE).is_some());
    }

    #[test]
    fn a_union_that_fills_its_hull_less_than_its_parts_is_refused() {
        // A 2 × 1 bar and the square on its left end: each fills its hull, their L fills 3 / 3.5.
        let (p, i) = grid(2);
        let topo = build(&p, &i);
        let piece = |faces: Vec<u32>| flatten_piece(&topo, faces, LIMITS);
        let (bar, square) = (piece(vec![0, 1, 2, 3]), piece(vec![4, 5]));
        let union = piece(vec![0, 1, 2, 3, 4, 5]);
        assert!(
            is_good(&topo, &union, KEEP),
            "the L passes the other checks"
        );
        assert!(piece_l2_stretch(&topo, &union) <= MERGE.max_l2_stretch);
        assert!((hull_fill(&union) - 3.0 / 3.5).abs() < 1e-9);
        assert!((joint_hull_fill(&bar, &square) - 1.0).abs() < 1e-9);
        assert!(attempt(&topo, &bar, &square, LIMITS, MERGE).is_none());
    }

    #[test]
    fn hull_fill_ties_within_rounding_keep_the_union() {
        // Fills measured on a flat grid's exact layouts: equal but for the last bits.
        assert!(keeps_hull_fill(1.0 - 1.2e-14, 1.0 - 3e-15));
        assert!(keeps_hull_fill(0.8, 0.8 + 0.5 * HULL_FILL_SLACK));
        assert!(!keeps_hull_fill(0.8, 0.8 + 2.0 * HULL_FILL_SLACK));
        assert!(!keeps_hull_fill(0.9, 0.95));
    }

    #[test]
    fn a_flat_grid_cut_into_strips_merges_back_into_one_piece() {
        let (p, i) = grid(6);
        let topo = build(&p, &i);
        let groups: Vec<Vec<u32>> = (0..6).map(|k| (k * 12..k * 12 + 12).collect()).collect();
        let merged = merge_pieces(&topo, pieces_of(&topo, &groups), LIMITS, MERGE, &jobs(2)).last();
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].faces, (0..72).collect::<Vec<_>>());
    }

    #[test]
    fn a_union_over_the_face_cap_is_not_merged() {
        let (p, i) = grid(6);
        let topo = build(&p, &i);
        let groups: Vec<Vec<u32>> = (0..6).map(|k| (k * 12..k * 12 + 12).collect()).collect();
        let capped = MergeLimits {
            max_faces: 24,
            ..MERGE
        };
        let merged =
            merge_pieces(&topo, pieces_of(&topo, &groups), LIMITS, capped, &jobs(2)).last();
        assert_eq!(merged.len(), 3);
        assert!(merged.iter().all(|p| p.faces.len() == 24));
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
        let merged = merge_pieces(&topo, pieces_of(&topo, &groups), LIMITS, MERGE, &jobs(2)).last();
        assert!(merged.len() > 1 && merged.len() < 6, "{}", merged.len());
        assert!(merged.iter().all(|p| is_good(&topo, p, KEEP)));
        let mut faces: Vec<u32> = merged.iter().flat_map(|p| p.faces.clone()).collect();
        faces.sort_unstable();
        assert_eq!(faces, (0..12).collect::<Vec<_>>());
    }
}
