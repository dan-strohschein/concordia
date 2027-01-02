//! A bounding-volume hierarchy over triangles, built on the CPU with binned SAH (Wald 2007) and
//! flattened depth-first, so the CPU traversal and the GPU's (4.1b3) read the same arrays.

use concordia_core::math::Vec3;
use concordia_core::wide;

use crate::BvhError;
use crate::geometry::{Hit, Ray, Triangle};

/// Bins per split axis.
const BINS: usize = 16;
/// Leaves hold at most this many triangles.
const MAX_LEAF: usize = 4;
/// A large tree is built in about this many branches at once.
const PARTS: usize = 32;
/// Branches over fewer primitives aren't worth sharing out.
const PART_LEAST: usize = 1024;
/// Conservative slab test: tmax grows by 2·γ(3) (Ize, "Robust BVH Ray Traversal", JCGT 2013).
const ROBUST: f32 = 1.0 + 2.0 * (3.0 * f32::EPSILON * 0.5) / (1.0 - 3.0 * f32::EPSILON * 0.5);

/// One node: bounds and either two children (`count == 0`: the left child is the next node, the
/// right one is `first`) or a leaf (`count` triangles from `first` in `order`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Node {
    /// Bounds' minimum corner.
    pub min: Vec3,
    /// Bounds' maximum corner.
    pub max: Vec3,
    /// Right child (inner node) or first index into `order` (leaf).
    pub first: u32,
    /// Triangles in the leaf (0 for inner nodes).
    pub count: u32,
}

/// A hierarchy over boxes (triangles, or instances): flattened nodes and the leaf order.
#[derive(Debug, Clone, Default)]
pub struct Tree {
    nodes: Vec<Node>,
    order: Vec<u32>,
}

impl Tree {
    /// Builds a hierarchy over primitives with these (min, max) bounds.
    pub fn build(bounds: &[(Vec3, Vec3)]) -> Self {
        Self::build_by(bounds, (bounds.len() / PARTS).max(PART_LEAST))
    }

    /// [`Tree::build`] with its branches over at most `part` primitives built side by side; the
    /// tree is the same whatever `part` is.
    fn build_by(bounds: &[(Vec3, Vec3)], part: usize) -> Self {
        let mut tree = Self {
            nodes: Vec::with_capacity(bounds.len().max(1) * 2),
            order: (0..bounds.len() as u32).collect(),
        };
        if bounds.is_empty() {
            return tree;
        }
        let builder = Builder {
            centroids: bounds.iter().map(|(lo, hi)| (*lo + *hi) * 0.5).collect(),
            bounds,
        };
        let mut sizes = Vec::new();
        let top = builder.top(&mut tree.order, part, &mut sizes);
        let (mut parts, mut rest) = (Vec::new(), tree.order.as_mut_slice());
        for size in sizes {
            let (mine, after) = rest.split_at_mut(size);
            parts.push((mine, Vec::new()));
            rest = after;
        }
        wide::each(&mut parts, bounds.len(), |(order, nodes)| {
            builder.node(nodes, order, 0);
        });
        let mut start = 0;
        let mut parts = parts.into_iter().map(|(order, nodes)| {
            let at = start;
            start += order.len() as u32;
            (at, nodes)
        });
        top.join(&mut parts, &mut tree.nodes);
        tree
    }

    /// The flattened nodes (root first).
    pub fn nodes(&self) -> &[Node] {
        &self.nodes
    }

    /// Primitive indices in leaf order.
    pub fn order(&self) -> &[u32] {
        &self.order
    }

    /// Recomputes every node's bounds from the primitives' new `bounds` (same count and order as
    /// the build), keeping the tree's shape.
    pub fn refit(&mut self, bounds: &[(Vec3, Vec3)]) -> Result<(), BvhError> {
        if bounds.len() != self.order.len() {
            return Err(BvhError::CountMismatch {
                expected: self.order.len(),
                got: bounds.len(),
            });
        }
        // Depth-first: both children come after their parent, so reverse order sees them first.
        for index in (0..self.nodes.len()).rev() {
            let node = self.nodes[index];
            let (min, max) = if node.count > 0 {
                let leaves = &self.order[node.first as usize..(node.first + node.count) as usize];
                leaves
                    .iter()
                    .fold(EMPTY, |acc, &p| merge(acc, bounds[p as usize]))
            } else {
                let (l, r) = (&self.nodes[index + 1], &self.nodes[node.first as usize]);
                merge((l.min, l.max), (r.min, r.max))
            };
            (self.nodes[index].min, self.nodes[index].max) = (min, max);
        }
        Ok(())
    }

