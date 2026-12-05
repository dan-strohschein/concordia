//! Chart rasterisation for the occupancy-grid packer: the texels a chart touches, dilated by the padding, as row runs.

use crate::geom::V2;

/// Texels of slack around every triangle edge, so the `f32` rounding of the final UVs never leaves the mask.
pub(crate) const SLACK: f64 = 1.0 / 256.0;

/// A chart rasterised to texels and dilated by the padding: each row's runs of set texels.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Mask {
    /// Columns the mask spans.
    pub width: u32,
    /// Per row (bottom first), the set texels as ascending half-open runs `[start, end)`, apart (touching runs are joined).
    pub rows: Vec<Vec<(u32, u32)>>,
    /// The chart's origin in the mask, in texels.
    pub origin: V2,
    /// A largest all-set rectangle inside the mask (a fit lower bound: the grid needs that much free space).
    pub core: Rect,
}

/// A rectangle of texels: lower-left corner and size.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Rect {
    /// Left column.
    pub x: u32,
    /// Bottom row.
    pub y: u32,
    /// Columns.
    pub width: u32,
    /// Rows.
    pub height: u32,
}

impl Mask {
    /// A mask from its rows' runs, finding its core rectangle.
    pub(crate) fn new(width: u32, rows: Vec<Vec<(u32, u32)>>, origin: V2) -> Self {
        debug_assert!(rows.iter().flatten().all(|&(a, b)| a < b && b <= width));
        let core = largest_rectangle(width, &rows);
        Self {
            width,
            rows,
            origin,
            core,
        }
    }

    /// The mask turned 90° counter-clockwise; `size` is the chart's extent in texels before the turn.
    ///
    /// Texel `(x, y)` goes to `(height - 1 - y, x)`, so the chart turned by [`crate::pack`]'s quarter turn keeps its
    /// texels covered.
    pub(crate) fn quarter_turn(&self, size: V2) -> Self {
        let h = self.height();
        let mut rows: Vec<Vec<(u32, u32)>> = vec![Vec::new(); self.width as usize];
        for (y, runs) in self.rows.iter().enumerate().rev() {
            let column = h - 1 - y as u32;
            for &(a, b) in runs {
                for row in &mut rows[a as usize..b as usize] {
                    match row.last_mut() {
                        Some(last) if last.1 == column => last.1 += 1,
                        _ => row.push((column, column + 1)),
                    }
                }
            }
        }
        let c = self.core;
        Self {
            width: h,
            rows,
            origin: [f64::from(h) - self.origin[1] - size[1], self.origin[0]],
            core: Rect {
                x: h - c.y - c.height,
                y: c.x,
                width: c.height,
                height: c.width,
            },
        }
    }

    /// Rows the mask spans.
    pub(crate) fn height(&self) -> u32 {
        self.rows.len() as u32
    }

    /// Set texels.
    #[cfg(test)]
    pub(crate) fn area(&self) -> u64 {
        self.rows
            .iter()
            .flatten()
            .map(|&(a, b)| u64::from(b - a))
            .sum()
    }
}

/// Rasterises triangles over `points` (chart units, non-negative) at `scale` texels per unit, dilated by `pad`.
///
/// A texel is set when the closed triangle, widened by [`SLACK`], meets it (a superset of the utilisation metric's
/// touched texels); with no triangles, each point's texel is set.
pub(crate) fn chart_mask(points: &[V2], triangles: &[[u32; 3]], scale: f64, pad: u32) -> Mask {
    let extent = points.iter().fold([0.0f64; 2], |m, p| {
        [m[0].max(p[0] * scale), m[1].max(p[1] * scale)]
    });
    let offset = extent.map(|e| f64::from(pad + 1) + centring(e));
    let to_texels = |p: V2| [offset[0] + p[0] * scale, offset[1] + p[1] * scale];
    let rows = extent[1].ceil() as usize + 2 * (pad as usize + 2);
    let mut raw: Vec<Vec<(u32, u32)>> = vec![Vec::new(); rows];
    for t in triangles {
        cover_triangle(&t.map(|v| to_texels(points[v as usize])), &mut raw);
    }
    if triangles.is_empty() {
        for &p in points {
            let q = to_texels(p);
            raw[q[1] as usize].push((q[0] as u32, q[0] as u32 + 1));
        }
    }
    let merged: Vec<Vec<(u32, u32)>> = raw.into_iter().map(merge_runs).collect();
    trim(dilate(&merged, pad), offset)
}

