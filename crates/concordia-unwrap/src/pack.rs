//! Atlas packing: each chart turned to its minimum-area bounding box, then a skyline pack at the largest scale that fits.

use concordia_core::jobs::JobSystem;

use crate::bisect::bisect;
use crate::geom::{V2, convex_hull};
use crate::input::UnwrapError;
use crate::outline::{HeightMap, Mask, chart_mask};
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
/// Packs padded bounding rectangles first, then tries the rasterised outlines and keeps whichever reaches the larger scale.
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
    let pad = f64::from(settings.padding);
    if let Some((outline_scale, drops)) =
        largest_outline_scale(&oriented, triangles, scale, settings, jobs)
    {
        for ((chart, o), d) in charts.iter_mut().zip(&oriented).zip(&drops) {
            for (uv, &p) in chart.iter_mut().zip(&o.points) {
                let [lx, ly] = turn(p, [o.width, o.height], d.turn);
                *uv = [
                    (f64::from(d.x) + pad + lx * outline_scale) * texel,
                    (f64::from(d.y) + pad + ly * outline_scale) * texel,
                ];
            }
        }
        return Ok(());
    }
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

/// Where an outline went: its mask's lower-left texel and its quarter turns.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Drop {
    x: u32,
    y: u32,
    turn: u8,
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

/// The largest scale above `floor` at which the outlines pack, by bisection; `None` if they never beat the rectangles.
fn largest_outline_scale(
    charts: &[Oriented],
    triangles: &[&[[u32; 3]]],
    floor: f64,
    s: PackSettings,
    jobs: &JobSystem,
) -> Option<(f64, Vec<Drop>)> {
    let area: f64 = charts
        .iter()
        .zip(triangles)
        .map(|(c, ts)| {
            ts.iter()
                .map(|t| {
                    0.5 * crate::geom::signed_area2(
                        c.points[t[0] as usize],
                        c.points[t[1] as usize],
                        c.points[t[2] as usize],
                    )
                    .abs()
                })
                .sum::<f64>()
        })
        .sum();
    let hi = f64::from(s.resolution) / area.sqrt();
    if !(hi.is_finite() && hi > floor) {
        return None;
    }
    bisect(floor, hi, OUTLINE_STEPS, jobs, |mid| {
        try_outlines(charts, triangles, mid, s)
    })
}

/// Bisection steps of the outline scale search.
const OUTLINE_STEPS: u32 = 8;

/// Drops every chart's outline (largest first, best of four turns) at `scale`; `None` if one does not fit.
fn try_outlines(
    charts: &[Oriented],
    triangles: &[&[[u32; 3]]],
    scale: f64,
    s: PackSettings,
) -> Option<Vec<Drop>> {
    let mut order: Vec<usize> = (0..charts.len()).collect();
    let side = |c: &Oriented| c.width.max(c.height);
    order.sort_by(|&a, &b| {
        side(&charts[b])
            .total_cmp(&side(&charts[a]))
            .then(a.cmp(&b))
    });
    let longest = charts.iter().map(side).fold(0.0, f64::max);
    if longest * scale > f64::from(s.resolution) {
        return None; // A chart wider than the atlas: refused before its mask is rasterised.
    }
    let mut map = HeightMap::new(s.resolution);
    let mut drops = vec![
        Drop {
            x: 0,
            y: 0,
            turn: 0
        };
        charts.len()
    ];
    for i in order {
        let (drop, mask) = best_turn(&map, &charts[i], triangles[i], scale, s.padding)?;
        map.commit(&mask, drop.x, drop.y);
        drops[i] = drop;
    }
    Some(drops)
}

