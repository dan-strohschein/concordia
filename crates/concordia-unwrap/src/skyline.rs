//! Skyline bottom-left rectangle packing (Jylänki 2010, *A Thousand Ways to Pack the Bin*).

/// Where a rectangle went: its lower-left corner and whether it was turned 90°.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Placement {
    /// Left edge.
    pub x: u32,
    /// Bottom edge.
    pub y: u32,
    /// The rectangle was placed with width and height swapped.
    pub rotated: bool,
}

/// A horizontal skyline segment: `[x, x + width)` at height `y`.
#[derive(Debug, Clone, Copy)]
struct Segment {
    x: u32,
    y: u32,
    width: u32,
}

/// A fixed-size bin filled bottom-up along a skyline.
#[derive(Debug, Clone)]
pub(crate) struct Skyline {
    width: u32,
    height: u32,
    segments: Vec<Segment>,
}

impl Skyline {
    /// An empty `width × height` bin.
    pub(crate) fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            segments: vec![Segment { x: 0, y: 0, width }],
        }
    }

    /// Places a `w × h` rectangle (or `h × w`) at the lowest top edge, ties leftmost then unrotated.
    pub(crate) fn insert(&mut self, w: u32, h: u32) -> Option<Placement> {
        let upright = self.best_spot(w, h).map(|(i, y)| (y + h, i, y, false));
        let turned = (w != h)
            .then(|| self.best_spot(h, w).map(|(i, y)| (y + w, i, y, true)))
            .flatten();
        let (_, index, y, rotated) = match (upright, turned) {
            (Some(a), Some(b)) => {
                if (b.0, self.segments[b.1].x) < (a.0, self.segments[a.1].x) {
                    b
                } else {
                    a
                }
            }
            (a, b) => a.or(b)?,
        };
        let (pw, ph) = if rotated { (h, w) } else { (w, h) };
        let x = self.segments[index].x;
        self.place(index, x, y + ph, pw);
        Some(Placement { x, y, rotated })
    }

    /// The segment index and resting height with the lowest top edge for a `w × h` rectangle.
    fn best_spot(&self, w: u32, h: u32) -> Option<(usize, u32)> {
        let mut best: Option<(u32, u32, usize)> = None; // (top, x, index)
        for i in 0..self.segments.len() {
            if let Some(y) = self.rest_height(i, w)
                && y + h <= self.height
            {
                let key = (y + h, self.segments[i].x, i);
                if best.is_none_or(|b| (key.0, key.1) < (b.0, b.1)) {
                    best = Some(key);
                }
            }
        }
        best.map(|(top, _, i)| (i, top - h))
    }

    /// The height a `w`-wide rectangle rests at when its left edge is segment `i`'s, if it fits the width.
    fn rest_height(&self, i: usize, w: u32) -> Option<u32> {
        let x = self.segments[i].x;
        if x + w > self.width {
            return None;
        }
        let mut y = 0;
        let mut covered = 0;
        for s in &self.segments[i..] {
            if covered >= w {
                break;
            }
            y = y.max(s.y);
            covered = s.x + s.width - x;
        }
        Some(y)
    }

    /// Raises the skyline over `[x, x + w)` to `top`, starting at segment `index`.
    fn place(&mut self, index: usize, x: u32, top: u32, w: u32) {
        let end = x + w;
        let i = index;
        while i < self.segments.len() && self.segments[i].x < end {
            let s = self.segments[i];
            let s_end = s.x + s.width;
            if s_end <= end {
                self.segments.remove(i);
            } else {
                self.segments[i] = Segment {
                    x: end,
                    y: s.y,
                    width: s_end - end,
                };
                break;
            }
        }
        self.segments.insert(
            index,
            Segment {
                x,
                y: top,
                width: w,
            },
        );
        self.merge();
    }

    /// Joins neighbouring segments of equal height.
    fn merge(&mut self) {
        self.segments.dedup_by(|next, prev| {
            if prev.y == next.y {
                prev.width += next.width;
                true
            } else {
                false
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skyline_packs_without_overlap() {
        let mut sky = Skyline::new(64, 64);
        let mut placed: Vec<(u32, u32, u32, u32)> = Vec::new();
        for k in 0..60u32 {
            let (w, h) = (3 + (k * 7) % 11, 2 + (k * 5) % 9);
            let Some(p) = sky.insert(w, h) else { continue };
            let (w, h) = if p.rotated { (h, w) } else { (w, h) };
            assert!(p.x + w <= 64 && p.y + h <= 64);
            for &(x, y, pw, ph) in &placed {
                let apart = p.x + w <= x || x + pw <= p.x || p.y + h <= y || y + ph <= p.y;
                assert!(apart, "overlap at {p:?}");
            }
            placed.push((p.x, p.y, w, h));
        }
        assert!(placed.len() > 30);
    }

    #[test]
    fn a_rectangle_too_big_is_refused() {
        let mut sky = Skyline::new(10, 10);
        assert_eq!(sky.insert(11, 2), None);
        assert_eq!(
            sky.insert(10, 10),
            Some(Placement {
                x: 0,
                y: 0,
                rotated: false
            })
        );
        assert_eq!(sky.insert(1, 1), None);
    }

    #[test]
    fn a_tall_rectangle_is_turned_when_that_is_lower() {
        let mut sky = Skyline::new(10, 10);
        assert_eq!(
            sky.insert(2, 8),
            Some(Placement {
                x: 0,
                y: 0,
                rotated: true
            })
        );
    }

    fn sky(width: u32, height: u32, segments: &[(u32, u32, u32)]) -> Skyline {
        Skyline {
            width,
            height,
            segments: segments
                .iter()
                .map(|&(x, y, width)| Segment { x, y, width })
                .collect(),
        }
    }

    #[test]
    fn rest_height_stops_once_the_width_is_covered() {
        let s = sky(10, 20, &[(0, 0, 4), (4, 9, 6)]);
        assert_eq!(s.rest_height(0, 4), Some(0));
        assert_eq!(s.rest_height(0, 5), Some(9));
    }

    #[test]
    fn rest_height_is_the_highest_segment_under_the_width() {
        let s = sky(10, 20, &[(0, 5, 2), (2, 0, 8)]);
        assert_eq!(s.rest_height(0, 4), Some(5));
        assert_eq!(s.rest_height(1, 8), Some(0));
    }

    #[test]
    fn a_rectangle_may_reach_the_right_edge() {
        let s = sky(10, 20, &[(0, 0, 10)]);
        assert_eq!(s.rest_height(0, 10), Some(0));
        assert_eq!(s.rest_height(0, 11), None);
    }

    #[test]
    fn the_lowest_top_wins_over_the_first_fit() {
        let mut s = sky(10, 20, &[(0, 5, 5), (5, 0, 5)]);
        assert_eq!(
            s.insert(2, 2),
            Some(Placement {
                x: 5,
                y: 0,
                rotated: false
            })
        );
    }

    #[test]
    fn a_tie_between_upright_and_turned_stays_upright() {
        // Upright 2 × 4 at x 0 tops out at 4; turned 4 × 2 rests on the step at 2 and also tops at 4.
        let mut s = sky(10, 20, &[(0, 0, 2), (2, 2, 8)]);
        assert_eq!(
            s.insert(2, 4),
            Some(Placement {
                x: 0,
                y: 0,
                rotated: false
            })
        );
    }

    #[test]
    fn equal_neighbours_merge_into_one_segment() {
        let mut s = Skyline::new(10, 10);
        s.insert(5, 2).unwrap();
        s.insert(5, 2).unwrap();
        assert_eq!(s.segments.len(), 1);
        assert_eq!(
            (s.segments[0].x, s.segments[0].y, s.segments[0].width),
            (0, 2, 10)
        );
    }
}