/// Where a span of `length` texels starts in the fewest whole texels that hold it with [`SLACK`] at both ends.
pub(crate) fn centring(length: f64) -> f64 {
    0.5 * (texels_for(length) - length)
}

/// The whole texels a span of `length` texels needs with [`SLACK`] at both ends.
pub(crate) fn texels_for(length: f64) -> f64 {
    (length + 2.0 * SLACK).ceil()
}

/// Adds the texel runs a triangle (texel coordinates, all ≥ 1) touches in each row it spans.
fn cover_triangle(tri: &[V2; 3], rows: &mut [Vec<(u32, u32)>]) {
    let lo_y = tri.iter().map(|p| p[1]).fold(f64::INFINITY, f64::min);
    let hi_y = tri.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max);
    let first = (lo_y - SLACK).floor() as usize;
    let last = ((hi_y + SLACK).floor() as usize).min(rows.len() - 1);
    for (r, row) in rows.iter_mut().enumerate().take(last + 1).skip(first) {
        let strip = (r as f64 - SLACK, r as f64 + 1.0 + SLACK);
        if let Some((lo, hi)) = strip_range(tri, strip) {
            row.push(((lo - SLACK).floor() as u32, (hi + SLACK).floor() as u32 + 1));
        }
    }
}

/// The x-range of the triangle clipped to the strip `y0 ≤ y ≤ y1`.
fn strip_range(tri: &[V2; 3], (y0, y1): (f64, f64)) -> Option<(f64, f64)> {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    let mut take = |x: f64| {
        lo = lo.min(x);
        hi = hi.max(x);
    };
    for k in 0..3 {
        let (a, b) = (tri[k], tri[(k + 1) % 3]);
        if a[1] >= y0 && a[1] <= y1 {
            take(a[0]);
        }
        for y in [y0, y1] {
            if (a[1] - y) * (b[1] - y) < 0.0 {
                take(a[0] + (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]));
            }
        }
    }
    (lo <= hi).then_some((lo, hi))
}

/// Sorts runs and joins those that overlap or touch.
fn merge_runs(mut runs: Vec<(u32, u32)>) -> Vec<(u32, u32)> {
    runs.sort_unstable();
    let mut out: Vec<(u32, u32)> = Vec::with_capacity(runs.len());
    for (a, b) in runs {
        match out.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => out.push((a, b)),
        }
    }
    out
}

/// Square dilation by `pad`: runs widened by `pad`, then each row the union of the rows within `pad`.
fn dilate(rows: &[Vec<(u32, u32)>], pad: u32) -> Vec<Vec<(u32, u32)>> {
    let wide: Vec<Vec<(u32, u32)>> = rows
        .iter()
        .map(|r| merge_runs(r.iter().map(|&(a, b)| (a - pad, b + pad)).collect()))
        .collect();
    let p = pad as usize;
    (0..wide.len())
        .map(|r| {
            let near = r.saturating_sub(p)..=(r + p).min(wide.len() - 1);
            merge_runs(wide[near].iter().flatten().copied().collect())
        })
        .collect()
}

/// Cuts the empty border off a mask whose chart origin was at `offset`.
fn trim(rows: Vec<Vec<(u32, u32)>>, offset: V2) -> Mask {
    let first = rows.iter().position(|r| !r.is_empty()).unwrap_or(0);
    let last = rows.iter().rposition(|r| !r.is_empty()).unwrap_or(0);
    let left = rows.iter().flatten().map(|r| r.0).min().unwrap_or(0);
    let right = rows.iter().flatten().map(|r| r.1).max().unwrap_or(0);
    let rows = rows[first..=last]
        .iter()
        .map(|r| r.iter().map(|&(a, b)| (a - left, b - left)).collect())
        .collect();
    Mask::new(
        right - left,
        rows,
        [offset[0] - f64::from(left), offset[1] - first as f64],
    )
}

