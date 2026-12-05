//! The atlas occupancy grid: one bit per texel, row bitsets with each row's longest free run, and first-fit placement of masks.

use std::collections::BTreeMap;

use crate::outline::{Mask, Rect};

/// A square atlas of texels, each free or taken.
#[derive(Debug, Clone)]
pub(crate) struct Occupancy {
    size: u32,
    words: usize,
    bits: Vec<u64>,
    longest_free: Vec<u32>,
    /// Per rectangle size `(width, height)`: no free rectangle of that size has its bottom row below this.
    floors: BTreeMap<(u32, u32), u32>,
}

impl Occupancy {
    /// An empty `size × size` atlas.
    pub(crate) fn new(size: u32) -> Self {
        let words = (size as usize).div_ceil(64);
        Self {
            size,
            words,
            bits: vec![0; words * size as usize],
            longest_free: vec![size; size as usize],
            floors: BTreeMap::new(),
        }
    }

    /// The first position of `mask`, rows bottom-up then columns left to right, with its row at most `max_y`.
    ///
    /// The search starts where the mask's core rectangle first fits (texels are only ever taken, so that bound only
    /// rises and is kept per rectangle size).
    pub(crate) fn first_fit(&mut self, mask: &Mask, max_y: u32) -> Option<(u32, u32)> {
        let h = mask.height();
        if mask.width > self.size || h > self.size || h == 0 {
            return None;
        }
        let last_y = (self.size - h).min(max_y);
        let core = mask.core;
        let floor = self.core_floor(core, last_y + core.y)?;
        self.scan(&Constraints::of(mask), floor.saturating_sub(core.y), last_y)
    }

    /// The lowest row a free `core`-sized rectangle starts on, searching no higher than `max_y`; cached per size.
    fn core_floor(&mut self, core: Rect, max_y: u32) -> Option<u32> {
        if core.width == 0 || core.height > self.size {
            return Some(0);
        }
        let key = (core.width, core.height);
        let from = self.known_floor(key);
        if from > max_y {
            return None;
        }
        let rect = Constraints::rectangle(core.width, core.height);
        let last = max_y.min(self.size - core.height);
        let found = self.scan(&rect, from, last);
        let floor = found.map_or(last + 1, |(_, y)| y);
        self.floors.insert(key, floor);
        found.map(|(_, y)| y)
    }

    /// The highest floor known for a rectangle no larger than `key` in either direction (a free `key` rectangle
    /// holds every smaller one).
    fn known_floor(&self, (width, height): (u32, u32)) -> u32 {
        self.floors
            .range(..=(width, u32::MAX))
            .filter(|&(&(_, h), _)| h <= height)
            .map(|(_, &floor)| floor)
            .max()
            .unwrap_or(0)
    }

    /// The first fit in rows `from..=last`, skipping past rows too full for any of the mask's rows.
    fn scan(&self, c: &Constraints, from: u32, last: u32) -> Option<(u32, u32)> {
        let mut y = from;
        while y <= last {
            match self.blocked_row(c, y) {
                Some(skip) => y += skip,
                None => {
                    if let Some(x) = self.slide(c, y) {
                        return Some((x, y));
                    }
                    y += 1;
                }
            }
        }
        None
    }

    /// `None` if every mask row's widest run fits its target row's longest free run; otherwise how far to move up.
    fn blocked_row(&self, c: &Constraints, y: u32) -> Option<u32> {
        let free = |r: u32| self.longest_free[(y + r) as usize];
        // A row narrower than every mask row's widest run can't hold any of them: move past the highest such row.
        if let Some(r) = c
            .widest
            .iter()
            .filter(|&&(r, _)| free(r) < c.narrowest)
            .map(|&(r, _)| r)
            .max()
        {
            return Some(r + 1);
        }
        c.widest.iter().any(|&(r, w)| free(r) < w).then_some(1)
    }

    /// Marks the mask's texels at `(x, y)` taken.
    pub(crate) fn commit(&mut self, mask: &Mask, x: u32, y: u32) {
        debug_assert!(x + mask.width <= self.size && y + mask.height() <= self.size);
        for (r, runs) in mask.rows.iter().enumerate() {
            let row = y as usize + r;
            for &(a, b) in runs {
                self.set_range(row, x + a, x + b);
            }
            self.longest_free[row] = self.longest_free_run(row);
        }
    }

