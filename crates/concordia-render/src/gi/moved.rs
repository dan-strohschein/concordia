//! What moved lately in GI's scene: which probes relocate for it, and whether the volume catches
//! up with extra updates (M9 9.0b5, 9.10a1; bounded for scenes that never rest, M19).

use concordia_core::math::{IVec3, Vec3};
use concordia_core::quick_hash::QuickMap;

use super::ProbeGrid;
use super::gpu::origin_cell;

/// World bounds (min, max).
pub(crate) type Bounds = (Vec3, Vec3);

/// Updates that relocate the probes near geometry that moved: relocation reads one update's
/// rotated rays, so a few in a row settle the offsets.
const RELOCATE_UPDATES: u32 = 8;
/// Frames of unbroken motion the volume catches up for (twice a single move's): a door opening is
/// followed at once, while a crowd that never stops costs one update a frame.
const CATCH_UP_FRAMES: u32 = 2 * RELOCATE_UPDATES;

/// Moves further than this many cells outside the grid don't matter to it: probes that scroll in from
/// there are fresh, and those relocate by themselves.
const SCROLL_CELLS: i32 = 8;

/// Bounds of geometry that moved, and for how long something has been moving.
#[derive(Debug, Default)]
pub(crate) struct Moved {
    /// The probe cells near each move, with the updates they have left. A crowd's boxes reach the
    /// same cells frame after frame, so there are far fewer of these than moves.
    near: QuickMap<CellBox, u32>,
    /// Frames in a row with something in `near`.
    busy: u32,
}

impl Moved {
    /// Takes this frame's changed bounds; returns bounds near the same probes of `grid` as every
    /// one still to relocate for. Probes that update every `turns`th frame stay near a move that
    /// many times longer.
    pub(crate) fn frame(
        &mut self,
        changed: &[Bounds],
        turns: u32,
        grid: &ProbeGrid,
    ) -> Vec<Bounds> {
        let left = RELOCATE_UPDATES * turns.max(1);
        let lattice = Lattice::of(grid);
        let origin = IVec3::from(origin_cell(grid));
        let (first, last) = (
            origin - SCROLL_CELLS,
            origin + grid.counts.as_ivec3() + SCROLL_CELLS,
        );
        let near = concordia_core::wide::filter_map(changed.len(), |i| {
            let cells = lattice.near(&changed[i])?;
            (cells.0.cmple(last).all() && cells.1.cmpge(first).all()).then_some(cells)
        });
        self.near
            .extend(near.into_iter().map(|cells| (cells, left)));
        self.busy = match self.near.is_empty() {
            true => 0,
            false => self.busy.saturating_add(1),
        };
        let now = self.near.keys().map(|c| lattice.bounds(c)).collect();
        self.near.retain(|_, left| {
            *left -= 1;
            *left > 0
        });
        now
    }

    /// Whether this frame's light should catch up with a move (faster blend, extra updates).
    pub(crate) fn catches_up(&self) -> bool {
        (1..=CATCH_UP_FRAMES).contains(&self.busy)
    }

    /// Forgets every bound (a warm-up relocates every probe).
    pub(crate) fn clear(&mut self) {
        self.near.clear();
    }
}

/// Where a move may matter to the probes of `grid`, soon after too.
pub(super) fn region(grid: &ProbeGrid) -> Bounds {
    let margin = grid.spacing * SCROLL_CELLS as f32;
    let size = grid.counts.as_vec3() * grid.spacing;
    (grid.origin - margin, grid.origin + size + margin)
}

/// World cells from the first to the last (both included).
type CellBox = (IVec3, IVec3);

/// Where a grid's points lie: cell `c`'s at `c * spacing + within`, whatever the grid's scroll.
struct Lattice {
    spacing: f32,
    within: Vec3,
}

impl Lattice {
    fn of(grid: &ProbeGrid) -> Self {
        let origin = IVec3::from(origin_cell(grid));
        Self {
            spacing: grid.spacing,
            within: grid.origin - origin.as_vec3() * grid.spacing,
        }
    }

