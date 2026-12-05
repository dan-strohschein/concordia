//! Splitting a piece in two along creases: two regions grow from the piece's far ends, crossing a sharp
//! edge costs more (after Lévy et al. 2002's feature-guided growth and Sander et al. 2003), and the border is then smoothed.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::geom::{V3, add, cross, dot, length, normalize, scale, sub};
use crate::topology::{NONE, Topology};

/// How much more crossing an edge costs per unit of `1 - cos` of its dihedral angle.
const CREASE_WEIGHT: f64 = 10.0;

/// Border smoothing passes at most.
const SMOOTHING_PASSES: usize = 8;

/// Splits `faces` (ascending, at least two) in two along creases, then each side into connected parts.
pub(crate) fn split(topo: &Topology, faces: &[u32]) -> Vec<Vec<u32>> {
    debug_assert!(faces.len() >= 2 && faces.is_sorted());
    let local = LocalFaces::new(topo, faces);
    let seeds = far_ends(&local);
    let mut side = grow_two(&local, seeds);
    smooth_border(&local, seeds, &mut side);
    let (mut low, mut high) = (Vec::new(), Vec::new());
    for (i, &f) in faces.iter().enumerate() {
        if side[i] == 0 { &mut low } else { &mut high }.push(f);
    }
    let mut parts = connected_parts(topo, &low);
    parts.extend(connected_parts(topo, &high));
    parts
}

/// A piece's faces with their centroids, unit normals and in-piece neighbours (local indices).
struct LocalFaces {
    centroids: Vec<V3>,
    normals: Vec<Option<V3>>,
    neighbours: Vec<[u32; 3]>,
}

impl LocalFaces {
    fn new(topo: &Topology, faces: &[u32]) -> Self {
        let local = |g: u32| -> u32 {
            if g == NONE {
                return NONE;
            }
            faces.binary_search(&g).map_or(NONE, |i| i as u32)
        };
        Self {
            centroids: faces.iter().map(|&f| centroid(topo, f)).collect(),
            normals: faces.iter().map(|&f| face_normal(topo, f)).collect(),
            neighbours: faces
                .iter()
                .map(|&f| topo.neighbours[f as usize].map(local))
                .collect(),
        }
    }
}

/// Face centroid.
fn centroid(topo: &Topology, f: u32) -> V3 {
    let [a, b, c] = topo.faces[f as usize].map(|v| topo.positions[v as usize]);
    scale(add(add(a, b), c), 1.0 / 3.0)
}

/// Unit face normal, `None` when degenerate.
fn face_normal(topo: &Topology, f: u32) -> Option<V3> {
    let [a, b, c] = topo.faces[f as usize].map(|v| topo.positions[v as usize]);
    normalize(cross(sub(b, a), sub(c, a)))
}

/// Two faces far apart over the piece (a double sweep of shortest paths from face 0), as local indices.
fn far_ends(local: &LocalFaces) -> [u32; 2] {
    let a = farthest(&distances(local, 0));
    let b = farthest(&distances(local, a));
    if a == b {
        [0, (local.centroids.len() - 1) as u32]
    } else {
        [a.min(b), a.max(b)]
    }
}

/// Shortest centroid-path distance from face `from` to every face (infinity where unreached).
fn distances(local: &LocalFaces, from: u32) -> Vec<f64> {
    let mut dist = vec![f64::INFINITY; local.centroids.len()];
    let mut heap = BinaryHeap::new();
    heap.push(Reverse((0u64, from)));
    while let Some(Reverse((bits, i))) = heap.pop() {
        if dist[i as usize].is_finite() {
            continue;
        }
        let d = f64::from_bits(bits);
        dist[i as usize] = d;
        for &j in &local.neighbours[i as usize] {
            if j != NONE && !dist[j as usize].is_finite() {
                let step = length(sub(
                    local.centroids[j as usize],
                    local.centroids[i as usize],
                ));
                heap.push(Reverse(((d + step).to_bits(), j)));
            }
        }
    }
    dist
}

