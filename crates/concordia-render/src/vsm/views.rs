//! Virtual shadow maps' views (M10 10.6, S8): each view drawn keeps its own page table, cache key,
//! clipmap origins and local-light slots over the shared physical pool, up to `[render.vsm] views`;
//! a view beyond them takes the least recently drawn view's slot.

use concordia_core::math::{IVec2, Vec4};
use concordia_rhi::Device;

use super::cache::{CacheReset, CacheState};
use super::gpu::PageStore;
use super::local::LocalSlots;

/// Stale spheres a view not being drawn queues before it gives its cache up instead.
pub(crate) const MAX_PENDING: usize = 65_536;

/// One view's slot: what its pages depend on and the invalidations it missed while not drawn.
#[derive(Default)]
pub(crate) struct ViewSlot {
    /// The view it holds.
    pub(crate) id: u64,
    /// The VSM frame it was last drawn in.
    last: u64,
    /// Its page table.
    pub(crate) table: PageStore,
    /// Its cache key and pending reset.
    pub(crate) cache: CacheState,
    /// Each level's origin at its last frame.
    pub(crate) origins: Vec<IVec2>,
    /// Its local lights' slots (4.7c).
    pub(crate) locals: LocalSlots,
    /// Spheres gone stale while other views were drawn, for its next frame.
    pending: Vec<Vec4>,
}

impl ViewSlot {
    /// A slot for view `id` drawn at `frame`, cleared at its first frame for `why` (`None`: the
    /// cache's own first reset).
    fn new(id: u64, frame: u64, why: Option<CacheReset>) -> Self {
        let mut slot = Self {
            id,
            last: frame,
            ..Self::default()
        };
        if let Some(why) = why {
            slot.cache.reset(why);
        }
        slot
    }

    /// Takes the stale spheres queued for this view.
    pub(crate) fn take_pending(&mut self) -> Vec<Vec4> {
        std::mem::take(&mut self.pending)
    }

    /// Queues `spheres` for its next frame; past [`MAX_PENDING`] it clears its cache instead.
    fn queue(&mut self, spheres: &[Vec4]) {
        if self.pending.len() + spheres.len() > MAX_PENDING {
            self.pending = Vec::new();
            self.cache.reset(CacheReset::View);
        } else {
            self.pending.extend_from_slice(spheres);
        }
    }
}

/// Which slot a frame's view got.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Selected {
    /// The slot's index (its owner words' view bits).
    pub(crate) slot: usize,
    /// The view held no slot; it took the least recently drawn view's.
    pub(crate) took: bool,
}

/// The views' slots, least recently drawn first to go.
#[derive(Default)]
pub(crate) struct ViewTables {
    slots: Vec<ViewSlot>,
    frame: u64,
}

impl ViewTables {
    /// Starts a VSM frame for view `id` with room for `capacity` (≥ 1) views: its slot, made or
    /// taken from the least recently drawn view when it has none.
    pub(crate) fn select(&mut self, id: u64, capacity: usize) -> Selected {
        debug_assert!(capacity >= 1, "no view slots");
        self.frame += 1;
        let frame = self.frame;
        if let Some(slot) = self.slots.iter().position(|s| s.id == id) {
            self.slots[slot].last = frame;
            return Selected { slot, took: false };
        }
        if self.slots.len() < capacity.max(1) {
            self.slots.push(ViewSlot::new(id, frame, None));
            return Selected {
                slot: self.slots.len() - 1,
                took: false,
            };
        }
        let slot = self.least_recent();
        let old = std::mem::replace(
            &mut self.slots[slot],
            ViewSlot::new(id, frame, Some(CacheReset::View)),
        );
        self.slots[slot].table = old.table; // its buffer is reused (and cleared)
        Selected { slot, took: true }
    }

    /// The slot drawn longest ago.
    fn least_recent(&self) -> usize {
        (0..self.slots.len())
            .min_by_key(|&i| self.slots[i].last)
            .unwrap_or(0)
    }

    /// Slot `slot`.
    pub(crate) fn slot(&mut self, slot: usize) -> &mut ViewSlot {
        &mut self.slots[slot]
    }

