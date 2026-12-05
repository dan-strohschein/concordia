//! Atlas packing: each chart turned to its minimum-area box, packed as padded rectangles on a skyline, then as
//! rasterised outlines on an occupancy grid (charts may land in each other's holes) at the largest scale that fits.

use concordia_core::jobs::JobSystem;

use crate::bisect::bisect;
use crate::geom::{V2, convex_hull, signed_area2};
use crate::input::UnwrapError;
use crate::occupancy::Occupancy;
use crate::outline::{Mask, centring, chart_mask, texels_for};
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
///
/// Packs padded bounding rectangles first, then tries the rasterised outlines on the grid above that scale and
/// keeps the grid's layout when it fits at a larger one.
pub(crate) fn pack(
    charts: &mut [Vec<V2>],
    triangles: &[&[[u32; 3]]],
    settings: PackSettings,
    jobs: &JobSystem,
) -> Result<(), UnwrapError> {
    debug_assert_eq!(charts.len(), triangles.len());
    if charts.is_empty() {
        return Ok(());
    }
    let oriented: Vec<Oriented> = charts.iter().map(|c| orient(c)).collect();
    let (scale, placements) =
        largest_fitting_scale(&oriented, settings, jobs).ok_or(UnwrapError::DoesNotFit {
            charts: charts.len(),
            resolution: settings.resolution,
            padding: settings.padding,
        })?;
    let texel = 1.0 / f64::from(settings.resolution);
    if let Some((grid_scale, spots)) =
        largest_grid_scale(&oriented, triangles, scale, settings, jobs)
    {
        for ((chart, o), d) in charts.iter_mut().zip(&oriented).zip(&spots) {
            for (uv, &p) in chart.iter_mut().zip(&o.points) {
                let [lx, ly] = turn(p, [o.width, o.height], d.turn);
                *uv = [
                    (f64::from(d.x) + d.origin[0] + lx * grid_scale) * texel,
                    (f64::from(d.y) + d.origin[1] + ly * grid_scale) * texel,
                ];
            }
        }
        return Ok(());
    }
    let pad = f64::from(settings.padding);
    for ((chart, o), p) in charts.iter_mut().zip(&oriented).zip(&placements) {
        let size = if p.rotated {
            [o.height, o.width]
        } else {
            [o.width, o.height]
        };
        let start = size.map(|v| pad + centring(v * scale));
        for (uv, &[x, y]) in chart.iter_mut().zip(&o.points) {
            let (lx, ly) = if p.rotated { (o.height - y, x) } else { (x, y) };
            *uv = [
                (f64::from(p.x) + start[0] + lx * scale) * texel,
                (f64::from(p.y) + start[1] + ly * scale) * texel,
            ];
        }
    }
    Ok(())
}

/// Where a chart's mask went: its lower-left texel, its quarter turns and the chart's origin inside the mask.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Spot {
    x: u32,
    y: u32,
    turn: u8,
    origin: V2,
}

/// `p` in a `size` box turned `quarters` × 90° counter-clockwise, lower-left kept at the origin.
fn turn(p: V2, size: V2, quarters: u8) -> V2 {
    match quarters % 4 {
        0 => p,
        1 => [size[1] - p[1], p[0]],
        2 => [size[0] - p[0], size[1] - p[1]],
        _ => [p[1], size[0] - p[0]],
    }
}

/// Bisection steps of the grid's scale search.
const GRID_STEPS: u32 = 8;

/// The largest scale above `floor` at which the outlines pack on the grid, by a fixed number of bisection steps;
/// `None` if they never beat the rectangles.
fn largest_grid_scale(
    charts: &[Oriented],
    triangles: &[&[[u32; 3]]],
    floor: f64,
    s: PackSettings,
    jobs: &JobSystem,
) -> Option<(f64, Vec<Spot>)> {
    let areas: Vec<f64> = charts
        .iter()
        .zip(triangles)
        .map(|(c, ts)| chart_area(&c.points, ts))
        .collect();
    let hi = f64::from(s.resolution) / areas.iter().sum::<f64>().sqrt();
    if !(hi.is_finite() && hi > floor) {
        return None;
    }
    let order = largest_first(charts, &areas);
    bisect(floor, hi, GRID_STEPS, jobs, |mid| {
        try_grid(charts, triangles, &order, mid, s)
    })
}

