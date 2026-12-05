//! Charts and seams: faces joined across edges whose two sides agree on the UVs at both ends.

use super::{UvMesh, norm3, saturate, sub3};

/// Charts per face and the total seam length.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Topology {
    /// Each face's chart, numbered in order of first appearance.
    pub(super) chart_of: Vec<u32>,
    /// Chart count.
    pub(super) charts: u32,
    /// Total 3D length of edges whose faces disagree on the UVs.
    pub(super) seam_length: f64,
}

/// One face's use of a (position-welded) edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct EdgeUse {
    /// Welded endpoint ids, smaller first.
    key: (u32, u32),
    face: u32,
    /// The UV bits at the `key.0` end, then at the `key.1` end.
    uv: [[u32; 2]; 2],
    /// A vertex at each end, for the 3D length.
    ends: [u32; 2],
}

impl Topology {
    /// Charts and seams of `mesh` (vertices are welded by exact position).
    pub(super) fn build(mesh: &UvMesh<'_>) -> Self {
        let weld = weld_positions(mesh.positions);
        let uses = edge_uses(mesh, &weld);
        let faces = mesh.indices.len() / 3;
        let mut sets = DisjointSets::new(faces);
        let mut seam_length = 0.0;
        for group in uses.chunk_by(|a, b| a.key == b.key) {
            if join_continuous(group, &mut sets) {
                let [a, b] = group[0]
                    .ends
                    .map(|v| mesh.positions[v as usize].map(f64::from));
                seam_length += norm3(sub3(a, b));
            }
        }
        let (chart_of, charts) = sets.labels();
        Self {
            chart_of,
            charts,
            seam_length,
        }
    }
}

/// Joins the faces of one edge whose UVs agree; true if any two of them disagree (a seam).
fn join_continuous(group: &[EdgeUse], sets: &mut DisjointSets) -> bool {
    let mut seam = false;
    for (i, a) in group.iter().enumerate() {
        for b in &group[i + 1..] {
            if a.uv == b.uv {
                sets.union(a.face, b.face);
            } else {
                seam = true;
            }
        }
    }
    seam
}

/// A canonical id per vertex: equal for bit-identical positions (−0 equals +0).
fn weld_positions(positions: &[[f32; 3]]) -> Vec<u32> {
    let bits = |i: usize| positions[i].map(|v| (v + 0.0).to_bits());
    let mut order: Vec<u32> = (0..saturate(positions.len())).collect();
    order.sort_by_key(|i| (bits(*i as usize), *i));
    let mut weld = vec![0u32; positions.len()];
    let mut id = 0u32;
    for (k, i) in order.iter().enumerate() {
        if k > 0 && bits(order[k - 1] as usize) != bits(*i as usize) {
            id += 1;
        }
        weld[*i as usize] = id;
    }
    weld
}

/// Every face's use of every non-degenerate edge, sorted by edge.
fn edge_uses(mesh: &UvMesh<'_>, weld: &[u32]) -> Vec<EdgeUse> {
    let uv_bits = |v: u32| mesh.uvs[v as usize].map(|x| (x + 0.0).to_bits());
    let mut uses = Vec::with_capacity(mesh.indices.len());
    for (face, t) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            let (wa, wb) = (weld[a as usize], weld[b as usize]);
            if wa == wb {
                continue;
            }
            let (lo, hi) = if wa < wb { (a, b) } else { (b, a) };
            uses.push(EdgeUse {
                key: (wa.min(wb), wa.max(wb)),
                face: saturate(face),
                uv: [uv_bits(lo), uv_bits(hi)],
                ends: [lo, hi],
            });
        }
    }
    uses.sort_unstable();
    uses
}

/// Union-find over faces; the smaller index becomes the root, so labels are deterministic.
struct DisjointSets {
    parent: Vec<u32>,
}

impl DisjointSets {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..saturate(n)).collect(),
        }
    }

    fn find(&mut self, mut x: u32) -> u32 {
        while self.parent[x as usize] != x {
            let up = self.parent[self.parent[x as usize] as usize];
            self.parent[x as usize] = up;
            x = up;
        }
        x
    }

    fn union(&mut self, a: u32, b: u32) {
        let (ra, rb) = (self.find(a), self.find(b));
        let (lo, hi) = (ra.min(rb), ra.max(rb));
        self.parent[hi as usize] = lo;
    }

    /// Each element's set, numbered by first appearance, and the set count.
    fn labels(&mut self) -> (Vec<u32>, u32) {
        let n = self.parent.len();
        let mut label = vec![u32::MAX; n];
        let mut next = 0u32;
        let mut out = Vec::with_capacity(n);
        for x in 0..saturate(n) {
            let root = self.find(x) as usize;
            if label[root] == u32::MAX {
                label[root] = next;
                next += 1;
            }
            out.push(label[root]);
        }
        (out, next)
    }
}