    /// The cells whose grid points lie within `bounds` grown by a spacing (`None`: none do).
    fn near(&self, (lo, hi): &Bounds) -> Option<CellBox> {
        if lo.is_nan() || hi.is_nan() {
            return None;
        }
        let (lo, hi) = (*lo - self.spacing, *hi + self.spacing);
        let point = |c: IVec3| c.as_vec3() * self.spacing + self.within;
        let cell = |p: Vec3| ((p - self.within) / self.spacing).round().as_ivec3();
        // The nearest cell to each end is the one wanted or its neighbour.
        let (first, last) = (cell(lo), cell(hi));
        let first = first.saturating_add(IVec3::from(point(first).cmplt(lo)));
        let last = last.saturating_sub(IVec3::from(point(last).cmpgt(hi)));
        first.cmple(last).all().then_some((first, last))
    }

    /// Bounds only `cells` are near, half a spacing clear of the next ones.
    fn bounds(&self, (first, last): &CellBox) -> Bounds {
        let point = |c: &IVec3, off: f32| (c.as_vec3() + off) * self.spacing + self.within;
        (point(first, 0.5), point(last, -0.5))
    }
}

/// One bit per probe slot of `grid`: its grid point lies within one of `bounds` grown by a
/// spacing. Built once an update, so no ray or texel searches the bounds.
pub(super) fn near_mask(grid: &ProbeGrid, bounds: &[Bounds]) -> Vec<u32> {
    let counts = grid.counts.as_ivec3();
    let mut mask = vec![0u32; grid.counts.element_product().div_ceil(32) as usize];
    let origin = IVec3::from(origin_cell(grid));
    let lattice = Lattice::of(grid);
    for (first, last) in bounds.iter().filter_map(|b| lattice.near(b)) {
        let (first, last) = (first.max(origin), last.min(origin + counts - 1));
        for z in (first.z..=last.z).map(|z| z.rem_euclid(counts.z)) {
            for y in (first.y..=last.y).map(|y| y.rem_euclid(counts.y)) {
                let row = counts.x * (y + counts.y * z);
                for x in first.x..=last.x {
                    let slot = (row + x.rem_euclid(counts.x)) as u32;
                    mask[(slot / 32) as usize] |= 1 << (slot % 32);
                }
            }
        }
    }
    mask
}

#[cfg(test)]
mod tests {
    use super::*;
    use concordia_core::math::UVec3;

    const BOX: Bounds = (Vec3::ZERO, Vec3::ONE);
    const GRID: ProbeGrid = ProbeGrid {
        origin: Vec3::new(-4.0, -4.0, -4.0),
        counts: UVec3::splat(8),
        spacing: 1.0,
    };

    /// One move is caught up with for as long as its probes relocate, then the volume rests.
    #[test]
    fn a_single_move_is_caught_up_with() {
        let mut moved = Moved::default();
        for frame in 0..RELOCATE_UPDATES {
            let changed: &[Bounds] = if frame == 0 { &[BOX] } else { &[] };
            let near = moved.frame(changed, 1, &GRID);
            assert_eq!(
                near_mask(&GRID, &near),
                near_mask(&GRID, &[BOX]),
                "frame {frame}"
            );
            assert!(moved.catches_up(), "frame {frame}");
        }
        assert!(moved.frame(&[], 1, &GRID).is_empty());
        assert!(!moved.catches_up());
    }

    /// Probes that take turns still get every relocation a move asks for.
    #[test]
    fn turns_keep_a_move_longer() {
        let mut moved = Moved::default();
        moved.frame(&[BOX], 4, &GRID);
        let more = (0..100)
            .take_while(|_| !moved.frame(&[], 4, &GRID).is_empty())
            .count();
        assert_eq!(more + 1, 4 * RELOCATE_UPDATES as usize);
    }