/// A chart's UV area.
fn chart_area(points: &[V2], triangles: &[[u32; 3]]) -> f64 {
    triangles
        .iter()
        .map(|t| {
            0.5 * signed_area2(
                points[t[0] as usize],
                points[t[1] as usize],
                points[t[2] as usize],
            )
            .abs()
        })
        .sum()
}

/// Chart indices by area, then longest side, largest first; ties by index.
fn largest_first(charts: &[Oriented], areas: &[f64]) -> Vec<usize> {
    let side = |c: &Oriented| c.width.max(c.height);
    let mut order: Vec<usize> = (0..charts.len()).collect();
    order.sort_by(|&a, &b| {
        areas[b]
            .total_cmp(&areas[a])
            .then(side(&charts[b]).total_cmp(&side(&charts[a])))
            .then(a.cmp(&b))
    });
    order
}

/// Places every chart's mask on an empty grid (in `order`, the lowest-topped of four turns); `None` if one does not fit.
fn try_grid(
    charts: &[Oriented],
    triangles: &[&[[u32; 3]]],
    order: &[usize],
    scale: f64,
    s: PackSettings,
) -> Option<Vec<Spot>> {
    let longest = charts
        .iter()
        .map(|c| c.width.max(c.height))
        .fold(0.0, f64::max);
    if longest * scale > f64::from(s.resolution) {
        return None; // A chart wider than the atlas: refused before its mask is rasterised.
    }
    let mut grid = Occupancy::new(s.resolution);
    let mut spots = vec![
        Spot {
            x: 0,
            y: 0,
            turn: 0,
            origin: [0.0; 2],
        };
        charts.len()
    ];
    for &i in order {
        spots[i] = place(&mut grid, &charts[i], triangles[i], scale, s.padding)?;
    }
    Some(spots)
}

/// Rasterises a chart once, turns its mask through four quarter turns and commits the one whose first fit tops out
/// lowest (then leftmost).
fn place(
    grid: &mut Occupancy,
    c: &Oriented,
    triangles: &[[u32; 3]],
    scale: f64,
    pad: u32,
) -> Option<Spot> {
    let mut best: Option<((u32, u32), Spot, Mask)> = None;
    let mut mask = chart_mask(&c.points, triangles, scale, pad);
    let mut size = [c.width * scale, c.height * scale];
    for quarters in 0..4u8 {
        if quarters > 0 {
            mask = mask.quarter_turn(size);
            size = [size[1], size[0]];
        }
        let h = mask.height();
        let max_y = match &best {
            Some(((top, _), _, _)) if *top < h => continue,
            Some(((top, _), _, _)) => top - h,
            None => u32::MAX,
        };
        if let Some((x, y)) = grid.first_fit(&mask, max_y)
            && best.as_ref().is_none_or(|b| (y + h, x) < b.0)
        {
            let spot = Spot {
                x,
                y,
                turn: quarters,
                origin: mask.origin,
            };
            best = Some(((y + h, x), spot, mask.clone()));
        }
    }
    let (_, spot, mask) = best?;
    grid.commit(&mask, spot.x, spot.y);
    Some(spot)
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
    let points = points
        .iter()
        .map(|&p| {
            let r = rotate(p, dir);
            [r[0] - lo[0], r[1] - lo[1]]
        })
        .collect();
    Oriented {
        points,
        width: hi[0] - lo[0],
        height: hi[1] - lo[1],
    }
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
    if points.is_empty() {
        ([0.0; 2], [0.0; 2])
    } else {
        (lo, hi)
    }
}

/// The largest scale (to bisection precision) at which every chart's padded rectangle packs, with the placements.
fn largest_fitting_scale(
    charts: &[Oriented],
    s: PackSettings,
    jobs: &JobSystem,
) -> Option<(f64, Vec<Placement>)> {
    search_scale(rectangle_scale_bound(charts, s), jobs, |scale| {
        try_pack(charts, scale, s)
    })
}