    /// Queues this frame's stale spheres for every view but `drawn`.
    pub(crate) fn queue_stale(&mut self, drawn: usize, spheres: &[Vec4]) {
        if spheres.is_empty() {
            return;
        }
        self.slots
            .iter_mut()
            .enumerate()
            .filter(|(i, _)| *i != drawn)
            .for_each(|(_, s)| s.queue(spheres));
    }

    /// Clears every view's cache at its next frame for `why`.
    pub(crate) fn reset_all(&mut self, why: CacheReset) {
        self.slots.iter_mut().for_each(|s| {
            s.pending.clear();
            s.cache.reset(why);
        });
    }

    /// Per slot: its table and the frames since it was drawn (at most 255).
    pub(crate) fn rows(&self) -> Vec<(Option<concordia_rhi::Buffer>, u32)> {
        self.slots
            .iter()
            .map(|s| (s.table.buffer(), (self.frame - s.last).min(255) as u32))
            .collect()
    }

    /// Slots held.
    pub(crate) fn len(&self) -> usize {
        self.slots.len()
    }

    /// Why the cache of the view drawn last was last cleared.
    pub(crate) fn last_reset(&self) -> Option<CacheReset> {
        self.slots
            .iter()
            .max_by_key(|s| s.last)
            .and_then(|s| s.cache.last_reset())
    }

    /// Drops every slot (their tables freed; the owners must be cleared too).
    pub(crate) fn clear(&mut self, device: &dyn Device) {
        self.slots
            .drain(..)
            .for_each(|mut s| s.table.destroy(device));
    }
}

#[cfg(test)]
mod tests {
    use super::super::cache::CacheKey;
    use super::*;

    fn key(view: u64) -> CacheKey {
        CacheKey {
            view,
            light_dir: concordia_core::math::Vec3::NEG_Y,
            levels: 16,
            pool_pages: 4096,
            depth: (-10.0, 10.0),
        }
    }

    #[test]
    fn views_get_slots_until_full_then_take_the_least_recent() {
        let mut v = ViewTables::default();
        assert_eq!(
            v.select(10, 2),
            Selected {
                slot: 0,
                took: false
            }
        );
        assert_eq!(
            v.select(20, 2),
            Selected {
                slot: 1,
                took: false
            }
        );
        assert_eq!(
            v.select(10, 2),
            Selected {
                slot: 0,
                took: false
            }
        );
        // 20 was drawn longest ago: 30 takes its slot.
        assert_eq!(
            v.select(30, 2),
            Selected {
                slot: 1,
                took: true
            }
        );
        assert_eq!(v.len(), 2);
        // 10 is now the least recent.
        assert_eq!(
            v.select(20, 2),
            Selected {
                slot: 0,
                took: true
            }
        );
        assert_eq!(v.rows(), vec![(None, 0), (None, 1)]);
    }

    #[test]
    fn a_taken_slot_resets_for_view_and_others_queue_stale_spheres() {
        let mut v = ViewTables::default();
        v.select(1, 1);
        let sphere = [Vec4::new(1.0, 2.0, 3.0, 0.5)];
        v.queue_stale(0, &sphere);
        assert!(
            v.slot(0).take_pending().is_empty(),
            "the drawn view takes none"
        );
        assert!(v.select(2, 1).took);
        assert_eq!(v.slot(0).cache.begin(key(2), true), Some(CacheReset::View));
        v.select(3, 2);
        v.queue_stale(1, &sphere);
        assert_eq!(v.slot(0).take_pending(), sphere.to_vec());
    }

    #[test]
    fn too_many_queued_spheres_clear_the_view_instead() {
        let mut v = ViewTables::default();
        v.select(1, 2);
        v.slot(0).cache.begin(key(1), true);
        v.select(2, 2);
        v.queue_stale(1, &vec![Vec4::ONE; MAX_PENDING]);
        v.queue_stale(1, &[Vec4::ONE]);
        assert!(v.slot(0).take_pending().is_empty());
        assert_eq!(v.slot(0).cache.begin(key(1), true), Some(CacheReset::View));
    }
}