/// The least wasteful (then lowest-topped, then first) of a chart's four quarter turns dropped on `map`.
fn best_turn(
    map: &HeightMap,
    c: &Oriented,
    triangles: &[[u32; 3]],
    scale: f64,
    padding: u32,
) -> Option<(Drop, Mask)> {
    let mut best: Option<((u64, u32), Drop, Mask)> = None;
    for quarters in 0..4u8 {
        let size = if quarters % 2 == 0 {
            [c.width, c.height]
        } else {
            [c.height, c.width]
        };
        let points: Vec<V2> = c
            .points
            .iter()
            .map(|&p| turn(p, [c.width, c.height], quarters))
            .collect();
        let mask = chart_mask(&points, triangles, scale, padding, size);
        if let Some((x, y, top, waste)) = map.best_drop(&mask)
            && best.as_ref().is_none_or(|b| (waste, top) < b.0)
        {
            best = Some((
                (waste, top),
                Drop {
                    x,
                    y,
                    turn: quarters,
                },
                mask,
            ));
        }
    }
    best.map(|(_, drop, mask)| (drop, mask))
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

/// The largest texels-per-unit scale at which every padded chart fits, found by bisection.
fn largest_fitting_scale(
    charts: &[Oriented],
    s: PackSettings,
    jobs: &JobSystem,
) -> Option<(f64, Vec<Placement>)> {
    let r = f64::from(s.resolution);
    let box_area: f64 = charts.iter().map(|c| c.width * c.height).sum();
    let longest = charts
        .iter()
        .map(|c| c.width.max(c.height))
        .fold(0.0, f64::max);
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
    let fit = fit?;
    Some(
        bisect(lo, hi, RECTANGLE_STEPS, jobs, |mid| {
            try_pack(charts, mid, s)
        })
        .unwrap_or((lo, fit)),
    )
}

/// Bisection steps of the rectangle scale search, once a fitting scale is found.
const RECTANGLE_STEPS: u32 = 24;

/// Packs every chart's padded texel rectangle at `scale`, largest first; `None` if one does not fit.
fn try_pack(charts: &[Oriented], scale: f64, s: PackSettings) -> Option<Vec<Placement>> {
    let size = |c: &Oriented| {
        let texels = |v: f64| ((v * scale).ceil() as u32).max(1) + 2 * s.padding;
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

    /// One chart whose outline can't beat its box, so the skyline placement is used.
    fn pack_one(points: Vec<V2>, triangles: &[[u32; 3]], s: PackSettings) -> Vec<V2> {
        let mut charts = vec![points];
        pack(&mut charts, &[triangles], s, &jobs()).unwrap();
        charts.pop().unwrap()
    }

    #[test]
    fn the_skyline_fallback_keeps_the_padding() {
        let quad = [[0u32, 1, 2], [0, 2, 3]];
        let uvs = pack_one(
            vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            &quad,
            SETTINGS,
        );
        let (lo, hi) = extent(&uvs, [1.0, 0.0]);
        let pad = 2.0 / 256.0;
        for c in 0..2 {
            assert!((lo[c] - pad).abs() < 1e-12, "{lo:?}");
            assert!((hi[c] - (1.0 - pad)).abs() < 1e-12, "{hi:?}");
        }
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
        assert!(lo[0] >= pad - 1e-12 && lo[1] >= pad - 1e-12 && hi[0] <= 1.0 - pad + 1e-12);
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
    fn a_turn_that_wastes_less_beats_one_that_tops_lower() {
        // A 16-wide floor: a 2-wide pit at height 0, then columns alternating 4 and 3.
        let mut map = HeightMap::new(16);
        let floor = Mask {
            columns: (0..16)
                .map(|c| match c {
                    0 | 1 => None,
                    c if c % 2 == 0 => Some((0, 4)),
                    _ => Some((0, 3)),
                })
                .collect(),
            height: 4,
        };
        map.commit(&floor, 0, 0);
        // A 2 × 8 bar: upright in the pit wastes nothing (top 8); lying on the floor tops at 6 but wastes 4.
        let bar = Oriented {
            points: vec![[0.0, 0.0], [2.0, 0.0], [2.0, 8.0], [0.0, 8.0]],
            width: 2.0,
            height: 8.0,
        };
        let (drop, _) = best_turn(&map, &bar, &[[0, 1, 2], [0, 2, 3]], 1.0, 0).unwrap();
        assert_eq!((drop.x, drop.y, drop.turn % 2), (0, 0, 0), "{drop:?}");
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
        // At 100 texels the largest fitting scale (96) isn't a bisection point of the padless bound (100).
        let quad = [[0u32, 1, 2], [0, 2, 3]];
        let uvs = pack_one(
            vec![[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
            &quad,
            PackSettings {
                resolution: 100,
                padding: 2,
            },
        );
        let (lo, hi) = extent(&uvs, [1.0, 0.0]);
        for c in 0..2 {
            assert!(
                (lo[c] - 0.02).abs() < 1e-12 && (hi[c] - 0.98).abs() < 1e-12,
                "{lo:?} {hi:?}"
            );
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

    /// `(count, seed)` of the rectangle-search fixture.
    const FIXTURE: (u32, u32) = (30, 0);
}
