//! Rasterised-outline packing: each chart's padded per-column extent is dropped onto a column height map.

use crate::geom::V2;

/// A chart rasterised to texel columns: each column's covered rows `[low, high)`, or empty.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Mask {
    /// Columns, each `Some((low, high))` or `None` when empty.
    pub columns: Vec<Option<(u32, u32)>>,
    /// Rows the mask spans.
    pub height: u32,
}

/// Rasterises triangles over `points` (chart units, lower-left at the origin) at `scale` texels per unit, dilated by `pad`.
pub(crate) fn chart_mask(
    points: &[V2],
    triangles: &[[u32; 3]],
    scale: f64,
    pad: u32,
    size: [f64; 2],
) -> Mask {
    let width = (size[0] * scale).ceil().max(1.0) as u32 + 2 * pad;
    let height = (size[1] * scale).ceil().max(1.0) as u32 + 2 * pad;
    let mut raw: Vec<Option<(f64, f64)>> = vec![None; width as usize];
    let offset = f64::from(pad);
    for t in triangles {
        let tri = t.map(|v| {
            let p = points[v as usize];
            [offset + p[0] * scale, offset + p[1] * scale]
        });
        cover_triangle(&tri, &mut raw);
    }
    if triangles.is_empty() {
        for p in points {
            let q = [offset + p[0] * scale, offset + p[1] * scale];
            let c = (q[0].floor().max(0.0) as usize).min(raw.len() - 1);
            raw[c] = Some(union(raw[c], (q[1], q[1])));
        }
    }
    let snapped: Vec<Option<(u32, u32)>> = raw
        .iter()
        .map(|r| {
            r.map(|(lo, hi)| {
                (
                    lo.floor().max(0.0) as u32,
                    (hi.floor() as u32 + 1).min(height),
                )
            })
        })
        .collect();
    Mask {
        columns: dilate(&snapped, pad, height),
        height,
    }
}

/// The union of two closed ranges.
fn union(a: Option<(f64, f64)>, b: (f64, f64)) -> (f64, f64) {
    a.map_or(b, |a| (a.0.min(b.0), a.1.max(b.1)))
}

/// Widens each column's row range over the triangle's span in that column.
fn cover_triangle(tri: &[V2; 3], raw: &mut [Option<(f64, f64)>]) {
    let lo_x = tri.iter().map(|p| p[0]).fold(f64::INFINITY, f64::min);
    let hi_x = tri.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
    let first = (lo_x.floor().max(0.0) as usize).min(raw.len() - 1);
    let last = (hi_x.floor().max(0.0) as usize).min(raw.len() - 1);
    for (c, column) in raw.iter_mut().enumerate().take(last + 1).skip(first) {
        if let Some(range) = strip_range(tri, c as f64, c as f64 + 1.0) {
            *column = Some(union(*column, range));
        }
    }
}

/// The y-range of the triangle clipped to the strip `x0 ≤ x ≤ x1`.
fn strip_range(tri: &[V2; 3], x0: f64, x1: f64) -> Option<(f64, f64)> {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let mut take = |y: f64| {
        lo = lo.min(y);
        hi = hi.max(y);
    };
    for k in 0..3 {
        let (a, b) = (tri[k], tri[(k + 1) % 3]);
        if a[0] >= x0 && a[0] <= x1 {
            take(a[1]);
        }
        for x in [x0, x1] {
            if (a[0] - x) * (b[0] - x) < 0.0 {
                take(a[1] + (b[1] - a[1]) * (x - a[0]) / (b[0] - a[0]));
            }
        }
    }
    (lo <= hi).then_some((lo, hi))
}

/// Square dilation of the column ranges by `pad`, clipped to `[0, height)`.
fn dilate(columns: &[Option<(u32, u32)>], pad: u32, height: u32) -> Vec<Option<(u32, u32)>> {
    let pad = pad as usize;
    (0..columns.len())
        .map(|c| {
            let from = c.saturating_sub(pad);
            let to = (c + pad).min(columns.len() - 1);
            columns[from..=to]
                .iter()
                .flatten()
                .fold(None, |acc: Option<(u32, u32)>, &(lo, hi)| {
                    let (lo, hi) = (lo.saturating_sub(pad as u32), (hi + pad as u32).min(height));
                    Some(acc.map_or((lo, hi), |a| (a.0.min(lo), a.1.max(hi))))
                })
        })
        .collect()
}

/// A square atlas filled from the bottom, one height per column.
#[derive(Debug, Clone)]
pub(crate) struct HeightMap {
    heights: Vec<u32>,
    size: u32,
}

impl HeightMap {
    /// An empty `size × size` atlas.
    pub(crate) fn new(size: u32) -> Self {
        Self {
            heights: vec![0; size as usize],
            size,
        }
    }

