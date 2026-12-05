//! Overlaps: pairs of triangles whose UV interiors intersect, by exact tests over a uniform grid.

use super::predicates::{Orientation, orient};
use super::{Tri, saturate};

/// The grid's largest side, in cells.
const MAX_GRID: usize = 1024;

/// Counter-clockwise UVs with their bounds (low, high).
type Shape = ([[f32; 2]; 3], [f64; 2], [f64; 2]);

/// A triangle in the grid: counter-clockwise UVs, bounds and its cell range.
#[derive(Debug, Clone, Copy)]
struct Placed {
    uv: [[f32; 2]; 3],
    lo: [f64; 2],
    hi: [f64; 2],
    cells_lo: [usize; 2],
    cells_hi: [usize; 2],
}

/// The axis-aligned grid over every triangle's bounds.
#[derive(Debug, Clone, Copy)]
struct Grid {
    origin: [f64; 2],
    cell: [f64; 2],
    side: usize,
}

impl Grid {
    fn cover(tris: &[Shape]) -> Self {
        let mut lo = [f64::MAX; 2];
        let mut hi = [f64::MIN; 2];
        for (_, l, h) in tris {
            for k in 0..2 {
                lo[k] = lo[k].min(l[k]);
                hi[k] = hi[k].max(h[k]);
            }
        }
        let side = ((tris.len() as f64).sqrt().ceil() as usize).clamp(1, MAX_GRID);
        let cell = [0, 1].map(|k| ((hi[k] - lo[k]) / side as f64).max(f64::MIN_POSITIVE));
        Self {
            origin: lo,
            cell,
            side,
        }
    }

    fn cell_of(&self, p: [f64; 2]) -> [usize; 2] {
        [0, 1].map(|k| {
            (((p[k] - self.origin[k]) / self.cell[k]).floor().max(0.0) as usize).min(self.side - 1)
        })
    }
}

/// Pairs of triangles (collinear-UV ones excluded) whose UV interiors intersect.
pub(super) fn count(tris: &[Tri]) -> u32 {
    let shapes: Vec<_> = tris
        .iter()
        .filter_map(Tri::ccw_uv)
        .map(|uv| {
            let (lo, hi) = bounds(uv);
            (uv, lo, hi)
        })
        .collect();
    if shapes.len() < 2 {
        return 0;
    }
    let grid = Grid::cover(&shapes);
    let placed: Vec<Placed> = shapes
        .iter()
        .map(|&(uv, lo, hi)| Placed {
            uv,
            lo,
            hi,
            cells_lo: grid.cell_of(lo),
            cells_hi: grid.cell_of(hi),
        })
        .collect();
    let buckets = bucket(&placed, grid.side);
    let mut pairs = 0usize;
    for (cell, members) in buckets.iter().enumerate() {
        let here = [cell % grid.side, cell / grid.side];
        for (i, &a) in members.iter().enumerate() {
            for &b in &members[i + 1..] {
                let (ta, tb) = (&placed[a as usize], &placed[b as usize]);
                if owner_cell(ta, tb) == here
                    && boxes_overlap(ta, tb)
                    && interiors_intersect(&ta.uv, &tb.uv)
                {
                    pairs += 1;
                }
            }
        }
    }
    saturate(pairs)
}

/// Triangle ids per cell, each list in ascending order.
fn bucket(placed: &[Placed], side: usize) -> Vec<Vec<u32>> {
    let mut buckets = vec![Vec::new(); side * side];
    for (i, t) in placed.iter().enumerate() {
        for y in t.cells_lo[1]..=t.cells_hi[1] {
            for x in t.cells_lo[0]..=t.cells_hi[0] {
                buckets[y * side + x].push(saturate(i));
            }
        }
    }
    buckets
}

/// The one cell that tests a pair: the low corner of their cell ranges' intersection.
fn owner_cell(a: &Placed, b: &Placed) -> [usize; 2] {
    [0, 1].map(|k| a.cells_lo[k].max(b.cells_lo[k]))
}

fn bounds(uv: [[f32; 2]; 3]) -> ([f64; 2], [f64; 2]) {
    let mut lo = [f64::MAX; 2];
    let mut hi = [f64::MIN; 2];
    for p in uv {
        for k in 0..2 {
            lo[k] = lo[k].min(f64::from(p[k]));
            hi[k] = hi[k].max(f64::from(p[k]));
        }
    }
    (lo, hi)
}

/// Whether the bounds overlap with positive area (touching doesn't count).
fn boxes_overlap(a: &Placed, b: &Placed) -> bool {
    (0..2).all(|k| a.lo[k] < b.hi[k] && b.lo[k] < a.hi[k])
}

/// Whether two counter-clockwise triangles' interiors intersect. Convex polygons with disjoint
/// interiors are separated by the line through one of their edges.
pub(super) fn interiors_intersect(a: &[[f32; 2]; 3], b: &[[f32; 2]; 3]) -> bool {
    !separated_by_an_edge_of(a, b) && !separated_by_an_edge_of(b, a)
}

/// Whether `other` lies entirely on or right of one of `tri`'s edges.
fn separated_by_an_edge_of(tri: &[[f32; 2]; 3], other: &[[f32; 2]; 3]) -> bool {
    (0..3).any(|k| {
        let (p, q) = (tri[k], tri[(k + 1) % 3]);
        other.iter().all(|r| orient(p, q, *r) != Orientation::Ccw)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: [[f32; 2]; 3] = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];

    #[test]
    fn identical_triangles_intersect() {
        assert!(interiors_intersect(&T, &T));
    }

    #[test]
    fn touching_triangles_do_not() {
        let edge = [[1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
        assert!(!interiors_intersect(&T, &edge));
        let corner = [[1.0, 0.0], [2.0, 0.0], [2.0, 1.0]];
        assert!(!interiors_intersect(&T, &corner));
        // Tip to tip along a line through both apexes.
        let left = [[-1.0, -0.5], [0.0, 0.0], [-1.0, 0.5]];
        let right = [[0.0, 0.0], [1.0, -0.3], [1.0, 0.3]];
        assert!(!interiors_intersect(&left, &right));
    }

    #[test]
    fn crossing_and_contained_triangles_do() {
        let star = [[0.2, -0.5], [0.6, 0.9], [-0.2, 0.3]];
        assert!(interiors_intersect(&T, &star));
        let inside = [[0.1, 0.1], [0.2, 0.1], [0.1, 0.2]];
        assert!(interiors_intersect(&T, &inside));
        assert!(interiors_intersect(&inside, &T));
    }
}
