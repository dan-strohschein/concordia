//! The hierarchy flattened into the row buffers `shaders/bvh.slang` reads (16-byte rows).

use concordia_core::math::{Mat4, Vec3};

use crate::{Accel, Node, Tree};

/// Rows per instance in [`GpuBvh::instances`]: world → object (3), then `[mesh, 0, 0, 0]`.
pub const INSTANCE_ROWS: u32 = 4;
/// `tlas_node` when there are no instances.
pub const NO_TLAS: u32 = u32::MAX;

/// An [`Accel`] in the GPU layout; upload each buffer and pass their bindless indices.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct GpuBvh {
    /// Every tree's nodes (mesh trees, then the instance tree), 2 rows each: `[min, first]`,
    /// `[max, count]` (floats as bits).
    pub nodes: Vec<[u32; 4]>,
    /// Every tree's leaf order, concatenated.
    pub order: Vec<u32>,
    /// Every mesh's triangles, 3 rows each (corners, floats as bits).
    pub tris: Vec<[u32; 4]>,
    /// Per mesh: `[first node, first triangle, first order entry, 0]`.
    pub meshes: Vec<[u32; 4]>,
    /// Per instance, [`INSTANCE_ROWS`] rows.
    pub instances: Vec<[u32; 4]>,
    /// The instance tree's first node ([`NO_TLAS`] when empty).
    pub tlas_node: u32,
    /// The instance tree's first order entry.
    pub tlas_order: u32,
}

impl GpuBvh {
    /// Flattens `accel`.
    pub fn pack(accel: &Accel) -> Self {
        let mut out = Self::default();
        for mesh in accel.meshes() {
            out.meshes.push([
                (out.nodes.len() / 2) as u32,
                (out.tris.len() / 3) as u32,
                out.order.len() as u32,
                0,
            ]);
            for t in mesh.triangles() {
                out.tris.extend(t.v.map(|v| bits([v.x, v.y, v.z, 0.0])));
            }
            out.push_tree(mesh.nodes(), mesh.order());
        }
        out.instances = Self::instance_rows(accel);
        let tree: &Tree = accel.tree();
        (out.tlas_node, out.tlas_order) = if tree.nodes().is_empty() {
            (NO_TLAS, 0)
        } else {
            ((out.nodes.len() / 2) as u32, out.order.len() as u32)
        };
        out.push_tree(tree.nodes(), tree.order());
        out
    }

    /// [`GpuBvh::instances`] alone: what changes as instances move.
    pub fn instance_rows(accel: &Accel) -> Vec<[u32; 4]> {
        let placed = accel.instances().iter().zip(accel.inverses());
        placed
            .flat_map(|(instance, inverse)| {
                let [a, b, c] = [0, 1, 2].map(|r| bits(row(inverse, r)));
                [a, b, c, [instance.mesh, 0, 0, 0]]
            })
            .collect()
    }

    fn push_tree(&mut self, nodes: &[Node], order: &[u32]) {
        self.nodes.extend(node_rows(nodes));
        self.order.extend_from_slice(order);
    }

    /// One standalone tree's node rows, in [`GpuBvh::nodes`]' layout (`bvh.slang`'s
    /// `bvh_point_walk` reads them with the tree's [`Tree::order`]).
    pub fn tree_rows(tree: &Tree) -> Vec<[u32; 4]> {
        node_rows(tree.nodes()).collect()
    }

    /// One standalone tree as rows to follow a table's own: its leaf order, four words to a row,
    /// then [`GpuBvh::tree_rows`].
    pub fn packed_rows(tree: &Tree) -> Vec<[u32; 4]> {
        tree.order()
            .chunks(4)
            .map(|c| std::array::from_fn(|i| c.get(i).copied().unwrap_or(0)))
            .chain(node_rows(tree.nodes()))
            .collect()
    }
}

/// Two rows a node: `[min, first]`, `[max, count]`.
fn node_rows(nodes: &[Node]) -> impl Iterator<Item = [u32; 4]> + '_ {
    nodes
        .iter()
        .flat_map(|n| [corner(n.min, n.first), corner(n.max, n.count)])
}

fn corner(p: Vec3, word: u32) -> [u32; 4] {
    [p.x.to_bits(), p.y.to_bits(), p.z.to_bits(), word]
}

fn bits(v: [f32; 4]) -> [u32; 4] {
    v.map(f32::to_bits)
}

/// Row `r` of `m` (so `dot(row, (p, 1))` is that coordinate of `m · p`).
fn row(m: &Mat4, r: usize) -> [f32; 4] {
    [m.x_axis[r], m.y_axis[r], m.z_axis[r], m.w_axis[r]]
}