    /// What walking it costs, to compare its shapes over the same primitives: its nodes' summed
    /// surface over the root's (the surface area heuristic).
    pub fn cost(&self) -> f32 {
        let area = |n: &Node| {
            let d = (n.max - n.min).max(Vec3::ZERO);
            d.x * d.y + d.y * d.z + d.z * d.x
        };
        let root = self.nodes.first().map_or(0.0, area);
        self.nodes.iter().map(area).sum::<f32>() / root.max(f32::MIN_POSITIVE)
    }

    /// Visits the primitives whose boxes lie within `radius` of `point`, nearest box first.
    /// `leaf` returns the primitive's distance if it is nearer than any so far; the search then
    /// shrinks to it, so only boxes that could hold something nearer are opened.
    pub fn nearest(&self, point: Vec3, radius: f32, mut leaf: impl FnMut(u32, f32) -> Option<f32>) {
        if self.nodes.is_empty() || radius.is_nan() {
            return;
        }
        let mut best = radius;
        let mut stack = [(0u32, 0.0f32); 64];
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let (index, entry) = stack[top];
            if entry > best {
                continue;
            }
            let node = &self.nodes[index as usize];
            if node.count > 0 {
                let leaves = &self.order[node.first as usize..(node.first + node.count) as usize];
                for &prim in leaves {
                    if let Some(d) = leaf(prim, best) {
                        best = best.min(d);
                    }
                }
                continue;
            }
            let (left, right) = (index + 1, node.first);
            let gap = |child: u32| box_distance(&self.nodes[child as usize], point);
            let (dl, dr) = (gap(left), gap(right));
            // Push the farther child first so the nearer one is opened next.
            let order = match dl <= dr {
                true => [(right, dr), (left, dl)],
                false => [(left, dl), (right, dr)],
            };
            for (child, d) in order {
                debug_assert!(top < stack.len(), "tree deeper than its stack");
                if d <= best && top < stack.len() {
                    stack[top] = (child, d);
                    top += 1;
                }
            }
        }
    }

    /// Visits the primitives whose boxes `ray` crosses, nearest box first. `leaf` may shorten
    /// the ray (`t_max`) and returns true to stop.
    pub fn walk(&self, ray: &mut Ray, mut leaf: impl FnMut(u32, &mut Ray) -> bool) {
        if self.nodes.is_empty() {
            return;
        }
        let inv = Vec3::ONE / ray.dir;
        let mut stack = [0u32; 64];
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let index = stack[top];
            let node = &self.nodes[index as usize];
            if slab(node, ray, inv).is_none() {
                continue;
            }
            if node.count > 0 {
                let leaves = &self.order[node.first as usize..(node.first + node.count) as usize];
                for &prim in leaves {
                    if leaf(prim, ray) {
                        return;
                    }
                }
                continue;
            }
            let (left, right) = (index + 1, node.first);
            let near = |child: u32| slab(&self.nodes[child as usize], ray, inv);
            // Push the farther child first so the nearer one is visited next.
            let order = match (near(left), near(right)) {
                (Some(a), Some(b)) if a <= b => [Some(right), Some(left)],
                (Some(_), Some(_)) => [Some(left), Some(right)],
                (Some(_), None) => [None, Some(left)],
                (None, Some(_)) => [None, Some(right)],
                (None, None) => [None, None],
            };
            for child in order.into_iter().flatten() {
                debug_assert!(top < stack.len(), "tree deeper than its stack");
                if top < stack.len() {
                    stack[top] = child;
                    top += 1;
                }
            }
        }
    }
}

/// The triangle nearest a point: where on it, how far, and which.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Closest {
    /// The nearest point on the triangle.
    pub point: Vec3,
    /// Its distance from the query point.
    pub distance: f32,
    /// The triangle's index.
    pub prim: u32,
}

/// A hierarchy over a triangle list (hits name indices into that list).
#[derive(Debug, Clone, Default)]
pub struct Bvh {
    triangles: Vec<Triangle>,
    tree: Tree,
}

impl Bvh {
    /// Builds a hierarchy over `triangles`.
    pub fn build(triangles: &[Triangle]) -> Self {
        let bounds: Vec<_> = triangles.iter().map(Triangle::bounds).collect();
        Self {
            triangles: triangles.to_vec(),
            tree: Tree::build(&bounds),
        }
    }

    /// Moves the triangles to `triangles` (same count and order) and refits the bounds, keeping
    /// the tree's shape: cheaper than a rebuild, slower to trace as the motion grows.
    pub fn refit(&mut self, triangles: &[Triangle]) -> Result<(), BvhError> {
        let bounds: Vec<_> = triangles.iter().map(Triangle::bounds).collect();
        self.tree.refit(&bounds)?;
        self.triangles.copy_from_slice(triangles);
        Ok(())
    }

