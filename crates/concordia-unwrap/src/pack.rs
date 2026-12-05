//! Atlas packing: each chart turned to its minimum-area bounding box, then a skyline pack at the largest scale that fits.

use crate::geom::V2;
use crate::input::UnwrapError;
use crate::skyline::{Placement, Skyline};

/// The atlas the charts are laid out for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PackSettings {
    /// Texels per side.
    pub resolution: u32,
    /// Empty texels around each chart.
    pub padding: u32,
}

/// A chart turned to its minimum-area box, with its lower-left corner at the origin.
#[derive(Debug, Clone)]
struct Oriented {
    points: Vec<V2>,
    width: f64,
    height: f64,
}

/// Moves every chart's UVs (in common 3D units) into `[0, 1]²`, padded and non-overlapping.
pub(crate) fn pack(charts: &mut [Vec<V2>], settings: PackSettings) -> Result<(), UnwrapError> {
    if charts.is_empty() {
        return Ok(());
    }
    let oriented: Vec<Oriented> = charts.iter().map(|c| orient(c)).collect();
    let (scale, placements) = largest_fitting_scale(&oriented, settings).ok_or(UnwrapError::DoesNotFit {
        charts: charts.len(),
        resolution: settings.resolution,
        padding: settings.padding,
    })?;
    let texel = 1.0 / f64::from(settings.resolution);
    let pad = f64::from(settings.padding);
    for ((chart, o), p) in charts.iter_mut().zip(&oriented).zip(&placements) {
        for (uv, &[x, y]) in chart.iter_mut().zip(&o.points) {
            let (lx, ly) = if p.rotated { (o.height - y, x) } else { (x, y) };
            *uv = [
                (f64::from(p.x) + pad + lx * scale) * texel,
                (f64::from(p.y) + pad + ly * scale) * texel,
            ];
        }
    }
    Ok(())
}