    /// The leftmost `x` at which every run of the mask is free in row band `y`, by sliding right past each conflict.
    fn slide(&self, c: &Constraints, y: u32) -> Option<u32> {
        let n = c.runs.len();
        let (mut x, mut agree, mut i) = (0u32, 0usize, 0usize);
        while agree < n {
            let (r, a, b) = c.runs[i];
            let at = self.free_from((y + r) as usize, x + a, b - a)? - a;
            if at > x {
                x = at;
                agree = 1;
            } else {
                agree += 1;
            }
            i = (i + 1) % n;
        }
        Some(x)
    }

    /// The first `s ≥ start` with texels `[s, s + len)` of `row` all free and inside the atlas.
    fn free_from(&self, row: usize, start: u32, len: u32) -> Option<u32> {
        let mut s = start;
        loop {
            s = self.next(row, s, false)?;
            let end = s.checked_add(len).filter(|&e| e <= self.size)?;
            match self.next(row, s, true) {
                Some(taken) if taken < end => s = taken + 1,
                _ => return Some(s),
            }
        }
    }

    /// The first texel at or after `from` in `row` that is taken (`taken`) or free (`!taken`).
    fn next(&self, row: usize, from: u32, taken: bool) -> Option<u32> {
        if from >= self.size {
            return None;
        }
        let line = &self.bits[row * self.words..(row + 1) * self.words];
        let mut w = (from / 64) as usize;
        let mut word = if taken { line[w] } else { !line[w] } & (u64::MAX << (from % 64));
        loop {
            if word != 0 {
                let at = w as u32 * 64 + word.trailing_zeros();
                return (at < self.size).then_some(at);
            }
            w += 1;
            if w == self.words {
                return None;
            }
            word = if taken { line[w] } else { !line[w] };
        }
    }

    /// Marks texels `[a, b)` of `row` taken.
    fn set_range(&mut self, row: usize, a: u32, b: u32) {
        let line = &mut self.bits[row * self.words..(row + 1) * self.words];
        for t in a..b {
            line[(t / 64) as usize] |= 1 << (t % 64);
        }
    }

    /// The longest run of free texels in `row`.
    fn longest_free_run(&self, row: usize) -> u32 {
        let mut best = 0;
        let mut at = 0;
        while let Some(free) = self.next(row, at, false) {
            let end = self.next(row, free, true).unwrap_or(self.size);
            best = best.max(end - free);
            at = end;
        }
        best
    }
}

/// A mask's runs as placement constraints: `(row, start, end)`, widest first, each row's widest run, and the
/// narrowest of those.
struct Constraints {
    runs: Vec<(u32, u32, u32)>,
    widest: Vec<(u32, u32)>,
    narrowest: u32,
}

impl Constraints {
    fn of(mask: &Mask) -> Self {
        let mut runs: Vec<(u32, u32, u32)> = mask
            .rows
            .iter()
            .enumerate()
            .flat_map(|(r, rs)| rs.iter().map(move |&(a, b)| (r as u32, a, b)))
            .collect();
        runs.sort_by_key(|&(r, a, b)| (std::cmp::Reverse(b - a), r, a));
        let mut widest: Vec<(u32, u32)> = mask
            .rows
            .iter()
            .enumerate()
            .filter_map(|(r, rs)| rs.iter().map(|&(a, b)| b - a).max().map(|w| (r as u32, w)))
            .collect();
        widest.sort_by_key(|&(r, w)| (std::cmp::Reverse(w), r));
        let narrowest = widest.iter().map(|&(_, w)| w).min().unwrap_or(0);
        Self {
            runs,
            widest,
            narrowest,
        }
    }

