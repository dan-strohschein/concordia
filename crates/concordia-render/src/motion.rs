//! Last frame's transforms, for motion vectors (M4 4.3b2): each drawn entity's world matrix and
//! the camera's view-projection. Anything without a previous frame (the first frame, an entity not
//! drawn last frame, everything after `reset`) moves by nothing.

use std::collections::HashMap;
use std::sync::OnceLock;

use concordia_core::id::EntityId;
use concordia_core::math::Mat4;

/// A drawn thing: its entity and, for an instanced mesh's draw, its instance (M21 21.11).
pub(crate) type DrawKey = (EntityId, Option<u32>);

/// What the previous frame drew, by entity, and how it saw it.
#[derive(Debug, Default)]
pub(crate) struct MotionHistory {
    /// In draw order, so a draw is most often where it was.
    worlds: Vec<(DrawKey, Mat4)>,
    /// `worlds` by key, made when a draw isn't where it was.
    by_key: OnceLock<HashMap<DrawKey, Mat4>>,
    /// The frame before's list, reused for the next.
    spare: Vec<(DrawKey, Mat4)>,
    /// Joint palettes by pose owner.
    palettes: HashMap<EntityId, Vec<Mat4>>,
    view_proj: Option<Mat4>,
    /// The simulated time (World Position Offset, M21 21.13).
    time: Option<f32>,
    /// Each garment's simulation positions, hashed (`None`: no frame since the start or a reset).
    garments: Option<HashMap<DrawKey, u64>>,
}

impl MotionHistory {
    /// The world matrix of `key`, this frame's draw `item`, last frame; `current` if it wasn't
    /// drawn then.
    pub(crate) fn previous_world(&self, item: usize, key: DrawKey, current: &Mat4) -> Mat4 {
        match self.worlds.get(item) {
            Some((same, world)) if *same == key => *world,
            _ => {
                let by_key = || self.worlds.iter().copied().collect();
                let worlds = self.by_key.get_or_init(by_key);
                worlds.get(&key).copied().unwrap_or(*current)
            }
        }
    }

    /// The joint palette pose owner `entity` had last frame, if it was drawn then.
    pub(crate) fn previous_palette(&self, entity: EntityId) -> Option<&[Mat4]> {
        self.palettes.get(&entity).map(Vec::as_slice)
    }

    /// The camera's view-projection last frame, or `current` on the first frame.
    pub(crate) fn previous_view_proj(&self, current: &Mat4) -> Mat4 {
        self.view_proj.unwrap_or(*current)
    }

    /// The simulated time last frame, or `current` on the first frame (M21 21.13).
    pub(crate) fn previous_time(&self, current: f32) -> f32 {
        self.time.unwrap_or(current)
    }

    /// Makes `time` last frame's; returns whether it differs from it (false without one).
    pub(crate) fn advance_time(&mut self, time: f32) -> bool {
        let ticked = self.time.is_some_and(|before| before != time);
        self.time = Some(time);
        ticked
    }

    /// Makes `garments`' position hashes last frame's; returns whether any garment moved, came or
    /// went since (false without a previous frame).
    pub(crate) fn advance_garments(
        &mut self,
        garments: impl IntoIterator<Item = (DrawKey, u64)>,
    ) -> bool {
        let now: HashMap<_, _> = garments.into_iter().collect();
        let moved = self.garments.as_ref().is_some_and(|before| *before != now);
        self.garments = Some(now);
        moved
    }

    /// Makes this frame's `draws` draws' worlds (`world` gives each, in draw order), `palettes` and `view_proj` the previous frame's (entities not
    /// drawn now are forgotten); returns whether any differ from the previous frame's (false
    /// without one).
    pub(crate) fn advance(
        &mut self,
        (draws, world): (usize, impl Fn(usize) -> (DrawKey, Mat4) + Sync + Send),
        palettes: impl IntoIterator<Item = (EntityId, Vec<Mat4>)>,
        view_proj: Mat4,
    ) -> bool {
        let palettes: HashMap<_, _> = palettes.into_iter().collect();
        let mut now = std::mem::take(&mut self.spare);
        concordia_core::wide::fill(&mut now, draws, world);
        let moved = self.view_proj.is_some_and(|before| {
            let was = &self.worlds;
            let still = was.len() == now.len()
                && concordia_core::wide::all(now.len(), |i| was[i] == now[i]);
            before != view_proj || !still || self.palettes != palettes
        });
        self.palettes = palettes;
        self.spare = std::mem::replace(&mut self.worlds, now);
        self.by_key.take();
        self.view_proj = Some(view_proj);
        moved
    }