/// The rectangle search's upper bound: the boxes' area filling the atlas, or the longest side spanning it inside the
/// padding, whichever is smaller (1 when neither is a positive finite number).
fn rectangle_scale_bound(charts: &[Oriented], s: PackSettings) -> f64 {
    let r = f64::from(s.resolution);
    let box_area: f64 = charts.iter().map(|c| c.width * c.height).sum();
    let longest = charts
        .iter()
        .map(|c| c.width.max(c.height))
        .fold(0.0, f64::max);
    let hi = (r / box_area.sqrt()).min((r - 2.0 * f64::from(s.padding)) / longest);
    if hi.is_finite() && hi > 0.0 { hi } else { 1.0 }
}

/// Halvings of the rectangle search's bound before it gives up on a first fit.
const MAX_HALVINGS: u32 = 64;

/// `hi` if `test` passes there; else halves to a first passing scale and bisects above it; `None` if nothing passes.
fn search_scale<F>(hi: f64, jobs: &JobSystem, test: F) -> Option<(f64, Vec<Placement>)>
where
    F: Fn(f64) -> Option<Vec<Placement>> + Sync,
{
    if let Some(p) = test(hi) {
        return Some((hi, p));
    }
    let mut lo = hi;
    let mut fit = None;
    for _ in 0..MAX_HALVINGS {
        lo *= 0.5;
        if let Some(p) = test(lo) {
            fit = Some(p);
            break;
        }
    }
    let fit = fit?;
    Some(bisect(lo, hi, RECTANGLE_STEPS, jobs, test).unwrap_or((lo, fit)))
}

/// Bisection steps of the rectangle scale search, once a fitting scale is found.
const RECTANGLE_STEPS: u32 = 24;

