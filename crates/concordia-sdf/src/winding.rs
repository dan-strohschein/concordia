//! Generalized winding numbers (Jacobson, Kavan & Sorkine-Hornung 2013): the solid angle a mesh
//! subtends, over 4π; about ±1 inside a closed mesh (by its orientation) and 0 outside, and
//! graceful on open ones. Fast form (Barill et al., "Fast Winding Numbers for Soups and Clouds",
//! 2018): a far BVH node counts as one dipole, its area-weighted normal at its centroid.

use concordia_bvh::{Bvh, Triangle};
use concordia_core::math::Vec3;

/// A node counts as a dipole when the point is this many times its radius away.
const BETA: f32 = 2.0;

/// A node's sums: its triangles' area-weighted centroid and normal, and a radius about it.
#[derive(Debug, Clone, Copy, Default)]
struct NodeSum {
    center: Vec3,
    radius: f32,
    normal: Vec3,
}

/// The winding-number evaluator over one mesh's hierarchy.
pub(crate) struct Winding<'a> {
    bvh: &'a Bvh,
    sums: Vec<NodeSum>,
}

impl<'a> Winding<'a> {
    pub(crate) fn new(bvh: &'a Bvh) -> Self {
        let nodes = bvh.nodes();
        let mut sums = vec![NodeSum::default(); nodes.len()];
        let mut area = vec![0.0f32; nodes.len()];
        // Depth-first: children come after their parent, so reverse order sees them first.
        for index in (0..nodes.len()).rev() {
            let node = nodes[index];
            let (mut weighted, mut normal, mut total) = (Vec3::ZERO, Vec3::ZERO, 0.0f32);
            if node.count > 0 {
                let leaves = &bvh.order()[node.first as usize..(node.first + node.count) as usize];
                for &prim in leaves {
                    let t = bvh.triangles()[prim as usize];
                    let n = (t.v[1] - t.v[0]).cross(t.v[2] - t.v[0]) * 0.5;
                    let a = n.length();
                    weighted += (t.v[0] + t.v[1] + t.v[2]) / 3.0 * a;
                    normal += n;
                    total += a;
                }
            } else {
                for child in [index + 1, node.first as usize] {
                    weighted += sums[child].center * area[child];
                    normal += sums[child].normal;
                    total += area[child];
                }
            }
            let center = match total > 0.0 {
                true => weighted / total,
                false => (node.min + node.max) * 0.5,
            };
            let radius = (node.max - center)
                .abs()
                .max((center - node.min).abs())
                .length();
            sums[index] = NodeSum {
                center,
                radius,
                normal,
            };
            area[index] = total;
        }
        Self { bvh, sums }
    }

    /// The winding number at `p`.
    pub(crate) fn at(&self, p: Vec3) -> f32 {
        let nodes = self.bvh.nodes();
        if nodes.is_empty() {
            return 0.0;
        }
        let mut total = 0.0f32;
        let mut stack = vec![0usize];
        while let Some(index) = stack.pop() {
            let (node, sum) = (nodes[index], self.sums[index]);
            let to = sum.center - p;
            let dist = to.length();
            if dist > BETA * sum.radius {
                total += sum.normal.dot(to) / (dist * dist * dist) / (4.0 * std::f32::consts::PI);
                continue;
            }
            if node.count > 0 {
                let leaves =
                    &self.bvh.order()[node.first as usize..(node.first + node.count) as usize];
                for &prim in leaves {
                    total += solid_angle(&self.bvh.triangles()[prim as usize], p)
                        / (4.0 * std::f32::consts::PI);
                }
                continue;
            }
            stack.push(node.first as usize);
            stack.push(index + 1);
        }
        total
    }
}

/// The solid angle `t` subtends at `p` (Van Oosterom & Strackee 1983), signed by its winding.
fn solid_angle(t: &Triangle, p: Vec3) -> f32 {
    let [a, b, c] = t.v.map(|v| v - p);
    let (la, lb, lc) = (a.length(), b.length(), c.length());
    let numerator = a.dot(b.cross(c));
    let denominator = la * lb * lc + a.dot(b) * lc + b.dot(c) * la + c.dot(a) * lb;
    2.0 * numerator.atan2(denominator)
}
