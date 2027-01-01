//! Room for the shadow page draws: the GPU binning's pair lists start in proportion to the page
//! pool and grow when a frame wants more, since a dropped draw leaves a hole in a cached page.

/// Caster units' pairs per pool page, before growth.
const UNIT_PAIRS: u32 = 32;
/// Meshlets' pairs per pool page, before growth.
const MESHLET_PAIRS: u32 = 128;
/// The most the lists grow (times their first size).
const MAX_SCALE: u32 = 8;

/// How far the pair lists have grown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PairRoom {
    scale: u32,
}

impl Default for PairRoom {
    fn default() -> Self {
        Self { scale: 1 }
    }
}

impl PairRoom {
    /// Pairs of a caster unit list over a pool of `pool_pages`.
    pub(crate) fn units(self, pool_pages: u32) -> u32 {
        pool_pages.saturating_mul(UNIT_PAIRS * self.scale)
    }

    /// Pairs of a meshlet list over a pool of `pool_pages`.
    pub(crate) fn meshlets(self, pool_pages: u32) -> u32 {
        pool_pages.saturating_mul(MESHLET_PAIRS * self.scale)
    }

    /// Grows after a frame recorded with room `used` had a list that wanted `wanted` pairs and
    /// kept `kept`. True when it grew: what was drawn into the cache is then incomplete. Frames
    /// recorded before the last growth say nothing new.
    pub(crate) fn grow(&mut self, used: Self, (wanted, kept): (u64, u64)) -> bool {
        if used != *self || wanted <= kept {
            return false;
        }
        let times = wanted.div_ceil(kept.max(1)).min(u64::from(MAX_SCALE)) as u32;
        let scale = (self.scale * times).next_power_of_two().min(MAX_SCALE);
        let grew = scale > self.scale;
        self.scale = scale;
        grew
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_grows_to_what_was_wanted() {
        let mut room = PairRoom::default();
        let first = room;
        assert_eq!((room.units(64), room.meshlets(64)), (2048, 8192));
        assert!(!room.grow(first, (2048, 2048)), "everything fit");
        assert!(room.grow(first, (4700, 2048)));
        assert_eq!(room.units(64), 8192);
        assert!(!room.grow(first, (4700, 2048)), "a frame from before");
    }

    #[test]
    fn room_stops_at_its_limit() {
        let mut room = PairRoom::default();
        assert!(room.grow(room, (u64::MAX, 1)));
        assert_eq!(room.units(64), 2048 * MAX_SCALE);
        assert!(!room.grow(room, (u64::MAX, 1)), "no further");
    }
}