    /// The least wasteful, then lowest-topped, then leftmost drop of `mask`: `(x, y, top, waste)`.
    pub(crate) fn best_drop(&self, mask: &Mask) -> Option<(u32, u32, u32, u64)> {
        let w = mask.columns.len();
        if w > self.size as usize {
            return None;
        }
        let top_offset = mask
            .columns
            .iter()
            .flatten()
            .map(|r| r.1)
            .max()
            .unwrap_or(0);
        let mut best: Option<(u32, u64, u32, u32)> = None; // (top, waste, x, y)
        for x in 0..=(self.size as usize - w) {
            let mut y = 0u32;
            for (c, col) in mask.columns.iter().enumerate() {
                if let Some((lo, _)) = col {
                    y = y.max(self.heights[x + c].saturating_sub(*lo));
                }
            }
            let top = y + top_offset;
            if top > self.size {
                continue;
            }
            let waste: u64 = mask
                .columns
                .iter()
                .enumerate()
                .filter_map(|(c, col)| {
                    col.map(|(lo, _)| u64::from(y + lo - self.heights[x + c].min(y + lo)))
                })
                .sum();
            let key = (top, waste, x as u32, y);
            if best.is_none_or(|b| (key.1, key.0) < (b.1, b.0)) {
                best = Some(key);
            }
        }
        best.map(|(top, waste, x, y)| (x, y, top, waste))
    }

    /// Raises the columns under a mask dropped at `(x, y)`.
    pub(crate) fn commit(&mut self, mask: &Mask, x: u32, y: u32) {
        for (c, col) in mask.columns.iter().enumerate() {
            if let Some((_, hi)) = col {
                let h = &mut self.heights[x as usize + c];
                *h = (*h).max(y + hi);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_triangle_mask_follows_its_outline() {
        // Right triangle with legs 8 at scale 1, no padding: column c covers rows [0, 8 - c).
        let m = chart_mask(
            &[[0.0, 0.0], [8.0, 0.0], [0.0, 8.0]],
            &[[0, 1, 2]],
            1.0,
            0,
            [8.0, 8.0],
        );
        assert_eq!(m.columns.len(), 8);
        assert_eq!(m.columns[0], Some((0, 8)));
        assert_eq!(m.columns[7], Some((0, 2)));
    }

    #[test]
    fn padding_dilates_the_mask() {
        let m = chart_mask(
            &[[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]],
            &[[0, 1, 2], [0, 2, 3]],
            1.0,
            2,
            [4.0, 4.0],
        );
        assert_eq!(m.columns.len(), 8);
        assert!(m.columns.iter().all(|c| *c == Some((0, 8))));
    }

    #[test]
    fn two_triangles_interlock() {
        // Two right triangles: the second, turned over, drops into the first's empty corner.
        let lower = chart_mask(
            &[[0.0, 0.0], [8.0, 0.0], [0.0, 8.0]],
            &[[0, 1, 2]],
            4.0,
            0,
            [8.0, 8.0],
        );
        let upper = chart_mask(
            &[[8.0, 0.0], [8.0, 8.0], [0.0, 8.0]],
            &[[0, 1, 2]],
            4.0,
            0,
            [8.0, 8.0],
        );
        let mut map = HeightMap::new(40);
        let (x, y, _, _) = map.best_drop(&lower).unwrap();
        map.commit(&lower, x, y);
        let (x, y, top, _) = map.best_drop(&upper).unwrap();
        // Stacked boxes would top out at 64; interlocked, only the conservative diagonal costs a few rows.
        assert!(x <= 2 && y <= 2 && top <= 34, "{x} {y} {top}");
    }

    #[test]
    fn a_mask_wider_than_the_atlas_does_not_drop() {
        let mask = Mask {
            columns: vec![Some((0, 1)); 9],
            height: 1,
        };
        assert_eq!(HeightMap::new(8).best_drop(&mask), None);
        let fits = Mask {
            columns: vec![Some((0, 1)); 8],
            height: 1,
        };
        assert_eq!(HeightMap::new(8).best_drop(&fits), Some((0, 0, 1, 0)));
    }

    #[test]
    fn a_zero_width_chart_still_covers_a_column() {
        let m = chart_mask(
            &[[0.0, 0.0], [0.0, 1.0], [0.0, 2.0]],
            &[[0, 1, 2]],
            4.0,
            0,
            [0.0, 2.0],
        );
        assert_eq!(m.columns.len(), 1);
        assert!(m.columns[0].is_some_and(|(lo, hi)| lo < hi), "{m:?}");
    }

    #[test]
    fn a_zero_height_chart_still_covers_a_row() {
        let m = chart_mask(
            &[[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]],
            &[[0, 1, 2]],
            4.0,
            0,
            [2.0, 0.0],
        );
        assert!(m.height >= 1);
        assert!(
            m.columns.iter().flatten().all(|&(lo, hi)| lo < hi)
                && m.columns.iter().any(Option::is_some),
            "{m:?}"
        );
    }

    #[test]
    fn a_chart_without_triangles_is_masked_at_its_points() {
        let m = chart_mask(&[[0.5, 0.5], [3.5, 1.5]], &[], 1.0, 0, [4.0, 2.0]);
        assert_eq!(m.columns[0], Some((0, 1)));
        assert_eq!(m.columns[3], Some((1, 2)));
        assert_eq!(m.columns[1], None);
    }
}
