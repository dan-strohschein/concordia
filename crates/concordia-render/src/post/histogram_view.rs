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

/// The panel's rectangle in pixels: `[left, top, right, bottom]`.
pub(crate) type Panel = [f32; 4];

/// The panel along the bottom of a `width` × `height` image.
pub(crate) fn panel((width, height): (f32, f32)) -> Panel {
    let _ = (width, height);
    [0.0; 4]
}

/// Where `ev100` falls across `panel` (clamped to the histogram's range).
pub(crate) fn ev_x(panel: Panel, ev100: f32) -> f32 {
    let _ = (panel, ev100);
    0.0
}

/// The view's triangles (overlay vertices) for an image of `size`: the panel, a bar per weighed
/// bin of `histogram` (none under Manual) and a line per mark.
pub(crate) fn triangles(
    histogram: Option<&Histogram>,
    marks: &HistogramMarks,
    size: (f32, f32),
) -> Vec<f32> {
    let _ = (
        histogram,
        marks,
        size,
        BINS,
        EV100_OFFSET,
        LOG2_MAX,
        LOG2_MIN,
    );
    Vec::new()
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
    }
}
