//! Welding by exact position and manifold face adjacency.

use crate::geom::{V3, widen};

/// No neighbour across an edge (boundary, non-manifold or inconsistently wound).
pub(crate) const NONE: u32 = u32::MAX;

/// A welded triangle mesh with face adjacency.
#[derive(Debug, Clone)]
pub(crate) struct Topology {
    /// Source vertex → welded vertex.
    pub weld: Vec<u32>,
    /// Welded vertex positions.
    pub positions: Vec<V3>,
    /// Welded corners per face.
    pub faces: Vec<[u32; 3]>,
    /// Neighbour across edge `k` (corner `k` → `k + 1`) per face, or [`NONE`].
    pub neighbours: Vec<[u32; 3]>,
}

/// Welds `positions` by exact bit pattern and links faces across manifold, consistently wound edges.
pub(crate) fn build(positions: &[[f32; 3]], indices: &[u32]) -> Topology {
    let (weld, welded) = weld_positions(positions);
    let faces: Vec<[u32; 3]> = indices
        .as_chunks::<3>()
        .0
        .iter()
        .map(|t| {
            [
                weld[t[0] as usize],
                weld[t[1] as usize],
                weld[t[2] as usize],
            ]
        })
        .collect();
    let neighbours = link_faces(&faces);
    Topology {
        weld,
        positions: welded,
        faces,
        neighbours,
    }
}

/// A position's bit pattern with `-0.0` folded onto `0.0`.
fn position_key(p: [f32; 3]) -> [u32; 3] {
    p.map(|c| if c == 0.0 { 0 } else { c.to_bits() })
}

/// Maps every source vertex to the lowest-indexed vertex at the same position, renumbered densely.
fn weld_positions(positions: &[[f32; 3]]) -> (Vec<u32>, Vec<V3>) {
    let mut order: Vec<u32> = (0..positions.len() as u32).collect();
    order.sort_unstable_by_key(|&i| (position_key(positions[i as usize]), i));
    let mut weld = vec![0u32; positions.len()];
    let mut first_of_group = vec![0u32; positions.len()];
    let mut previous: Option<[u32; 3]> = None;
    let mut leader = 0;
    for &i in &order {
        let key = position_key(positions[i as usize]);
        if previous != Some(key) {
            leader = i;
            previous = Some(key);
        }
        first_of_group[i as usize] = leader;
    }
    // Dense ids in order of each group's lowest source index.
    let mut id_of_leader = vec![NONE; positions.len()];
    let mut welded = Vec::new();
    for (i, &lead) in first_of_group.iter().enumerate() {
        if id_of_leader[lead as usize] == NONE {
            id_of_leader[lead as usize] = welded.len() as u32;
            welded.push(widen(positions[lead as usize]));
        }
        weld[i] = id_of_leader[lead as usize];
    }
    (weld, welded)
}

/// Links each face edge to the one other face that uses it in the opposite direction.
fn link_faces(faces: &[[u32; 3]]) -> Vec<[u32; 3]> {
    // (low, high, face, edge, forward)
    let mut edges: Vec<(u32, u32, u32, u8, bool)> = Vec::with_capacity(faces.len() * 3);
    for (f, t) in faces.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            if a != b {
                edges.push((a.min(b), a.max(b), f as u32, k as u8, a < b));
            }
        }
    }
    edges.sort_unstable();
    let mut neighbours = vec![[NONE; 3]; faces.len()];
    for group in edges.chunk_by(|x, y| (x.0, x.1) == (y.0, y.1)) {
        if let [e0, e1] = group
            && e0.4 != e1.4
            && e0.2 != e1.2
        {
            neighbours[e0.2 as usize][e0.3 as usize] = e1.2;
            neighbours[e1.2 as usize][e1.3 as usize] = e0.2;
        }
    }
    neighbours
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_vertices_weld_and_faces_link() {
        // Two triangles of a quad, the shared edge's vertices duplicated.
        let p = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.0, 1.0, -0.0],
            [0.0, 0.0, 0.0],
        ];
        let t = build(&p, &[0, 1, 2, 5, 3, 4]);
        assert_eq!(t.weld, vec![0, 1, 2, 2, 3, 0]);
        assert_eq!(t.positions.len(), 4);
        assert_eq!(t.neighbours[0], [NONE, NONE, 1]);
        assert_eq!(t.neighbours[1], [0, NONE, NONE]);
    }

    #[test]
    fn non_manifold_edges_are_not_links() {
        let p = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, -1.0, 0.0],
            [0.0, 0.0, 1.0],
        ];
        let t = build(&p, &[0, 1, 2, 1, 0, 3, 1, 0, 4]);
        assert!(t.neighbours.iter().all(|n| *n == [NONE; 3]));
    }

    #[test]
    fn inconsistent_winding_is_not_a_link() {
        let p = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, -1.0, 0.0],
        ];
        let t = build(&p, &[0, 1, 2, 0, 1, 3]);
        assert!(t.neighbours.iter().all(|n| *n == [NONE; 3]));
    }

    #[test]
    fn negative_zero_welds_with_zero() {
        let p = [[0.0, 0.0, 0.0], [-0.0, 0.0, -0.0], [1.0, 0.0, 0.0]];
        assert_eq!(build(&p, &[]).weld, vec![0, 0, 1]);
    }
}
