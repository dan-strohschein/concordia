//! Utilisation: the fraction of a `resolution²` texel grid over [0,1]² that charts use, each
//! chart dilated by the padding.

use super::{MetricSettings, Tri};

/// Used texels / all texels. A texel is touched when its square meets a triangle's UV interior;
/// it is used when a touched texel lies within `padding_texels` of it (a square dilation).
pub(super) fn utilisation(tris: &[Tri], settings: &MetricSettings) -> f64 {
    let res = settings.resolution as usize;
    let ccw: Vec<[[f32; 2]; 3]> = tris.iter().filter_map(Tri::ccw_uv).collect();
    let touched = touched(&ccw, res);
    let used = dilate(&touched, res, settings.padding_texels as usize);
    used.iter().filter(|u| **u).count() as f64 / (res * res) as f64
}

/// The texels the UV triangles touch (either winding; collinear ones touch none), row-major over a `res²` grid.
pub(super) fn touched(tris: &[[[f32; 2]; 3]], res: usize) -> Vec<bool> {
    let mut touched = vec![false; res * res];
    for &tri in tris {
        for_each_touched(tri, res, |i| touched[i] = true);
    }
    touched
}

/// Calls `mark(i)` for each texel (row-major index) one UV triangle touches, in either winding.
pub(super) fn for_each_touched(tri: [[f32; 2]; 3], res: usize, mark: impl FnMut(usize)) {
    use super::predicates::{Orientation, orient};
    let [a, b, c] = tri;
    match orient(a, b, c) {
        Orientation::Ccw => rasterise([a, b, c], res, mark),
        Orientation::Cw => rasterise([a, c, b], res, mark),
        Orientation::Collinear => {}
    }
}

/// The texels within `pad` of a set texel (a `(2·pad+1)²` square dilation), row-major over `res²`.
pub(super) fn dilate(set: &[bool], res: usize, pad: usize) -> Vec<bool> {
    let rows = dilate_rows(set, res, pad);
    dilate_columns(&rows, res, pad)
}

/// Marks every texel whose square meets the counter-clockwise triangle's interior.
fn rasterise(uv: [[f32; 2]; 3], res: usize, mut mark: impl FnMut(usize)) {
    let p = uv.map(|q| q.map(|v| f64::from(v) * res as f64));
    let Some((x0, x1)) = texel_span(p.map(|q| q[0]), res) else {
        return;
    };
    let Some((y0, y1)) = texel_span(p.map(|q| q[1]), res) else {
        return;
    };
    for y in y0..=y1 {
        for x in x0..=x1 {
            if square_meets_triangle(&p, x as f64, y as f64) {
                mark(y * res + x);
            }
        }
    }
}

/// The texels `[i, i+1)` whose open span meets `(min, max)` of the values, clipped to the grid.
fn texel_span(v: [f64; 3], res: usize) -> Option<(usize, usize)> {
    let lo = v[0].min(v[1]).min(v[2]);
    let hi = v[0].max(v[1]).max(v[2]);
    if hi <= 0.0 || lo >= res as f64 {
        return None;
    }
    let first = lo.floor().max(0.0) as usize;
    let last = ((hi.ceil() as usize).max(1) - 1).min(res - 1);
    (first <= last).then_some((first, last))
}

/// Whether the unit square at `(x, y)` meets the triangle's interior: no edge has all four
/// corners on or right of it (the bounds were checked by the span).
fn square_meets_triangle(p: &[[f64; 2]; 3], x: f64, y: f64) -> bool {
    let corners = [[x, y], [x + 1.0, y], [x + 1.0, y + 1.0], [x, y + 1.0]];
    (0..3).all(|k| {
        let (a, b) = (p[k], p[(k + 1) % 3]);
        corners
            .iter()
            .any(|c| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]) > 0.0)
    })
}

/// Each row's texels within `pad` of a touched texel, by a sliding window count.
fn dilate_rows(touched: &[bool], res: usize, pad: usize) -> Vec<bool> {
    let mut out = vec![false; touched.len()];
    for (row, dst) in touched.chunks_exact(res).zip(out.chunks_exact_mut(res)) {
        dilate_line(|i| row[i], res, pad, |i| dst[i] = true);
    }
    out
}

/// Columns likewise.
fn dilate_columns(rows: &[bool], res: usize, pad: usize) -> Vec<bool> {
    let mut out = vec![false; rows.len()];
    for x in 0..res {
        dilate_line(|i| rows[i * res + x], res, pad, |i| out[i * res + x] = true);
    }
    out
}

/// Calls `mark(i)` for every `i` with a set texel in `[i - pad, i + pad]`.
fn dilate_line(get: impl Fn(usize) -> bool, len: usize, pad: usize, mut mark: impl FnMut(usize)) {
    let mut prefix = vec![0usize; len + 1];
    for i in 0..len {
        prefix[i + 1] = prefix[i] + usize::from(get(i));
    }
    for i in 0..len {
        let lo = i.saturating_sub(pad);
        let hi = (i + pad + 1).min(len);
        if prefix[hi] > prefix[lo] {
            mark(i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touched_texels_ignore_winding_and_collinear_triangles() {
        // The lower-left half of a 4² grid, wound both ways, plus a collinear triangle that touches nothing.
        let ccw = [[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
        let cw = [[0.0, 0.0], [0.0, 1.0], [1.0, 0.0]];
        let flat = [[0.9, 0.9], [0.95, 0.95], [1.0, 1.0]];
        let a = touched(&[ccw], 4);
        assert_eq!(a, touched(&[cw, flat], 4));
        // Texel (x, y) is touched when x + y < 4: its square then meets the open half.
        let want: Vec<bool> = (0..16).map(|i| i % 4 + i / 4 < 4).collect();
        assert_eq!(a, want);
    }
}
