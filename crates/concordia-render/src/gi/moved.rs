//! What moved lately in GI's scene: which probes relocate for it, and whether the volume catches
//! up with extra updates (M9 9.0b5, 9.10a1; bounded for scenes that never rest, M19).

use concordia_core::math::{IVec3, Vec3};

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

/// Bounds of geometry that moved, and for how long something has been moving.
#[derive(Debug, Default)]
pub(crate) struct Moved {
    /// Each bound with the updates it has left.
    bounds: Vec<(Bounds, u32)>,
    /// Frames in a row with something in `bounds`.
    busy: u32,
}

impl Moved {
    /// Takes this frame's changed bounds; returns every bound still to relocate for. Probes that
    /// update every `turns`th frame stay near a move that many times longer.
    pub(crate) fn frame(&mut self, changed: &[Bounds], turns: u32) -> Vec<Bounds> {
        let left = RELOCATE_UPDATES * turns.max(1);
        self.bounds.extend(changed.iter().map(|b| (*b, left)));
        self.busy = match self.bounds.is_empty() {
            true => 0,
            false => self.busy.saturating_add(1),
        };
        let now = self.bounds.iter().map(|(b, _)| *b).collect();
        self.bounds.retain_mut(|(_, left)| {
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
        self.bounds.clear();
    }
}

/// One bit per probe slot of `grid`: its grid point lies within one of `bounds` grown by a
/// spacing. Built once an update, so no ray or texel searches the bounds.
pub(super) fn near_mask(grid: &ProbeGrid, bounds: &[Bounds]) -> Vec<u32> {
    let counts = grid.counts;
    let mut mask = vec![0u32; counts.element_product().div_ceil(32) as usize];
    let origin = IVec3::from(origin_cell(grid));
    let within = grid.origin - origin.as_vec3() * grid.spacing;
    // The slots along `axis` whose grid points lie in [lo - spacing, hi + spacing].
    let slots = |axis: usize, lo: f32, hi: f32| -> Vec<u32> {
        (0..counts[axis] as i32)
            .map(|k| origin[axis] + k)
            .filter(|&cell| {
                let at = cell as f32 * grid.spacing + within[axis];
                at >= lo - grid.spacing && at <= hi + grid.spacing
            })
            .map(|cell| cell.rem_euclid(counts[axis] as i32) as u32)
            .collect()
    };
    for (lo, hi) in bounds {
        let [xs, ys, zs] = [0, 1, 2].map(|a| slots(a, lo[a], hi[a]));
        for z in &zs {
            for y in &ys {
                for x in &xs {
                    let slot = x + counts.x * (y + counts.y * z);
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

    /// One move is caught up with for as long as its probes relocate, then the volume rests.
    #[test]
    fn a_single_move_is_caught_up_with() {
        let mut moved = Moved::default();
        for frame in 0..RELOCATE_UPDATES {
            let changed: &[Bounds] = if frame == 0 { &[BOX] } else { &[] };
            assert_eq!(moved.frame(changed, 1), [BOX], "frame {frame}");
            assert!(moved.catches_up(), "frame {frame}");
        }
        assert!(moved.frame(&[], 1).is_empty());
        assert!(!moved.catches_up());
    }

    /// Probes that take turns still get every relocation a move asks for.
    #[test]
    fn turns_keep_a_move_longer() {
        let mut moved = Moved::default();
        moved.frame(&[BOX], 4);
        let more = (0..100)
            .take_while(|_| !moved.frame(&[], 4).is_empty())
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
                assert!(!moved.frame(&[BOX], 1).is_empty());
                moved.catches_up()
            })
            .count();
        assert_eq!(caught_up, CATCH_UP_FRAMES as usize);
        for _ in 0..RELOCATE_UPDATES {
            moved.frame(&[], 1);
        }
        moved.frame(&[BOX], 1);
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
}
