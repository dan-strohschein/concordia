//! The `exposure_histogram` view (M16 16.7a): auto-exposure's metering histogram, the one the
//! readback ring last delivered (`exposure::ViewExposure`), drawn over the lit frame as editor
//! overlay triangles, with the low and high percentiles, the metered target and the frame's EV.

use crate::exposure::{BINS, EV100_OFFSET, Histogram, LOG2_MAX, LOG2_MIN};
use crate::overlay::VERTEX_FLOATS;

/// The EVs the view marks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct HistogramMarks {
    /// The low percentile's EV100 (auto only).
    pub(crate) low: Option<f32>,
    /// The high percentile's EV100 (auto only).
    pub(crate) high: Option<f32>,
    /// The metered target EV100 (auto only).
    pub(crate) target: Option<f32>,
    /// The EV100 the frame was drawn at (adapted, or Manual's).
    pub(crate) ev100: f32,
}

impl HistogramMarks {
    /// The marks of a frame drawn at `ev100`: under `auto`, `histogram`'s low and high percentiles
    /// and the metered `target`; under Manual (`auto` is `None`) only the EV.
    pub(crate) fn new(
        auto: Option<&crate::AutoExposure>,
        histogram: Option<&Histogram>,
        target: Option<f32>,
        ev100: f32,
    ) -> Self {
        let percentile = |p: fn(&crate::AutoExposure) -> f32| {
            auto.zip(histogram)
                .and_then(|(a, h)| h.percentile_ev100(p(a)))
        };
        Self {
            low: percentile(|a| a.low_percent),
            high: percentile(|a| a.high_percent),
            target: auto.and(target),
            ev100,
        }
    }
}

/// The panel's rectangle in pixels: `[left, top, right, bottom]`.
pub(crate) type Panel = [f32; 4];

/// The panel's margin from the image's edges and its share of the image's height.
const MARGIN: f32 = 8.0;
const HEIGHT_SHARE: f32 = 0.25;
/// The bars' inset from the panel's edges, and the marks' width (pixels).
const INSET: f32 = 2.0;
const MARK_WIDTH: f32 = 2.0;
/// Colours (linear; the overlay target encodes sRGB): a translucent black panel (premultiplied),
/// grey bars, yellow percentiles, a cyan target and the frame's EV in white.
const PANEL: [f32; 4] = [0.0, 0.0, 0.0, 0.6];
const BAR: [f32; 3] = [0.45, 0.45, 0.45];
const PERCENTILE: [f32; 3] = [1.0, 0.8, 0.05];
const TARGET: [f32; 3] = [0.05, 0.8, 1.0];
const EV: [f32; 3] = [1.0, 1.0, 1.0];

/// The panel along the bottom of a `width` × `height` image.
pub(crate) fn panel((width, height): (f32, f32)) -> Panel {
    let margin = MARGIN.min(width / 8.0).min(height / 8.0);
    let bottom = height - margin;
    [
        margin,
        bottom - height * HEIGHT_SHARE,
        width - margin,
        bottom,
    ]
}

/// Where `ev100` falls across `panel` (clamped to the histogram's range).
pub(crate) fn ev_x(panel: Panel, ev100: f32) -> f32 {
    let (lo, hi) = (LOG2_MIN + EV100_OFFSET, LOG2_MAX + EV100_OFFSET);
    let t = ((ev100 - lo) / (hi - lo)).clamp(0.0, 1.0);
    panel[0] + t * (panel[2] - panel[0])
}

/// The view's triangles (overlay vertices) for an image of `size`: the panel, a bar per weighed
/// bin of `histogram` (none under Manual) and a line per mark.
pub(crate) fn triangles(
    histogram: Option<&Histogram>,
    marks: &HistogramMarks,
    size: (f32, f32),
) -> Vec<f32> {
    let p = panel(size);
    let mut out = Vec::new();
    crate::overlay::rect(&mut out, p, PANEL);
    if let Some(h) = histogram {
        bars(&mut out, p, h);
    }
    let lines = [
        (marks.low, PERCENTILE),
        (marks.high, PERCENTILE),
        (marks.target, TARGET),
        (Some(marks.ev100), EV),
    ];
    for (ev, color) in lines {
        if let Some(ev) = ev.filter(|e| e.is_finite()) {
            let x = ev_x(p, ev);
            crate::overlay::line(&mut out, [x, p[1]], [x, p[3]], MARK_WIDTH, color);
        }
    }
    debug_assert_eq!(out.len() % VERTEX_FLOATS, 0);
    out
}