/// The reached face at the largest distance, ties by the lowest index.
fn farthest(dist: &[f64]) -> u32 {
    let mut best = 0;
    for (i, &d) in dist.iter().enumerate() {
        if d.is_finite() && d > dist[best] {
            best = i;
        }
    }
    best as u32
}

/// Cost of stepping between neighbouring faces: centroid distance, raised by the crease between them.
fn step_cost(local: &LocalFaces, i: usize, j: usize) -> f64 {
    let d = length(sub(local.centroids[j], local.centroids[i]));
    let bend = match (local.normals[i], local.normals[j]) {
        (Some(a), Some(b)) => (1.0 - dot(a, b)).max(0.0),
        _ => 0.0,
    };
    d * (1.0 + CREASE_WEIGHT * bend)
}

/// Grows sides 0 and 1 from the two seeds at once (cheapest path first); each face takes the side that reaches it first.
fn grow_two(local: &LocalFaces, seeds: [u32; 2]) -> Vec<u8> {
    let n = local.centroids.len();
    let mut side = vec![u8::MAX; n];
    let mut heap = BinaryHeap::new();
    heap.push(Reverse((0u64, seeds[0], 0u8)));
    heap.push(Reverse((0u64, seeds[1], 1u8)));
    while let Some(Reverse((cost_bits, i, s))) = heap.pop() {
        if side[i as usize] != u8::MAX {
            continue;
        }
        side[i as usize] = s;
        let cost = f64::from_bits(cost_bits);
        for &j in &local.neighbours[i as usize] {
            if j != NONE && side[j as usize] == u8::MAX {
                let next = cost + step_cost(local, i as usize, j as usize);
                heap.push(Reverse((next.to_bits(), j, s)));
            }
        }
    }
    // Faces no front reached (not connected to either seed) stay with side 0.
    for s in &mut side {
        if *s == u8::MAX {
            *s = 0;
        }
    }
    side
}