/// The largest-area all-set rectangle of a mask (lowest, then leftmost, on ties), by the histogram-and-stack method.
fn largest_rectangle(width: u32, rows: &[Vec<(u32, u32)>]) -> Rect {
    let mut heights = vec![0u32; width as usize];
    let mut best = Rect {
        x: 0,
        y: 0,
        width: 0,
        height: 0,
    };
    let mut set = vec![false; width as usize];
    for (top, runs) in rows.iter().enumerate() {
        set.fill(false);
        for &(a, b) in runs {
            set[a as usize..b as usize].fill(true);
        }
        for (h, &on) in heights.iter_mut().zip(&set) {
            *h = if on { *h + 1 } else { 0 };
        }
        let mut stack: Vec<usize> = Vec::new();
        for x in 0..=heights.len() {
            let h = heights.get(x).copied().unwrap_or(0);
            while let Some(&i) = stack.last()
                && heights[i] >= h
            {
                stack.pop();
                let left = stack.last().map_or(0, |&l| l + 1);
                let r = Rect {
                    x: left as u32,
                    y: top as u32 + 1 - heights[i],
                    width: (x - left) as u32,
                    height: heights[i],
                };
                let area = |r: &Rect| u64::from(r.width) * u64::from(r.height);
                if area(&r) > area(&best) {
                    best = r;
                }
            }
            stack.push(x);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_triangle_mask_follows_its_outline() {
        // Right triangle with legs 7.5 at scale 1, no padding, centred in 8 texels: row r covers columns [0, 8 - r).
        let m = chart_mask(&[[0.0, 0.0], [7.5, 0.0], [0.0, 7.5]], &[[0, 1, 2]], 1.0, 0);
        assert_eq!((m.width, m.height()), (8, 8));
        assert_eq!(m.origin, [0.25, 0.25]);
        assert_eq!(m.rows[0], vec![(0, 8)]);
        assert_eq!(m.rows[7], vec![(0, 2)]);
    }

    #[test]
    fn a_chart_on_whole_texels_is_centred_with_slack() {
        // A 4 × 4 square needs 5 texels once it keeps the slack from the texel edges.
        let m = chart_mask(
            &[[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]],
            &[[0, 1, 2], [0, 2, 3]],
            1.0,
            0,
        );
        assert_eq!((m.width, m.height()), (5, 5));
        assert_eq!(m.origin, [0.5, 0.5]);
    }

    #[test]
    fn padding_dilates_the_mask() {
        let m = chart_mask(
            &[[0.0, 0.0], [3.5, 0.0], [3.5, 3.5], [0.0, 3.5]],
            &[[0, 1, 2], [0, 2, 3]],
            1.0,
            2,
        );
        assert_eq!((m.width, m.height()), (8, 8));
        assert_eq!(m.origin, [2.25, 2.25]);
        assert!(m.rows.iter().all(|r| *r == vec![(0, 8)]));
    }

    #[test]
    fn a_ring_mask_keeps_its_hole() {
        // A 12 × 12 square ring with a 6 × 6 hole, centred in 13 texels: 5 texels of hole, 3 after the padding.
        let p = [
            [0.0, 0.0],
            [12.0, 0.0],
            [12.0, 12.0],
            [0.0, 12.0],
            [3.0, 3.0],
            [9.0, 3.0],
            [9.0, 9.0],
            [3.0, 9.0],
        ];
        let mut tris = Vec::new();
        for k in 0..4u32 {
            let n = (k + 1) % 4;
            tris.extend([[k, n, 4 + n], [k, 4 + n, 4 + k]]);
        }
        let m = chart_mask(&p, &tris, 1.0, 1);
        assert_eq!((m.width, m.height()), (15, 15));
        assert_eq!(m.rows[7], vec![(0, 6), (9, 15)]);
        assert_eq!(m.area(), 15 * 15 - 3 * 3);
    }

    #[test]
    fn the_core_is_the_largest_set_rectangle() {
        // An L: a 6 × 2 foot under a leg 2 wide and 7 tall (14 texels against the foot's 12).
        let mut rows = vec![vec![(0, 6)]; 2];
        rows.extend(vec![vec![(0, 2)]; 5]);
        let m = Mask::new(6, rows, [0.0, 0.0]);
        assert_eq!(
            m.core,
            Rect {
                x: 0,
                y: 0,
                width: 2,
                height: 7
            }
        );
        let ring = chart_mask(
            &[
                [0.0, 0.0],
                [12.0, 0.0],
                [12.0, 12.0],
                [0.0, 12.0],
                [3.0, 3.0],
                [9.0, 3.0],
                [9.0, 9.0],
                [3.0, 9.0],
            ],
            &[
                [0, 1, 5],
                [0, 5, 4],
                [1, 2, 6],
                [1, 6, 5],
                [2, 3, 7],
                [2, 7, 6],
                [3, 0, 4],
                [3, 4, 7],
            ],
            1.0,
            1,
        );
        assert_eq!((ring.core.width, ring.core.height), (15, 6));
    }

    #[test]
    fn a_quarter_turn_covers_the_turned_chart() {
        // A right triangle, legs 5 along x and 2.5 along y, turned: its mask must cover the turned triangle's texels.
        let points = [[0.0, 0.0], [5.0, 0.0], [0.0, 2.5]];
        let m = chart_mask(&points, &[[0, 1, 2]], 1.0, 1);
        let t = m.quarter_turn([5.0, 2.5]);
        assert_eq!((t.width, t.height()), (m.height(), m.width));
        let turned: Vec<V2> = points.iter().map(|p| [2.5 - p[1], p[0]]).collect();
        let direct = chart_mask(&turned, &[[0, 1, 2]], 1.0, 1);
        assert_eq!(t.origin, direct.origin);
        assert_eq!(t.rows, direct.rows);
        assert_eq!(t.area(), m.area());
        assert_eq!(t.core.width * t.core.height, m.core.width * m.core.height);
    }

    #[test]
    fn a_zero_width_chart_still_covers_a_column() {
        let m = chart_mask(&[[0.0, 0.0], [0.0, 1.0], [0.0, 2.0]], &[[0, 1, 2]], 4.0, 0);
        assert_eq!(m.width, 1);
        assert!(m.rows.iter().all(|r| *r == vec![(0, 1)]), "{m:?}");
    }

    #[test]
    fn a_zero_height_chart_still_covers_a_row() {
        let m = chart_mask(&[[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]], &[[0, 1, 2]], 4.0, 0);
        assert_eq!(m.height(), 1);
        assert_eq!(m.rows[0], vec![(0, m.width)]);
        assert!(m.width >= 8, "{m:?}");
    }

    #[test]
    fn a_chart_without_triangles_is_masked_at_its_points() {
        let m = chart_mask(&[[0.5, 0.5], [3.5, 1.5]], &[], 1.0, 0);
        assert_eq!(m.rows, vec![vec![(0, 1)], vec![(3, 4)]]);
    }

    /// Whether every texel of the mask's core rectangle is set.
    fn core_is_set(m: &Mask) -> bool {
        let c = m.core;
        (c.y..c.y + c.height).all(|y| {
            m.rows
                .get(y as usize)
                .is_some_and(|runs| runs.iter().any(|&(a, b)| a <= c.x && c.x + c.width <= b))
        })
    }

    #[test]
    fn a_quarter_turn_moves_the_core_with_the_texels() {
        // An L: a 6 × 2 foot under a 2 × 7 leg at the left; the core is the leg, {0, 0, 2, 7}.
        let mut rows = vec![vec![(0, 6)]; 2];
        rows.extend(vec![vec![(0, 2)]; 5]);
        let m = Mask::new(6, rows, [0.0, 0.0]);
        // Turned 90° counter-clockwise (height 7): the leg lies along the bottom, at the right end.
        let t = m.quarter_turn([6.0, 7.0]);
        assert_eq!(
            t.core,
            Rect {
                x: 0,
                y: 0,
                width: 7,
                height: 2
            }
        );
        assert!(core_is_set(&t), "{t:?}");
        // Turned again (180° in all): the leg stands at the right, its top row at the top.
        let u = t.quarter_turn([7.0, 6.0]);
        assert_eq!(
            u.core,
            Rect {
                x: 4,
                y: 0,
                width: 2,
                height: 7
            }
        );
        assert!(core_is_set(&u), "{u:?}");
        let v = u.quarter_turn([6.0, 7.0]);
        assert!(core_is_set(&v), "{v:?}");
        assert_eq!((v.core.x, v.core.y), (0, 4));
    }

    #[test]
    fn of_two_equal_cores_the_lower_wins() {
        // Two 2 × 2 blocks: one at the bottom left, one higher up at the right; the first found (lowest) is kept.
        let rows = vec![
            vec![(0, 2)],
            vec![(0, 2)],
            vec![],
            vec![(4, 6)],
            vec![(4, 6)],
        ];
        let m = Mask::new(6, rows, [0.0, 0.0]);
        assert_eq!(
            m.core,
            Rect {
                x: 0,
                y: 0,
                width: 2,
                height: 2
            }
        );
    }

    #[test]
    fn a_triangle_just_above_a_texel_row_also_covers_that_row() {
        // Two separate triangles; the upper one's flat bottom lands 0.001 texel above row 4 (texel y 4.001), so the
        // slack must set row 3 under it too: the f32 rounding of the final UVs may move that edge below 4.
        let points = [
            [0.0, 0.0],
            [1.0, 0.0],
            [0.0, 1.0],
            [3.0, 2.751],
            [4.0, 2.751],
            [3.5, 5.5],
        ];
        let m = chart_mask(&points, &[[0, 1, 2], [3, 4, 5]], 1.0, 0);
        // Extent 4 × 5.5: origin (1.5, 1.25); the lower triangle starts at row 1, so mask row 2 is texel row 3.
        assert_eq!(m.origin, [0.5, 0.25]);
        assert_eq!(m.rows[2], vec![(3, 5)]);
    }

    #[test]
    fn a_triangle_just_below_a_texel_row_also_covers_that_row() {
        // Two separate triangles; the lower one's apex lands 0.001 texel below row 4 (texel y 3.999), so the slack
        // must set row 4 at its tip too: the f32 rounding of the final UVs may move that apex past 4.
        let points = [
            [0.0, 0.0],
            [1.0, 0.0],
            [0.5, 2.749],
            [3.0, 4.0],
            [4.0, 4.0],
            [3.5, 5.5],
        ];
        let m = chart_mask(&points, &[[0, 1, 2], [3, 4, 5]], 1.0, 0);
        // Origin (1.5, 1.25): the apex is at texel (2.0, 3.999); mask row 3 is texel row 4 (the upper triangle starts
        // at 5.25), mask column 0 texel 1.
        assert_eq!(m.origin, [0.5, 0.25]);
        assert_eq!(m.rows[3], vec![(0, 2)]);
    }

    #[test]
    fn a_triangle_just_right_of_a_texel_column_also_covers_that_column() {
        // Two triangles side by side; the right one's left edge lands 0.001 texel right of column 4 (texel x 4.001),
        // so the slack must set column 3 beside it, joining the left triangle's run into one.
        let points = [
            [0.0, 0.0],
            [1.0, 0.0],
            [0.0, 1.0],
            [2.751, 0.0],
            [5.5, 0.5],
            [2.751, 1.0],
        ];
        let m = chart_mask(&points, &[[0, 1, 2], [3, 4, 5]], 1.0, 0);
        // Origin (1.25, 1.5): the left triangle covers texels 1–2, the right one 3–6 with the slack: one run.
        assert_eq!(m.origin, [0.25, 0.5]);
        assert_eq!(m.rows[0], vec![(0, 6)]);
    }

    #[test]
    fn a_point_chart_sets_its_texel() {
        let m = chart_mask(&[[0.0, 0.0]], &[], 1.0, 1);
        assert_eq!((m.width, m.height()), (3, 3));
    }
}