/// A bar per weighed bin, its height in proportion to the heaviest bin's.
fn bars(out: &mut Vec<f32>, p: Panel, h: &Histogram) {
    let heaviest = h.bins.iter().copied().max().unwrap_or(0);
    if heaviest == 0 {
        return;
    }
    let edge = |bin: usize| {
        let log2 = LOG2_MIN + bin as f32 * (LOG2_MAX - LOG2_MIN) / BINS as f32;
        ev_x(p, log2 + EV100_OFFSET)
    };
    let (floor, room) = (p[3] - INSET, (p[3] - p[1] - 2.0 * INSET).max(0.0));
    for (bin, &count) in h.bins.iter().enumerate().filter(|(_, c)| **c > 0) {
        let height = room * count as f32 / heaviest as f32;
        let color = [BAR[0], BAR[1], BAR[2], 1.0];
        crate::overlay::rect(
            out,
            [edge(bin), floor - height, edge(bin + 1), floor],
            color,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (f32, f32) = (320.0, 180.0);

    fn marks() -> HistogramMarks {
        HistogramMarks {
            low: Some(6.0),
            high: Some(12.0),
            target: Some(9.0),
            ev100: 8.5,
        }
    }

    /// Vertices in `triangles`' output.
    fn vertices(out: &[f32]) -> usize {
        assert_eq!(out.len() % VERTEX_FLOATS, 0);
        out.len() / VERTEX_FLOATS
    }

    #[test]
    fn histogram_panel_sits_along_the_bottom_inside_the_image() {
        let [left, top, right, bottom] = panel(SIZE);
        assert!(
            left > 0.0 && right < SIZE.0 && left < right,
            "{left} {right}"
        );
        assert!(bottom < SIZE.1 && top < bottom, "{top} {bottom}");
        assert!(
            top > SIZE.1 * 0.5,
            "the panel leaves the frame above it: {top}"
        );
    }

    #[test]
    fn ev_maps_onto_the_panel_left_to_right() {
        let p = panel(SIZE);
        let (lo, hi) = (LOG2_MIN + EV100_OFFSET, LOG2_MAX + EV100_OFFSET);
        assert!((ev_x(p, lo) - p[0]).abs() < 1e-3);
        assert!((ev_x(p, hi) - p[2]).abs() < 1e-3);
        assert!((ev_x(p, 0.5 * (lo + hi)) - 0.5 * (p[0] + p[2])).abs() < 1e-3);
        assert_eq!(ev_x(p, lo - 10.0), p[0], "clamped");
        assert_eq!(ev_x(p, hi + 10.0), p[2], "clamped");
    }

    /// The panel's quad, then six vertices per weighed bin and per mark.
    #[test]
    fn histogram_view_draws_a_bar_per_weighed_bin_and_a_line_per_mark() {
        let mut h = Histogram::default();
        h.bins[3] = 5;
        h.bins[40] = 20;
        let out = triangles(Some(&h), &marks(), SIZE);
        assert_eq!(vertices(&out), 6 * (1 + 2 + 4));
        let manual = HistogramMarks {
            low: None,
            high: None,
            target: None,
            ev100: 15.0,
        };
        assert_eq!(vertices(&triangles(None, &manual, SIZE)), 6 * 2);
    }

    /// The tallest bar fills the panel's inner height; a bar half as heavy is half as tall.
    #[test]
    fn bars_scale_to_the_heaviest_bin() {
        let mut h = Histogram::default();
        h.bins[10] = 10;
        h.bins[20] = 20;
        let manual = HistogramMarks {
            low: None,
            high: None,
            target: None,
            ev100: 8.0,
        };
        let out = triangles(Some(&h), &manual, SIZE);
        let bar = |i: usize| {
            let v = &out[(6 + 6 * i) * VERTEX_FLOATS..(12 + 6 * i) * VERTEX_FLOATS];
            let ys: Vec<f32> = v.chunks(VERTEX_FLOATS).map(|c| c[1]).collect();
            ys.iter().cloned().fold(f32::MIN, f32::max)
                - ys.iter().cloned().fold(f32::MAX, f32::min)
        };
        let (short, tall) = (bar(0), bar(1));
        assert!(
            tall > 0.0 && (short / tall - 0.5).abs() < 1e-3,
            "{short} {tall}"
        );
        let p = panel(SIZE);
        let room = p[3] - p[1] - 2.0 * INSET;
        assert!(
            (tall - room).abs() < 1e-3,
            "the heaviest bar fills the panel: {tall} of {room}"
        );
    }

    /// Each mark's line stands at its EV and has its colour: the percentiles yellow, the target
    /// cyan, the frame's EV white.
    #[test]
    fn histogram_view_lines_sit_at_their_evs_in_their_colours() {
        let m = marks();
        let out = triangles(None, &m, SIZE);
        let p = panel(SIZE);
        let lines = [
            (m.low.unwrap(), PERCENTILE),
            (m.high.unwrap(), PERCENTILE),
            (m.target.unwrap(), TARGET),
            (m.ev100, EV),
        ];
        assert_eq!(vertices(&out), 6 * (1 + lines.len()));
        for (i, (ev, colour)) in lines.into_iter().enumerate() {
            let quad = &out[6 * (1 + i) * VERTEX_FLOATS..6 * (2 + i) * VERTEX_FLOATS];
            let xs: Vec<f32> = quad.chunks(VERTEX_FLOATS).map(|v| v[0]).collect();
            let mid = 0.5
                * (xs.iter().cloned().fold(f32::MAX, f32::min)
                    + xs.iter().cloned().fold(f32::MIN, f32::max));
            assert!((mid - ev_x(p, ev)).abs() < 1e-3, "line {i}: {mid}");
            for v in quad.chunks(VERTEX_FLOATS) {
                assert_eq!(v[2..], [colour[0], colour[1], colour[2], 1.0], "line {i}");
            }
        }
    }

    /// Under auto the marks are the histogram's low and high percentiles (each its own) and the
    /// target; under Manual only the EV.
    #[test]
    fn histogram_marks_take_each_percentile_and_the_target_under_auto() {
        let mut h = Histogram::default();
        h.bins[10] = 30;
        h.bins[20] = 70;
        let auto = crate::AutoExposure {
            low_percent: 10.0,
            high_percent: 90.0,
            ..crate::AutoExposure::default()
        };
        let m = HistogramMarks::new(Some(&auto), Some(&h), Some(9.0), 8.5);
        assert_eq!(m.low, h.percentile_ev100(10.0));
        assert_eq!(m.high, h.percentile_ev100(90.0));
        assert!(m.low.unwrap() < m.high.unwrap(), "{m:?}");
        assert_eq!((m.target, m.ev100), (Some(9.0), 8.5));
        let manual = HistogramMarks::new(None, Some(&h), Some(9.0), 8.5);
        assert_eq!(
            manual,
            HistogramMarks {
                low: None,
                high: None,
                target: None,
                ev100: 8.5
            }
        );
    }
}