    /// Motion that never stops keeps relocating probes, but stops costing extra updates; after a
    /// rest the next move is caught up with again.
    #[test]
    fn unending_motion_stops_catching_up() {
        let mut moved = Moved::default();
        let caught_up = (0..600)
            .filter(|_| {
                assert!(!moved.frame(&[BOX], 1, &GRID).is_empty());
                moved.catches_up()
            })
            .count();
        assert_eq!(caught_up, CATCH_UP_FRAMES as usize);
        for _ in 0..RELOCATE_UPDATES {
            moved.frame(&[], 1, &GRID);
        }
        moved.frame(&[BOX], 1, &GRID);
        assert!(moved.catches_up());
    }

    /// The mask holds exactly the probes a search through the bounds finds, on a scrolled lattice
    /// whose origin sits off the cells.
    #[test]
    fn the_mask_matches_a_search_through_the_bounds() {
        let grid = ProbeGrid {
            origin: Vec3::new(-7.3, 0.2, 11.9),
            counts: UVec3::new(7, 5, 6),
            spacing: 0.5,
        };
        let bounds = [
            (Vec3::new(-6.4, 0.9, 12.7), Vec3::new(-6.1, 1.0, 13.0)),
            (Vec3::new(-90.0, 0.0, 0.0), Vec3::new(-80.0, 1.0, 1.0)),
            (Vec3::new(-5.0, -9.0, 14.0), Vec3::new(9.0, 0.1, 99.0)),
        ];
        let mask = near_mask(&grid, &bounds);
        let origin = IVec3::from(origin_cell(&grid));
        let (mut near, counts) = (0, grid.counts.as_ivec3());
        for z in 0..counts.z {
            for y in 0..counts.y {
                for x in 0..counts.x {
                    let cell = origin + IVec3::new(x, y, z);
                    let point = cell.as_vec3() * grid.spacing + grid.origin
                        - origin.as_vec3() * grid.spacing;
                    let expected = bounds.iter().any(|(lo, hi)| {
                        point.cmpge(*lo - grid.spacing).all()
                            && point.cmple(*hi + grid.spacing).all()
                    });
                    let s = cell.rem_euclid(counts).as_uvec3();
                    let slot = s.x + grid.counts.x * (s.y + grid.counts.y * s.z);
                    let got = mask[(slot / 32) as usize] >> (slot % 32) & 1 == 1;
                    assert_eq!(got, expected, "cell {cell}");
                    near += u32::from(got);
                }
            }
        }
        assert!((1..grid.counts.element_product()).contains(&near), "{near}");
    }

    /// A walking crowd's moves are kept as the few cells they reach, near exactly the probes the
    /// moves themselves are, also once the lattice has scrolled.
    #[test]
    fn a_crowds_moves_merge_without_changing_the_mask() {
        let mut grid = ProbeGrid {
            origin: Vec3::new(-7.3, 0.2, 11.9),
            counts: UVec3::new(24, 8, 24),
            spacing: 0.3,
        };
        let (mut moved, mut all) = (Moved::default(), Vec::new());
        for frame in 0..RELOCATE_UPDATES {
            let walkers = (0..200).map(|w| {
                let (w, step) = (w as f32, frame as f32 * 0.015);
                let at = Vec3::new(-7.5 + w * 0.037 + step, 0.1, 11.0 + (w * 0.61) % 7.0);
                (at, at + Vec3::new(0.5, 1.8, 0.5))
            });
            let changed: Vec<Bounds> = walkers.collect();
            all.extend_from_slice(&changed);
            grid.origin.x += if frame == 5 { 0.6 } else { 0.0 };
            let near = moved.frame(&changed, 1, &grid);
            assert!(near.len() <= all.len(), "{} of {}", near.len(), all.len());
            assert_eq!(
                near_mask(&grid, &near),
                near_mask(&grid, &all),
                "frame {frame}"
            );
        }
        let kept = moved.near.len();
        assert!(kept * 3 < all.len(), "{kept} of {}", all.len());
    }
}