/// Moves a face to the other side while more of its in-piece neighbours are there (a shorter border); seeds stay.
fn smooth_border(local: &LocalFaces, seeds: [u32; 2], side: &mut [u8]) {
    for _ in 0..SMOOTHING_PASSES {
        let mut moved = false;
        for i in 0..side.len() {
            if seeds.contains(&(i as u32)) {
                continue;
            }
            let (mut same, mut other) = (0, 0);
            for &j in &local.neighbours[i] {
                if j != NONE {
                    if side[j as usize] == side[i] {
                        same += 1;
                    } else {
                        other += 1;
                    }
                }
            }
            if other > same {
                side[i] ^= 1;
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
}

/// Connected components of `faces` (ascending) over manifold links, each ascending, ordered by first face.
pub(crate) fn connected_parts(topo: &Topology, faces: &[u32]) -> Vec<Vec<u32>> {
    let member = |f: u32| faces.binary_search(&f).ok();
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
                if g == NONE {
                    continue;
                }
                if let Some(i) = member(g)
                    && !seen[i]
                {
                    seen[i] = true;
                    part.push(g);
                    stack.push(g);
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

    /// An L-shaped strip folded 90° along x = `fold`: `n` unit squares along x, the first `fold` flat, the rest standing up.
    fn folded_strip(n: u32, fold: u32) -> (Vec<[f32; 3]>, Vec<u32>) {
        let p = (0..=n)
            .flat_map(|x| {
                [0.0f32, 1.0].map(move |y| {
                    if x <= fold {
                        [x as f32, y, 0.0]
                    } else {
                        [fold as f32, y, (x - fold) as f32]
                    }
                })
            })
            .collect();
        let i = (0..n)
            .flat_map(|x| {
                let v = 2 * x;
                [v, v + 2, v + 3, v, v + 3, v + 1]
            })
            .collect();
        (p, i)
    }

    /// Number of piece-internal edges whose two faces land in different parts.
    fn border_edges(topo: &Topology, parts: &[Vec<u32>]) -> usize {
        let mut part_of = vec![usize::MAX; topo.faces.len()];
        for (k, part) in parts.iter().enumerate() {
            for &f in part {
                part_of[f as usize] = k;
            }
        }
        let mut count = 0;
        for (f, links) in topo.neighbours.iter().enumerate() {
            for &g in links {
                if g != NONE && (f as u32) < g && part_of[f] != part_of[g as usize] {
                    count += 1;
                }
            }
        }
        count
    }

    #[test]
    fn a_split_follows_a_crease_off_the_middle() {
        // Seven squares flat, three standing: the median would cut at 5, the crease is at 7.
        let (p, i) = folded_strip(10, 7);
        let topo = build(&p, &i);
        let faces: Vec<u32> = (0..20).collect();
        let parts = split(&topo, &faces);
        assert_eq!(parts, vec![(0..14).collect::<Vec<_>>(), (14..20).collect()]);
    }

    #[test]
    fn a_split_border_on_a_flat_grid_is_short() {
        let n = 12u32;
        let p: Vec<[f32; 3]> = (0..=n)
            .flat_map(|y| (0..=n).map(move |x| [x as f32, y as f32 * 0.5, 0.0]))
            .collect();
        let i: Vec<u32> = (0..n)
            .flat_map(|y| {
                (0..n).flat_map(move |x| {
                    let v = y * (n + 1) + x;
                    [v, v + 1, v + n + 2, v, v + n + 2, v + n + 1]
                })
            })
            .collect();
        let topo = build(&p, &i);
        let faces: Vec<u32> = (0..2 * n * n).collect();
        let parts = split(&topo, &faces);
        assert_eq!(parts.len(), 2);
        let sizes = [parts[0].len(), parts[1].len()];
        assert!(sizes.iter().all(|&s| s >= faces.len() / 4), "{sizes:?}");
        // A straight cut across the grid's short side crosses at most 2n - 1 edges; jagged ones cross more.
        assert!(
            border_edges(&topo, &parts) < 2 * n as usize,
            "{}",
            border_edges(&topo, &parts)
        );
    }

    #[test]
    fn the_farthest_face_ties_to_the_lowest_index() {
        assert_eq!(farthest(&[0.0, 2.0, 1.0, 2.0, f64::INFINITY]), 1);
    }

    /// Faces 0 and 1 of a quad, plus a lone triangle (face 2) far away.
    fn quad_and_island() -> Topology {
        let p = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, 0.0],
            [5.0, 0.0, 0.0],
            [6.0, 0.0, 0.0],
            [5.0, 1.0, 0.0],
        ];
        build(&p, &[0, 1, 2, 0, 2, 3, 4, 5, 6])
    }

    #[test]
    fn faces_neither_front_reaches_go_to_the_first_side() {
        let topo = quad_and_island();
        let local = LocalFaces::new(&topo, &[0, 1, 2]);
        assert_eq!(grow_two(&local, [0, 1]), vec![0, 1, 0]);
    }

    #[test]
    fn a_piece_whose_far_ends_coincide_falls_back_to_its_first_and_last_faces() {
        // Faces 0 and 2 share no edge: both sweeps end where they start, on local face 0.
        let topo = quad_and_island();
        let pair = LocalFaces::new(&topo, &[0, 2]);
        assert_eq!(far_ends(&pair), [0, 1]);
    }

    #[test]
    fn every_face_lands_in_exactly_one_part() {
        let (p, i) = folded_strip(9, 4);
        let topo = build(&p, &i);
        let faces: Vec<u32> = (0..18).collect();
        let mut all: Vec<u32> = split(&topo, &faces).concat();
        all.sort_unstable();
        assert_eq!(all, faces);
    }
}