    /// A full `width × height` rectangle.
    fn rectangle(width: u32, height: u32) -> Self {
        Self {
            runs: (0..height).map(|r| (r, 0, width)).collect(),
            widest: (0..height).map(|r| (r, width)).collect(),
            narrowest: width,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outline::chart_mask;

    fn square(side: u32) -> Mask {
        Mask::new(side, vec![vec![(0, side)]; side as usize], [0.0, 0.0])
    }

    #[test]
    fn masks_fill_bottom_up_then_left_to_right() {
        let mut grid = Occupancy::new(10);
        let m = square(4);
        let mut spots = Vec::new();
        while let Some((x, y)) = grid.first_fit(&m, u32::MAX) {
            grid.commit(&m, x, y);
            spots.push((x, y));
        }
        assert_eq!(spots, [(0, 0), (4, 0), (0, 4), (4, 4)]);
    }

    #[test]
    fn a_mask_goes_into_a_hole() {
        // A frame 9 wide with a 3 × 3 hole at (3, 3): a 3 × 3 square fits only there.
        let mut grid = Occupancy::new(9);
        let mut rows = vec![vec![(0, 9)]; 9];
        for row in &mut rows[3..6] {
            *row = vec![(0, 3), (6, 9)];
        }
        let frame = Mask::new(9, rows, [0.0, 0.0]);
        grid.commit(&frame, 0, 0);
        assert_eq!(grid.first_fit(&square(3), u32::MAX), Some((3, 3)));
        assert_eq!(grid.first_fit(&square(4), u32::MAX), None);
        assert_eq!(grid.first_fit(&square(3), 2), None);
    }

    #[test]
    fn a_mask_wider_than_the_atlas_does_not_fit() {
        let mut grid = Occupancy::new(8);
        let bar = |w: u32| Mask::new(w, vec![vec![(0, w)]], [0.0, 0.0]);
        assert_eq!(grid.first_fit(&bar(9), u32::MAX), None);
        assert_eq!(grid.first_fit(&bar(8), u32::MAX), Some((0, 0)));
    }

    #[test]
    fn a_taller_rectangle_s_floor_does_not_hold_back_a_shorter_one() {
        // A 5 × 2 block at the bottom left and a 4 × 1 block at (5, 3): a 1 × 5 bar first fits at row 2 (left), while
        // 1 × 1 and 2 × 1 still fit at (5, 0). Their floors may only be raised by rectangles no larger than them.
        let mut grid = Occupancy::new(9);
        let bar = |w: u32, h: u32| Mask::new(w, vec![vec![(0, w)]; h as usize], [0.0, 0.0]);
        grid.commit(&bar(5, 2), 0, 0);
        grid.commit(&bar(4, 1), 5, 3);
        assert_eq!(grid.first_fit(&bar(1, 5), u32::MAX), Some((0, 2)));
        assert_eq!(grid.first_fit(&square(1), u32::MAX), Some((5, 0)));
        assert_eq!(grid.first_fit(&bar(2, 1), u32::MAX), Some((5, 0)));
    }

    #[test]
    fn two_triangles_interlock() {
        // Two right triangles: the second, turned over, drops into the first's empty corner.
        let lower = chart_mask(&[[0.0, 0.0], [8.0, 0.0], [0.0, 8.0]], &[[0, 1, 2]], 4.0, 0);
        let upper = chart_mask(&[[8.0, 0.0], [8.0, 8.0], [0.0, 8.0]], &[[0, 1, 2]], 4.0, 0);
        let mut grid = Occupancy::new(40);
        let (x, y) = grid.first_fit(&lower, u32::MAX).unwrap();
        grid.commit(&lower, x, y);
        let (x, y) = grid.first_fit(&upper, u32::MAX).unwrap();
        // Stacked boxes would top out at 64 and not fit; interlocked, the shared diagonal costs a few texels.
        assert!(x + y <= 4, "{x} {y}");
    }

    #[test]
    fn longest_free_run_tracks_commits() {
        let mut grid = Occupancy::new(100);
        let bar = Mask::new(3, vec![vec![(0, 3)]], [0.0, 0.0]);
        grid.commit(&bar, 40, 0);
        assert_eq!(grid.longest_free[0], 57);
        assert_eq!(grid.longest_free[1], 100);
        assert_eq!(grid.free_from(0, 30, 20), Some(43));
        assert_eq!(grid.free_from(0, 90, 20), None);
    }
}