    /// The nearest hit along `ray`.
    pub fn intersect(&self, ray: &Ray) -> Option<Hit> {
        let mut nearest = None;
        // Each hit shortens the ray, so every later one is nearer.
        self.tree.walk(&mut ray.clone(), |prim, ray| {
            if let Some(hit) = self.triangles[prim as usize].intersect(ray, prim) {
                ray.t_max = hit.t;
                nearest = Some(hit);
            }
            false
        });
        nearest
    }

    /// The triangle nearest `point` within `radius` (M9 9.1a: distance fields; ties keep the
    /// lowest index).
    pub fn closest(&self, point: Vec3, radius: f32) -> Option<Closest> {
        let mut found: Option<Closest> = None;
        self.tree.nearest(point, radius, |prim, best| {
            let at = self.triangles[prim as usize].closest_point(point);
            let distance = (at - point).length();
            let better = match found {
                Some(f) => distance < f.distance || (distance == f.distance && prim < f.prim),
                None => distance <= best,
            };
            if !better {
                return None;
            }
            found = Some(Closest {
                point: at,
                distance,
                prim,
            });
            Some(distance)
        });
        found
    }

    /// True if anything blocks `ray` (shadow rays; stops at the first hit).
    pub fn occluded(&self, ray: &Ray) -> bool {
        let mut blocked = false;
        self.tree.walk(&mut ray.clone(), |prim, ray| {
            blocked = self.triangles[prim as usize].intersect(ray, prim).is_some();
            blocked
        });
        blocked
    }

    /// The triangles, in the caller's order.
    pub fn triangles(&self) -> &[Triangle] {
        &self.triangles
    }

    /// The mesh's bounds (min, max); empty meshes have inverted bounds.
    pub fn bounds(&self) -> (Vec3, Vec3) {
        self.tree.nodes().first().map_or(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |n| (n.min, n.max),
        )
    }

    /// The flattened nodes (root first).
    pub fn nodes(&self) -> &[Node] {
        self.tree.nodes()
    }

    /// Triangle indices in leaf order.
    pub fn order(&self) -> &[u32] {
        self.tree.order()
    }
}

/// How far `p` is from `node`'s box (0 inside it).
fn box_distance(node: &Node, p: Vec3) -> f32 {
    (node.min - p).max(p - node.max).max(Vec3::ZERO).length()
}

/// The entry distance into `node`'s box, if the ray crosses it within its range.
fn slab(node: &Node, ray: &Ray, inv: Vec3) -> Option<f32> {
    let t0 = (node.min - ray.origin) * inv;
    let t1 = (node.max - ray.origin) * inv;
    // min/max ignore NaN (0 · ∞ on a slab boundary), so such an axis never culls.
    let near = t0.min(t1).max_element().max(ray.t_min);
    let exit = t0.max(t1).min_element() * ROBUST;
    (near <= exit.min(ray.t_max)).then_some(near)
}

/// Bounds containing nothing.
const EMPTY: (Vec3, Vec3) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));

/// The bounds of both.
fn merge(a: (Vec3, Vec3), b: (Vec3, Vec3)) -> (Vec3, Vec3) {
    (a.0.min(b.0), a.1.max(b.1))
}

/// The top of a tree whose branches are built apart.
enum Top {
    /// The next branch.
    Part,
    Split(Box<[Top; 2]>),
}

impl Top {
    /// Appends its nodes to `out`, depth first; `parts` are its branches in order: where each one's
    /// primitives start, and its nodes as if it were the whole tree.
    fn join(self, parts: &mut impl Iterator<Item = (u32, Vec<Node>)>, out: &mut Vec<Node>) {
        let index = out.len();
        match self {
            Self::Part => {
                let (start, nodes) = parts.next().unwrap_or_default();
                out.extend(nodes.into_iter().map(|n| Node {
                    first: n.first + if n.count > 0 { start } else { index as u32 },
                    ..n
                }));
            }
            Self::Split(halves) => {
                let (min, max) = EMPTY;
                out.push(Node {
                    min,
                    max,
                    first: 0,
                    count: 0,
                });
                let [left, right] = *halves;
                left.join(parts, out);
                let first = out.len();
                right.join(parts, out);
                let (l, r) = (out[index + 1], out[first]);
                let (min, max) = merge((l.min, l.max), (r.min, r.max));
                out[index] = Node {
                    min,
                    max,
                    first: first as u32,
                    count: 0,
                };
            }
        }
    }
}

/// Builds nodes over slices of the leaf order, each in ascending order of its primitives.
struct Builder<'a> {
    centroids: Vec<Vec3>,
    bounds: &'a [(Vec3, Vec3)],
}