    /// Forgets everything: the next frame has no motion (camera cuts, scene loads).
    pub(crate) fn reset(&mut self) {
        self.worlds.clear();
        self.by_key.take();
        self.palettes.clear();
        self.view_proj = None;
        self.time = None;
        self.garments = None;
    }
}

/// `Rg16Float` texels (two little-endian halves each) as `f32` pairs.
pub(crate) fn decode_rg16f(bytes: &[u8]) -> Vec<[f32; 2]> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|t| {
            let half = |lo: u8, hi: u8| half_to_f32(u16::from_le_bytes([lo, hi]));
            [half(t[0], t[1]), half(t[2], t[3])]
        })
        .collect()
}

/// An IEEE 754 half as `f32` (exact: every half is an `f32`).
pub(crate) fn half_to_f32(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exponent = i32::from((h >> 10) & 0x1f);
    let mantissa = f32::from(h & 0x3ff);
    sign * match exponent {
        0 => mantissa * 2f32.powi(-24),
        31 if mantissa == 0.0 => f32::INFINITY,
        31 => f32::NAN,
        e => (1.0 + mantissa / 1024.0) * 2f32.powi(e - 15),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use concordia_core::math::Vec3;

    /// The `n`th id of a fixed sequence (the same `n` gives the same id).
    fn id(n: usize) -> EntityId {
        use concordia_core::id::{DeterministicIdGen, IdSource};
        let mut ids = DeterministicIdGen::new(7);
        let all: Vec<EntityId> = (0..=n).map(|_| ids.next_id().unwrap()).collect();
        all[n]
    }

    fn key(n: usize) -> DrawKey {
        (id(n), None)
    }

    /// Draws given as a list.
    fn listed(draws: &[(DrawKey, Mat4)]) -> (usize, impl Fn(usize) -> (DrawKey, Mat4) + Sync) {
        (draws.len(), |i| draws[i])
    }

    fn at(x: f32) -> Mat4 {
        Mat4::from_translation(Vec3::new(x, 0.0, 0.0))
    }

    #[test]
    fn instances_of_one_entity_keep_their_own_previous_worlds() {
        let mut h = MotionHistory::default();
        h.advance(
            listed(&[((id(1), Some(0)), at(1.0)), ((id(1), Some(1)), at(2.0))]),
            [],
            at(0.0),
        );
        assert_eq!(h.previous_world(0, (id(1), Some(0)), &at(9.0)), at(1.0));
        assert_eq!(h.previous_world(0, (id(1), Some(1)), &at(9.0)), at(2.0));
        assert_eq!(
            h.previous_world(0, (id(1), None), &at(9.0)),
            at(9.0),
            "not the entity's"
        );
    }

    #[test]
    fn a_garment_moves_only_when_its_positions_change() {
        let mut h = MotionHistory::default();
        assert!(!h.advance_garments([(key(1), 7)]), "first frame");
        assert!(!h.advance_garments([(key(1), 7)]), "at rest");
        assert!(h.advance_garments([(key(1), 8)]), "moved");
        assert!(h.advance_garments([(key(1), 8), (key(2), 3)]), "one came");
        assert!(h.advance_garments([(key(2), 3)]), "one went");
        h.reset();
        assert!(!h.advance_garments([(key(1), 9)]), "after a reset");
    }

    #[test]
    fn motion_history_keeps_previous_worlds_by_entity() {
        let mut h = MotionHistory::default();
        assert_eq!(
            h.previous_world(0, key(1), &at(5.0)),
            at(5.0),
            "first frame"
        );
        h.advance(listed(&[(key(1), at(1.0)), (key(2), at(2.0))]), [], at(9.0));
        assert_eq!(h.previous_world(0, key(1), &at(5.0)), at(1.0));
        assert_eq!(h.previous_world(0, key(2), &at(5.0)), at(2.0));
        assert_eq!(h.previous_world(0, key(3), &at(5.0)), at(5.0), "new entity");
        assert_eq!(h.previous_view_proj(&at(7.0)), at(9.0));
    }

    #[test]
    fn entities_missing_a_frame_start_without_history() {
        let mut h = MotionHistory::default();
        h.advance(listed(&[(key(1), at(1.0)), (key(2), at(2.0))]), [], at(0.0));
        h.advance(listed(&[(key(2), at(3.0))]), [], at(0.0));
        assert_eq!(
            h.previous_world(0, key(1), &at(5.0)),
            at(5.0),
            "not drawn last frame"
        );
        assert_eq!(h.previous_world(0, key(2), &at(5.0)), at(3.0));
    }

    #[test]
    fn first_frame_and_reset_have_no_history() {
        let mut h = MotionHistory::default();
        assert_eq!(h.previous_view_proj(&at(7.0)), at(7.0), "first frame");
        h.advance(
            listed(&[(key(1), at(1.0))]),
            [(id(1), vec![at(2.0)])],
            at(9.0),
        );
        h.reset();
        assert_eq!(h.previous_world(0, key(1), &at(5.0)), at(5.0));
        assert_eq!(h.previous_palette(id(1)), None);
        assert_eq!(h.previous_view_proj(&at(7.0)), at(7.0));
    }

    #[test]
    fn previous_palettes_follow_their_pose_owner() {
        let mut h = MotionHistory::default();
        assert_eq!(h.previous_palette(id(1)), None, "first frame");
        h.advance(listed(&[]), [(id(1), vec![at(1.0), at(2.0)])], at(0.0));
        assert_eq!(h.previous_palette(id(1)), Some(&[at(1.0), at(2.0)][..]));
        assert_eq!(h.previous_palette(id(2)), None);
        h.advance(listed(&[]), [(id(2), vec![at(3.0)])], at(0.0));
        assert_eq!(h.previous_palette(id(1)), None, "not posed last frame");
    }

    #[test]
    fn advance_reports_whether_anything_moved() {
        let mut h = MotionHistory::default();
        let posed = || [(id(3), vec![at(1.0)])];
        assert!(
            !h.advance(listed(&[(key(1), at(1.0))]), posed(), at(9.0)),
            "first frame"
        );
        assert!(
            !h.advance(listed(&[(key(1), at(1.0))]), posed(), at(9.0)),
            "still"
        );
        assert!(
            h.advance(listed(&[(key(1), at(2.0))]), posed(), at(9.0)),
            "a world"
        );
        assert!(
            h.advance(
                listed(&[(key(1), at(2.0))]),
                [(id(3), vec![at(2.0)])],
                at(9.0)
            ),
            "a palette"
        );
        h.advance(listed(&[(key(1), at(2.0))]), posed(), at(9.0));
        assert!(
            !h.advance(listed(&[(key(1), at(2.0))]), posed(), at(9.0)),
            "still again"
        );
        assert!(
            h.advance(listed(&[(key(1), at(2.0))]), posed(), at(8.0)),
            "only the camera"
        );
        assert!(
            h.advance(
                listed(&[(key(1), at(2.0)), (key(2), at(0.0))]),
                posed(),
                at(8.0)
            ),
            "an entity appeared"
        );
        assert!(
            h.advance(listed(&[(key(1), at(2.0))]), posed(), at(8.0)),
            "one left"
        );
        h.reset();
        assert!(
            !h.advance(listed(&[(key(1), at(5.0))]), posed(), at(1.0)),
            "after reset"
        );
    }

    #[test]
    fn halves_decode_exactly() {
        let bytes = [
            0x00, 0x38, 0x00, 0xB4, 0x00, 0x00, 0x00, 0x80, 0x01, 0x00, 0xFF, 0x7B,
        ];
        let got = decode_rg16f(&bytes);
        assert_eq!(got[0], [0.5, -0.25]);
        assert_eq!(got[1], [0.0, -0.0]);
        assert_eq!(
            got[2],
            [2f32.powi(-24), 65504.0],
            "smallest subnormal, largest half"
        );
    }
}