/// Rotates a chart to its minimum-area bounding rectangle (rotating calipers over the convex hull).
fn orient(points: &[V2]) -> Oriented {
    let hull = convex_hull(points);
    let mut best = ([1.0, 0.0], f64::INFINITY);
    for i in 0..hull.len() {
        let (a, b) = (hull[i], hull[(i + 1) % hull.len()]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let len = (dx * dx + dy * dy).sqrt();
        if len > 0.0 {
            let dir = [dx / len, dy / len];
            let (lo, hi) = extent(&hull, dir);
            let area = (hi[0] - lo[0]) * (hi[1] - lo[1]);
            if area < best.1 {
                best = (dir, area);
            }
        }
    }
    let dir = best.0;
    let (lo, hi) = extent(points, dir);
    let points = points.iter().map(|&p| { let r = rotate(p, dir); [r[0] - lo[0], r[1] - lo[1]] }).collect();
    Oriented { points, width: hi[0] - lo[0], height: hi[1] - lo[1] }
}

/// `p` in the frame whose x axis is the unit vector `dir`.
fn rotate(p: V2, dir: V2) -> V2 {
    [p[0] * dir[0] + p[1] * dir[1], p[1] * dir[0] - p[0] * dir[1]]
}

/// Bounding box of `points` in the frame of `dir`.
fn extent(points: &[V2], dir: V2) -> (V2, V2) {
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for &p in points {
        let r = rotate(p, dir);
        lo = [lo[0].min(r[0]), lo[1].min(r[1])];
        hi = [hi[0].max(r[0]), hi[1].max(r[1])];
    }
    if points.is_empty() { ([0.0; 2], [0.0; 2]) } else { (lo, hi) }
}

/// Counter-clockwise convex hull (Andrew's monotone chain), without collinear points.
fn convex_hull(points: &[V2]) -> Vec<V2> {
    let mut sorted = points.to_vec();
    sorted.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    sorted.dedup();
    if sorted.len() < 3 {
        return sorted;
    }
    let mut hull: Vec<V2> = Vec::with_capacity(sorted.len() * 2);
    for pass in [&sorted[..], &sorted.iter().rev().copied().collect::<Vec<_>>()[..]] {
        let start = hull.len();
        for &p in pass {
            while hull.len() >= start + 2 && crate::geom::signed_area2(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.0 {
                hull.pop();
            }
            hull.push(p);
        }
        hull.pop();
    }
    hull
}

/// The largest texels-per-unit scale at which every padded chart fits, found by bisection.
fn largest_fitting_scale(charts: &[Oriented], s: PackSettings) -> Option<(f64, Vec<Placement>)> {
    let r = f64::from(s.resolution);
    let box_area: f64 = charts.iter().map(|c| c.width * c.height).sum();
    let longest = charts.iter().map(|c| c.width.max(c.height)).fold(0.0, f64::max);
    let mut hi = (r / box_area.sqrt()).min((r - 2.0 * f64::from(s.padding)) / longest);
    if !hi.is_finite() || hi <= 0.0 {
        hi = 1.0;
    }
    if let Some(p) = try_pack(charts, hi, s) {
        return Some((hi, p));
    }
    let mut lo = hi;
    let mut fit = None;
    for _ in 0..64 {
        lo *= 0.5;
        if let Some(p) = try_pack(charts, lo, s) {
            fit = Some(p);
            break;
        }
    }
    let mut fit = fit?;
    for _ in 0..24 {
        let mid = 0.5 * (lo + hi);
        match try_pack(charts, mid, s) {
            Some(p) => (lo, fit) = (mid, p),
            None => hi = mid,
        }
    }
    Some((lo, fit))
}

/// Packs every chart's padded texel rectangle at `scale`, largest first; `None` if one does not fit.
fn try_pack(charts: &[Oriented], scale: f64, s: PackSettings) -> Option<Vec<Placement>> {
    let size = |c: &Oriented| {
        let texels = |v: f64| ((v * scale).ceil() as u32).max(1) + 2 * s.padding;
        (texels(c.width), texels(c.height))
    };
    let sizes: Vec<(u32, u32)> = charts.iter().map(size).collect();
    let mut order: Vec<usize> = (0..charts.len()).collect();
    order.sort_by_key(|&i| (std::cmp::Reverse(sizes[i].0.max(sizes[i].1)), std::cmp::Reverse(sizes[i].0.min(sizes[i].1)), i));
    let mut sky = Skyline::new(s.resolution, s.resolution);
    let mut placements = vec![Placement { x: 0, y: 0, rotated: false }; charts.len()];
    for i in order {
        placements[i] = sky.insert(sizes[i].0, sizes[i].1)?;
    }
    Some(placements)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SETTINGS: PackSettings = PackSettings { resolution: 256, padding: 2 };

    fn rotated_rect(w: f64, h: f64, angle: f64, at: V2) -> Vec<V2> {
        let (c, s) = (angle.cos(), angle.sin());
        [[0.0, 0.0], [w, 0.0], [w, h], [0.0, h], [w * 0.5, h * 0.5]]
            .map(|[x, y]| [at[0] + x * c - y * s, at[1] + x * s + y * c])
            .to_vec()
    }

    #[test]
    fn min_area_rotation_aligns_a_rotated_rectangle() {
        let o = orient(&rotated_rect(4.0, 1.0, 0.5, [3.0, -2.0]));
        let (w, h) = (o.width.max(o.height), o.width.min(o.height));
        assert!((w - 4.0).abs() < 1e-9 && (h - 1.0).abs() < 1e-9, "{w} x {h}");
        assert!(o.points.iter().all(|p| p[0] >= -1e-9 && p[1] >= -1e-9));
    }

    #[test]
    fn packed_charts_are_padded_apart_inside_the_unit_square() {
        let mut charts: Vec<Vec<V2>> =
            (0..20).map(|k| rotated_rect(1.0 + f64::from(k % 5), 0.5 + f64::from(k % 3), f64::from(k) * 0.3, [f64::from(k), 0.0])).collect();
        pack(&mut charts, SETTINGS).unwrap();
        let texel = 1.0 / 256.0;
        let boxes: Vec<(V2, V2)> = charts.iter().map(|c| extent(c, [1.0, 0.0])).collect();
        for (i, (lo, hi)) in boxes.iter().enumerate() {
            assert!(lo[0] >= 2.0 * texel - 1e-12 && lo[1] >= 2.0 * texel - 1e-12 && hi[0] <= 1.0 && hi[1] <= 1.0);
            for (lo2, hi2) in &boxes[i + 1..] {
                let gap = (lo2[0] - hi[0]).max(lo[0] - hi2[0]).max(lo2[1] - hi[1]).max(lo[1] - hi2[1]);
                assert!(gap >= 4.0 * texel - 1e-12, "charts {i} too close: {gap}");
            }
        }
        // The scale search should use the space: total chart box area over the square.
        let used: f64 = boxes.iter().map(|(lo, hi)| (hi[0] - lo[0]) * (hi[1] - lo[1])).sum();
        assert!(used > 0.5, "used {used}");
    }

    #[test]
    fn too_many_charts_for_the_padding_is_an_error() {
        let mut charts: Vec<Vec<V2>> = (0..5000).map(|k| vec![[f64::from(k), 0.0]]).collect();
        let e = pack(&mut charts, PackSettings { resolution: 64, padding: 2 }).unwrap_err();
        assert!(matches!(e, UnwrapError::DoesNotFit { charts: 5000, .. }));
    }
}