impl Builder<'_> {
    /// Splits `order` into branches of at most `part` primitives, whose `sizes` it gives.
    fn top(&self, order: &mut [u32], part: usize, sizes: &mut Vec<usize>) -> Top {
        let mid = match order.len() > part.max(MAX_LEAF) {
            true => self.split(order),
            false => None,
        };
        let Some(mid) = mid else {
            sizes.push(order.len());
            return Top::Part;
        };
        let (left, right) = order.split_at_mut(mid);
        let left = self.top(left, part, sizes);
        Top::Split(Box::new([left, self.top(right, part, sizes)]))
    }

    /// Appends the nodes over `order`, which starts at `start` of its branch.
    fn node(&self, nodes: &mut Vec<Node>, order: &mut [u32], start: usize) {
        let index = nodes.len();
        let (min, max) = self.span(order);
        nodes.push(Node {
            min,
            max,
            first: start as u32,
            count: order.len() as u32,
        });
        if order.len() <= MAX_LEAF {
            return;
        }
        let Some(mid) = self.split(order) else {
            return;
        };
        let (left, right) = order.split_at_mut(mid);
        self.node(nodes, left, start);
        nodes[index].first = nodes.len() as u32;
        nodes[index].count = 0;
        self.node(nodes, right, start + mid);
    }

    fn span(&self, prims: &[u32]) -> (Vec3, Vec3) {
        prims
            .iter()
            .fold(EMPTY, |acc, &p| merge(acc, self.bounds[p as usize]))
    }

    /// Partitions `order` at the cheapest binned SAH split, each side keeping its order; None when
    /// no split beats a leaf (or all centroids coincide).
    fn split(&self, order: &mut [u32]) -> Option<usize> {
        let prims = &*order;
        let (cmin, cmax) = prims.iter().fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(lo, hi), &p| {
                (
                    lo.min(self.centroids[p as usize]),
                    hi.max(self.centroids[p as usize]),
                )
            },
        );
        let extent = cmax - cmin;
        let axis = if extent.x >= extent.y && extent.x >= extent.z {
            0
        } else if extent.y >= extent.z {
            1
        } else {
            2
        };
        if extent[axis] <= 0.0 {
            return None;
        }
        let bin_of = |p: u32| {
            let f = (self.centroids[p as usize][axis] - cmin[axis]) / extent[axis];
            ((f * BINS as f32) as usize).min(BINS - 1)
        };
        let mut bins = [(EMPTY, 0usize); BINS];
        for &p in prims {
            let b = &mut bins[bin_of(p)];
            let (lo, hi) = self.bounds[p as usize];
            b.0 = (b.0.0.min(lo), b.0.1.max(hi));
            b.1 += 1;
        }
        let area = |(lo, hi): (Vec3, Vec3)| {
            let d = (hi - lo).max(Vec3::ZERO);
            d.x * d.y + d.y * d.z + d.z * d.x
        };
        let (mut best_cost, mut best) = (area(self.span(prims)) * prims.len() as f32, None);
        for split in 1..BINS {
            let (l, nl) = bins[..split]
                .iter()
                .fold((EMPTY, 0), |(b, n), (bb, c)| (merge(b, *bb), n + c));
            let (r, nr) = bins[split..]
                .iter()
                .fold((EMPTY, 0), |(b, n), (bb, c)| (merge(b, *bb), n + c));
            if nl == 0 || nr == 0 {
                continue;
            }
            let cost = area(l) * nl as f32 + area(r) * nr as f32;
            if cost < best_cost {
                (best_cost, best) = (cost, Some(split));
            }
        }
        let split = best?;
        let (mut left, mut right) = (0, Vec::with_capacity(order.len() / 2));
        for i in 0..order.len() {
            let p = order[i];
            if bin_of(p) < split {
                order[left] = p;
                left += 1;
            } else {
                right.push(p);
            }
        }
        order[left..].copy_from_slice(&right);
        Some(left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Branches built side by side join into the tree one thread builds, node for node.
    #[test]
    fn a_tree_built_in_parts_is_the_same_tree() {
        let random = |k: u32| (k.wrapping_mul(2_654_435_761) >> 12) as f32 / (1 << 20) as f32;
        let bounds: Vec<_> = (0..9_000u32)
            .map(|i| {
                let at = Vec3::new(random(3 * i), random(3 * i + 1) * 0.1, random(3 * i + 2));
                // Some share a place: a branch no split helps.
                let lo = if i % 9 == 0 {
                    Vec3::splat(0.5)
                } else {
                    at * 90.0
                };
                (lo, lo + Vec3::splat(0.5 + random(i)))
            })
            .collect();
        let whole = Tree::build_by(&bounds, usize::MAX);
        assert!(whole.nodes.len() > 4_000);
        for part in [1, 7, 300, 2_500] {
            let parts = Tree::build_by(&bounds, part);
            assert_eq!(parts.order, whole.order, "parts of {part}");
            assert_eq!(parts.nodes, whole.nodes, "parts of {part}");
        }
        for (i, n) in whole.nodes.iter().enumerate().filter(|(_, n)| n.count == 0) {
            assert!(n.first as usize > i + 1, "node {i}'s right child is later");
        }
    }
}