/// Packs every chart's padded texel rectangle at `scale`, largest first; `None` if one does not fit.
fn try_pack(charts: &[Oriented], scale: f64, s: PackSettings) -> Option<Vec<Placement>> {
    let size = |c: &Oriented| {
        let texels = |v: f64| texels_for(v * scale) as u32 + 2 * s.padding;
        (texels(c.width), texels(c.height))
    };
    let sizes: Vec<(u32, u32)> = charts.iter().map(size).collect();
    let mut order: Vec<usize> = (0..charts.len()).collect();
    order.sort_by_key(|&i| {
        (
            std::cmp::Reverse(sizes[i].0.max(sizes[i].1)),
            std::cmp::Reverse(sizes[i].0.min(sizes[i].1)),
            i,
        )
    });
    let mut sky = Skyline::new(s.resolution, s.resolution);
    let mut placements = vec![
        Placement {
            x: 0,
            y: 0,
            rotated: false
        };
        charts.len()
    ];
    for i in order {
        placements[i] = sky.insert(sizes[i].0, sizes[i].1)?;
    }
    Some(placements)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A small pool: the scale searches run their parallel rounds.
    fn jobs() -> JobSystem {
        JobSystem::new(std::num::NonZeroUsize::new(4).unwrap()).unwrap()
    }

    const SETTINGS: PackSettings = PackSettings {
        resolution: 256,
        padding: 2,
    };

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
        assert!(
            (w - 4.0).abs() < 1e-9 && (h - 1.0).abs() < 1e-9,
            "{w} x {h}"
        );
        assert!(o.points.iter().all(|p| p[0] >= -1e-9 && p[1] >= -1e-9));
    }

    #[test]
    fn packed_charts_are_padded_apart_inside_the_unit_square() {
        let mut charts: Vec<Vec<V2>> = (0..20)
            .map(|k| {
                rotated_rect(
                    1.0 + f64::from(k % 5),
                    0.5 + f64::from(k % 3),
                    f64::from(k) * 0.3,
                    [f64::from(k), 0.0],
                )
            })
            .collect();
        let tris: Vec<Vec<[u32; 3]>> = charts.iter().map(|_| vec![[0, 1, 2], [0, 2, 3]]).collect();
        let refs: Vec<&[[u32; 3]]> = tris.iter().map(Vec::as_slice).collect();
        pack(&mut charts, &refs, SETTINGS, &jobs()).unwrap();
        let texel = 1.0 / 256.0;
        let boxes: Vec<(V2, V2)> = charts.iter().map(|c| extent(c, [1.0, 0.0])).collect();
        for (i, (lo, hi)) in boxes.iter().enumerate() {
            assert!(
                lo[0] >= 2.0 * texel - 1e-12
                    && lo[1] >= 2.0 * texel - 1e-12
                    && hi[0] <= 1.0
                    && hi[1] <= 1.0
            );
            for (lo2, hi2) in &boxes[i + 1..] {
                let gap = (lo2[0] - hi[0])
                    .max(lo[0] - hi2[0])
                    .max(lo2[1] - hi[1])
                    .max(lo[1] - hi2[1]);
                assert!(gap >= 4.0 * texel - 1e-12, "charts {i} too close: {gap}");
            }
        }
        // The scale search should use the space: total chart box area over the square.
        let used: f64 = boxes
            .iter()
            .map(|(lo, hi)| (hi[0] - lo[0]) * (hi[1] - lo[1]))
            .sum();
        assert!(used > 0.5, "used {used}");
    }

    #[test]
    fn too_many_charts_for_the_padding_is_an_error() {
        let mut charts: Vec<Vec<V2>> = (0..5000).map(|k| vec![[f64::from(k), 0.0]]).collect();
        let refs: Vec<&[[u32; 3]]> = charts.iter().map(|_| &[][..]).collect();
        let e = pack(
            &mut charts,
            &refs,
            PackSettings {
                resolution: 64,
                padding: 2,
            },
            &jobs(),
        )
        .unwrap_err();
        assert!(matches!(e, UnwrapError::DoesNotFit { charts: 5000, .. }));
    }

    #[test]
    fn outlines_pack_triangles_tighter_than_their_boxes() {
        let mut charts: Vec<Vec<V2>> = (0..40)
            .map(|k| vec![[0.0, 0.0], [1.0 + f64::from(k % 3) * 0.2, 0.0], [0.0, 1.0]])
            .collect();
        let refs: Vec<&[[u32; 3]]> = charts.iter().map(|_| &[[0u32, 1, 2]][..]).collect();
        pack(&mut charts, &refs, SETTINGS, &jobs()).unwrap();
        let used: f64 = charts
            .iter()
            .map(|c| 0.5 * crate::geom::signed_area2(c[0], c[1], c[2]).abs())
            .sum();
        // Padded boxes alone reach about 0.30 here (the padding ring is large at this size).
        assert!(used > 0.4, "triangles cover {used} of the square");
    }

    #[test]
    fn a_sliver_chart_packs_without_a_huge_outline() {
        // Area 5e-19 against length 1: the outline search's area bound alone would ask for ~1e11 texels per unit.
        let mut charts = vec![vec![[0.0, 0.0], [1.0, 0.0], [0.5, 1e-18]]];
        let refs: Vec<&[[u32; 3]]> = vec![&[[0u32, 1, 2]][..]];
        pack(&mut charts, &refs, SETTINGS, &jobs()).unwrap();
        assert!(
            charts[0]
                .iter()
                .all(|p| p.iter().all(|c| c.is_finite() && (0.0..=1.0).contains(c)))
        );
    }

    /// One chart packed alone.
    fn pack_one(points: Vec<V2>, triangles: &[[u32; 3]], s: PackSettings) -> Vec<V2> {
        let mut charts = vec![points];
        pack(&mut charts, &[triangles], s, &jobs()).unwrap();
        charts.pop().unwrap()
    }

    /// Asserts the chart keeps `pad` texels (at `res`) from every side and comes within `slack` texels of filling the rest.
    fn assert_fills_inside_padding(uvs: &[V2], res: f64, pad: f64, slack: f64) {
        let (lo, hi) = extent(uvs, [1.0, 0.0]);
        let (inner, outer) = (pad / res, (pad + slack) / res);
        for c in 0..2 {
            assert!(
                lo[c] >= inner && lo[c] <= outer && hi[c] <= 1.0 - inner && hi[c] >= 1.0 - outer,
                "{lo:?} {hi:?}"
            );
        }
    }

    #[test]
    fn the_skyline_fallback_keeps_the_padding() {
        // A lone square: the grid can't beat its box, so the skyline places it, centred with the rounding slack.
        let quad = [[0u32, 1, 2], [0, 2, 3]];
        let uvs = pack_one(
            vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            &quad,
            SETTINGS,
        );
        assert_fills_inside_padding(&uvs, 256.0, 2.0, 0.6);
    }

    #[test]
    fn the_skyline_fallback_turns_a_tall_chart_without_mirroring_it() {
        let quad = [[0u32, 1, 2], [0, 2, 3]];
        let uvs = pack_one(
            vec![[0.0, 0.0], [1.0, 0.0], [1.0, 4.0], [0.0, 4.0]],
            &quad,
            SETTINGS,
        );
        let (lo, hi) = extent(&uvs, [1.0, 0.0]);
        assert!(
            hi[0] - lo[0] > hi[1] - lo[1],
            "the tall chart is laid down: {lo:?} {hi:?}"
        );
        for t in quad {
            assert!(
                crate::geom::signed_area2(
                    uvs[t[0] as usize],
                    uvs[t[1] as usize],
                    uvs[t[2] as usize]
                ) > 0.0
            );
        }
        let pad = 2.0 / 256.0;
        assert!(lo[0] >= pad && lo[1] >= pad && hi[0] <= 1.0 - pad);
    }

    #[test]
    fn flat_charts_without_padding_still_get_a_texel_each() {
        // Zero-height charts: each still takes a row, so they don't land on each other.
        let mut charts: Vec<Vec<V2>> = (0..2)
            .map(|_| vec![[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]])
            .collect();
        let refs: Vec<&[[u32; 3]]> = vec![&[[0u32, 1, 2]][..]; 2];
        pack(
            &mut charts,
            &refs,
            PackSettings {
                resolution: 64,
                padding: 0,
            },
            &jobs(),
        )
        .unwrap();
        assert_ne!(
            extent(&charts[0], [1.0, 0.0]),
            extent(&charts[1], [1.0, 0.0])
        );
    }

    #[test]
    fn many_small_charts_fit_after_several_halvings() {
        // 100 unit squares at 64² with padding 2: the area bound (6.4 texels a unit) and its half don't fit; a quarter does.
        let mut charts: Vec<Vec<V2>> = (0..100)
            .map(|_| vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]])
            .collect();
        let refs: Vec<&[[u32; 3]]> = vec![&[[0u32, 1, 2], [0, 2, 3]][..]; 100];
        pack(
            &mut charts,
            &refs,
            PackSettings {
                resolution: 64,
                padding: 2,
            },
            &jobs(),
        )
        .unwrap();
    }

    #[test]
    fn the_fallback_scale_leaves_room_for_the_padding() {
        // At 100 texels the largest fitting scale (just under 96 with the slack) isn't a bisection point of the
        // padless bound (100).
        let quad = [[0u32, 1, 2], [0, 2, 3]];
        let uvs = pack_one(
            vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            &quad,
            PackSettings {
                resolution: 100,
                padding: 2,
            },
        );
        assert_fills_inside_padding(&uvs, 100.0, 2.0, 0.6);
    }

    /// A square ring: outer side `outer`, a centred square hole of side `inner`, turned by `angle`.
    fn ring(outer: f64, inner: f64, angle: f64) -> (Vec<V2>, Vec<[u32; 3]>) {
        let (a, b) = (0.5 * outer, 0.5 * inner);
        let (c, s) = (libm::cos(angle), libm::sin(angle));
        let points = [
            [-a, -a],
            [a, -a],
            [a, a],
            [-a, a],
            [-b, -b],
            [b, -b],
            [b, b],
            [-b, b],
        ]
        .map(|[x, y]| [a + x * c - y * s, a + x * s + y * c])
        .to_vec();
        let mut tris = Vec::new();
        for k in 0..4u32 {
            let n = (k + 1) % 4;
            tris.push([k, n, 4 + n]);
            tris.push([k, 4 + n, 4 + k]);
        }
        (points, tris)
    }

    /// Whether `p` lies strictly inside the convex polygon `poly` (either winding).
    fn inside_convex(poly: &[V2], p: V2) -> bool {
        let signs: Vec<f64> = (0..poly.len())
            .map(|k| crate::geom::signed_area2(poly[k], poly[(k + 1) % poly.len()], p))
            .collect();
        signs.iter().all(|&v| v > 0.0) || signs.iter().all(|&v| v < 0.0)
    }

    #[test]
    fn an_equal_top_turn_further_left_wins() {
        // Rows 0–1 are free only at columns 5–8. A 2 × 4 bar (3 × 5 texels with the slack) stands at x 5, topping
        // out at row 5; laid down (5 × 3) it fits only from row 2 at x 0, also topping out at 5: the left one wins.
        let mut grid = Occupancy::new(9);
        grid.commit(&Mask::new(5, vec![vec![(0, 5)]; 2], [0.0, 0.0]), 0, 0);
        let bar = Oriented {
            points: vec![[0.0, 0.0], [2.0, 0.0], [2.0, 4.0], [0.0, 4.0]],
            width: 2.0,
            height: 4.0,
        };
        let spot = place(&mut grid, &bar, &[[0, 1, 2], [0, 2, 3]], 1.0, 0).unwrap();
        assert_eq!((spot.x, spot.y, spot.turn), (0, 2, 1), "{spot:?}");
    }

    #[test]
    fn the_grid_scale_search_gets_within_a_256th_of_its_interval() {
        // A ring and a square: the 8-step search must land within 1/256 of the bracket below a 40-step search.
        let (ring_points, ring_tris) = ring(10.0, 6.0, 0.3);
        let square = vec![[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]];
        let square_tris = vec![[0u32, 1, 2], [0, 2, 3]];
        let charts: Vec<Oriented> = [ring_points, square].iter().map(|c| orient(c)).collect();
        let refs: Vec<&[[u32; 3]]> = vec![&ring_tris, &square_tris];
        let s = PackSettings {
            resolution: 64,
            padding: 1,
        };
        let floor = largest_fitting_scale(&charts, s, &jobs()).unwrap().0;
        let (scale, _) = largest_grid_scale(&charts, &refs, floor, s, &jobs()).unwrap();
        let areas: Vec<f64> = charts
            .iter()
            .zip(&refs)
            .map(|(c, t)| chart_area(&c.points, t))
            .collect();
        let top = 64.0 / areas.iter().sum::<f64>().sqrt();
        let order = largest_first(&charts, &areas);
        let (mut lo, mut hi) = (floor, top);
        for _ in 0..40 {
            let mid = 0.5 * (lo + hi);
            match try_grid(&charts, &refs, &order, mid, s) {
                Some(_) => lo = mid,
                None => hi = mid,
            }
        }
        assert!(
            scale <= lo && scale >= lo - (top - floor) / 256.0,
            "8 steps reached {scale}, 40 steps {lo} (bracket {floor}..{top})"
        );
    }

    #[test]
    fn small_chart_fills_a_ring_hole() {
        let (ring_points, ring_tris) = ring(10.0, 6.0, 0.0);
        let square = vec![[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]];
        let square_tris = vec![[0u32, 1, 2], [0, 2, 3]];
        let mut charts = vec![ring_points, square];
        let refs: Vec<&[[u32; 3]]> = vec![&ring_tris, &square_tris];
        pack(
            &mut charts,
            &refs,
            PackSettings {
                resolution: 64,
                padding: 1,
            },
            &jobs(),
        )
        .unwrap();
        let hole = &charts[0][4..8];
        assert!(
            charts[1].iter().all(|&p| inside_convex(hole, p)),
            "the square {:?} is not inside the ring's hole {hole:?}",
            charts[1]
        );
    }

    /// Each chart's texels touched by its `f32` UVs (the utilisation metric's rule), and the same dilated by `pad`.
    fn footprints(
        charts: &[Vec<V2>],
        tris: &[Vec<[u32; 3]>],
        res: usize,
        pad: usize,
    ) -> Vec<(Vec<bool>, Vec<bool>)> {
        charts
            .iter()
            .zip(tris)
            .map(|(c, ts)| {
                let uv: Vec<[[f32; 2]; 3]> = ts
                    .iter()
                    .map(|t| t.map(|v| c[v as usize].map(|x| x as f32)))
                    .collect();
                let touched = crate::metrics::touched_texels(&uv, res as u32).unwrap();
                let mut dilated = vec![false; res * res];
                for (i, _) in touched.iter().enumerate().filter(|(_, t)| **t) {
                    let (x, y) = (i % res, i / res);
                    for yy in y.saturating_sub(pad)..=(y + pad).min(res - 1) {
                        for xx in x.saturating_sub(pad)..=(x + pad).min(res - 1) {
                            dilated[yy * res + xx] = true;
                        }
                    }
                }
                (touched, dilated)
            })
            .collect()
    }

    /// A random chart: 0 a rectangle, 1 a triangle, 2 a ring; sizes in chart units, turned by `angle`.
    fn random_chart(kind: u8, a: f64, b: f64, angle: f64) -> (Vec<V2>, Vec<[u32; 3]>) {
        let (c, s) = (libm::cos(angle), libm::sin(angle));
        let turn = |p: Vec<V2>| -> Vec<V2> {
            p.into_iter()
                .map(|[x, y]| [x * c - y * s, x * s + y * c])
                .collect()
        };
        match kind {
            0 => (
                turn(vec![[0.0, 0.0], [a, 0.0], [a, b], [0.0, b]]),
                vec![[0, 1, 2], [0, 2, 3]],
            ),
            1 => (
                turn(vec![[0.0, 0.0], [a, 0.0], [0.3 * a, b]]),
                vec![[0, 1, 2]],
            ),
            _ => ring(a + b, a, angle),
        }
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(64))]
        #[test]
        fn packing_never_overlaps_with_padding(
            shapes in proptest::collection::vec((0u8..3, 0.2f64..5.0, 0.2f64..5.0, 0.0f64..6.3), 1..12),
            resolution in 32u32..160,
            padding in 0u32..4,
        ) {
            let (mut charts, tris): (Vec<Vec<V2>>, Vec<Vec<[u32; 3]>>) =
                shapes.iter().map(|&(k, a, b, t)| random_chart(k, a, b, t)).unzip();
            let refs: Vec<&[[u32; 3]]> = tris.iter().map(Vec::as_slice).collect();
            if pack(&mut charts, &refs, PackSettings { resolution, padding }, &jobs()).is_err() {
                return Ok(());
            }
            let (res, pad) = (resolution as usize, padding as usize);
            let prints = footprints(&charts, &tris, res, pad);
            let mut owner = vec![usize::MAX; res * res];
            for (k, (touched, dilated)) in prints.iter().enumerate() {
                for (i, _) in touched.iter().enumerate().filter(|(_, t)| **t) {
                    let (x, y) = (i % res, i / res);
                    proptest::prop_assert!(
                        x >= pad && y >= pad && x + pad < res && y + pad < res,
                        "chart {k} touches texel ({x}, {y}) inside the border padding"
                    );
                }
                for (i, _) in dilated.iter().enumerate().filter(|(_, d)| **d) {
                    proptest::prop_assert!(
                        owner[i] == usize::MAX,
                        "charts {} and {k} share padded texel ({}, {})", owner[i], i % res, i / res
                    );
                    owner[i] = k;
                }
            }
        }
    }

    /// Rectangles of assorted sizes, oriented (`count` of them, sizes cycling with `seed`).
    fn rectangles(count: u32, seed: u32) -> Vec<Oriented> {
        (0..count)
            .map(|k| {
                let (w, h) = (
                    1.0 + f64::from((k + seed) % 7),
                    0.3 + f64::from((k * 3 + seed) % 4),
                );
                orient(&rotated_rect(w, h, 0.0, [0.0; 2]))
            })
            .collect()
    }

    /// 15.1a's sequential rectangle search: halve from the bound to a first fit, then `steps` bisection steps.
    fn sequential_rectangle_scale(charts: &[Oriented], steps: u32) -> (f64, f64) {
        let r = f64::from(SETTINGS.resolution);
        let box_area: f64 = charts.iter().map(|c| c.width * c.height).sum();
        let longest = charts
            .iter()
            .map(|c| c.width.max(c.height))
            .fold(0.0, f64::max);
        let hi = (r / box_area.sqrt()).min((r - 2.0 * f64::from(SETTINGS.padding)) / longest);
        assert!(
            try_pack(charts, hi, SETTINGS).is_none(),
            "the fixture must need the search"
        );
        let mut lo = hi;
        while try_pack(charts, lo, SETTINGS).is_none() {
            lo *= 0.5;
        }
        let first_fit = lo;
        let mut upper = hi;
        for _ in 0..steps {
            let mid = 0.5 * (lo + upper);
            if try_pack(charts, mid, SETTINGS).is_some() {
                lo = mid;
            } else {
                upper = mid;
            }
        }
        (first_fit, lo)
    }

    #[test]
    fn the_rectangle_search_takes_24_bisection_steps_past_the_first_fit() {
        let charts = rectangles(FIXTURE.0, FIXTURE.1);
        let (first_fit, want) = sequential_rectangle_scale(&charts, 24);
        assert!(
            want > first_fit,
            "the bisection must improve on the first fit"
        );
        let (_, fewer) = sequential_rectangle_scale(&charts, 20);
        assert_ne!(
            want.to_bits(),
            fewer.to_bits(),
            "the fixture must tell 20 steps from 24"
        );
        let (scale, _) = largest_fitting_scale(&charts, SETTINGS, &jobs()).unwrap();
        assert_eq!(scale.to_bits(), want.to_bits(), "{scale} vs {want}");
    }

    /// A box `w × h` (no outline points: the rectangle search reads only the sizes).
    fn rect_box(w: f64, h: f64) -> Oriented {
        Oriented {
            points: Vec::new(),
            width: w,
            height: h,
        }
    }

    #[test]
    fn the_rectangle_bound_is_the_tighter_of_area_and_length() {
        // r = 256, padding 2: a 10 × 0.5 sliver spans 252 texels at 25.2; four unit squares fill 256² at 128.
        assert_eq!(
            rectangle_scale_bound(&[rect_box(10.0, 0.5)], SETTINGS),
            (256.0 - 4.0) / 10.0
        );
        assert_eq!(
            rectangle_scale_bound(&vec![rect_box(1.0, 1.0); 4], SETTINGS),
            256.0 / 2.0
        );
        assert_eq!(rectangle_scale_bound(&[], SETTINGS), 1.0);
    }

    /// A scale test that passes at or below `limit`, placing one chart at `(1, 2)`.
    fn passes_up_to(limit: f64) -> impl Fn(f64) -> Option<Vec<Placement>> + Sync {
        move |scale| {
            (scale <= limit).then(|| {
                vec![Placement {
                    x: 1,
                    y: 2,
                    rotated: false,
                }]
            })
        }
    }

    #[test]
    fn a_search_with_no_pass_above_its_first_fit_keeps_that_fit() {
        // Every bisection midpoint lies above 0.5 and fails, so the first fit's scale and placements are the answer.
        let (scale, placements) = search_scale(1.0, &jobs(), passes_up_to(0.5)).unwrap();
        assert_eq!(scale, 0.5);
        assert_eq!(placements.len(), 1);
        assert_eq!((placements[0].x, placements[0].y), (1, 2));
    }

    #[test]
    fn the_search_halves_up_to_64_times_for_a_first_fit() {
        let (scale, _) = search_scale(1.0, &jobs(), passes_up_to(0.5f64.powi(64))).unwrap();
        assert_eq!(scale, 0.5f64.powi(64));
        assert!(search_scale(1.0, &jobs(), passes_up_to(0.5f64.powi(65))).is_none());
    }

    /// `(count, seed)` of the rectangle-search fixture.
    const FIXTURE: (u32, u32) = (30, 0);
}
