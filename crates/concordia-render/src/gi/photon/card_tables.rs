//! The surface cache's cards and instances on the GPU (M9 9.4b), uploaded once a frame for the
//! lighting and radiosity passes and for hit lookups (`card_cache.slang` mirrors the layout).
//! A card: clip → world (4 rows), world → clip (4), its square, its world normal and depth extent
//! in metres, its frames lit, instance and frames lit since the scene changed. An instance: its world bounds with its first card, and
//! the bounds' max with its card count. After the instances, a hierarchy over their bounds (M7
//! 7.0d, `concordia_bvh::Tree`): its leaf order packed four words to a row, then its nodes
//! (`GpuBvh::tree_rows`), so a hit finds its cards in logarithmic time. The loose draws
//! (`super::loose`) follow the other instances, and their records the hierarchy.

use concordia_bvh::GpuBvh;
use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, Vec3};
use concordia_rhi::{Buffer, Device};

use super::kept_tree::KeptTree;
use super::loose::{Group, HitOwner, LooseSet};
use super::surface_cache::CachedCard;
use crate::RenderError;
use crate::gi::Slot;

/// Rows per card.
pub(crate) const CARD_ROWS: usize = 11;

/// The tables' bindless indices and counts.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct TableRefs {
    pub cards: u32,
    pub card_count: u32,
    pub instances: u32,
    pub instance_count: u32,
    /// The loose instances, the last `loose_count` of `instance_count`, and the buffer their
    /// light goes to.
    pub loose_count: u32,
    pub loose_light: Option<Buffer>,
    pub loose_light_index: u32,
    /// The cards lit this frame (indices into the card table).
    pub work: u32,
    pub work_count: u32,
    /// The instance whose light a ray query's hit takes, by the instance it hit (`u32::MAX`: no
    /// such buffer).
    pub owners: u32,
}

/// Rows per loose draw's record.
const LOOSE_ROWS: usize = 7;
/// Set in a loose instance's card count.
const LOOSE: u32 = 1 << 31;
/// Lit faces of a loose instance's box.
pub(crate) const LOOSE_FACES: u32 = 6;

/// The loose draws to upload, with the cards they read that aren't among the lit ones, and the
/// atlas's albedo and emission textures.
pub(crate) struct LooseCards<'a> {
    pub set: &'a LooseSet,
    pub donors: &'a [CachedCard],
    pub textures: [u32; 2],
    /// Whose light a hit takes, by the ray-traced instance.
    pub owners: &'a [HitOwner],
}

/// The two buffers.
#[derive(Default)]
pub(crate) struct CardTables {
    cards: Slot,
    instances: Slot,
    work: Slot,
    /// The loose instances' light ([`LOOSE_FACES`] rows each; the GPU writes it).
    loose: Slot,
    owners: Slot,
    tree: KeptTree,
}

impl CardTables {
    /// Uploads `cards` (captured ones, grouped by instance, in order), their instances, the
    /// `loose` ones and `work`, the cards lit this frame.
    pub(crate) fn upload(
        &mut self,
        device: &dyn Device,
        cards: &[CachedCard],
        loose: &LooseCards<'_>,
        work: &[u32],
    ) -> Result<TableRefs, RenderError> {
        let mut card_rows: Vec<[u32; 4]> = Vec::with_capacity(cards.len() * CARD_ROWS);
        let mut instance_rows: Vec<[u32; 4]> = Vec::new();
        let mut lit: Vec<EntityId> = Vec::new();
        let mut run: Option<(concordia_core::id::EntityId, usize, Vec3, Vec3)> = None;
        let close = |run: &mut Option<_>, rows: &mut Vec<[u32; 4]>, end: usize| {
            if let Some((_, first, lo, hi)) = run.take() {
                let (lo, hi): (Vec3, Vec3) = (lo, hi);
                rows.push(with_word(lo, first as u32));
                rows.push(with_word(hi, (end - first) as u32));
            }
        };
        for (i, c) in cards.iter().enumerate() {
            if run.is_some_and(|(e, ..)| e != c.entity) {
                close(&mut run, &mut instance_rows, i);
            }
            let (lo, hi) = card_bounds(c);
            run = Some(match run {
                Some((e, first, a, b)) => (e, first, a.min(lo), b.max(hi)),
                None => {
                    lit.push(c.entity);
                    (c.entity, i, lo, hi)
                }
            });
            card_rows.extend(rows_of(c, (instance_rows.len() / 2) as u32));
        }
        close(&mut run, &mut instance_rows, cards.len());
        card_rows.extend(loose.donors.iter().flat_map(|c| rows_of(c, 0)));
        let owners = self.upload_owners(device, loose.owners, &lit)?;
        let members = &loose.set.members;
        let boxes = concordia_core::wide::collect(members.len(), |i| {
            let (group, world) = &members[i];
            world_box(loose.set.groups[*group as usize].bounds, world)
        });
        let own = instance_rows.as_chunks::<2>().0;
        let bounds: Vec<(Vec3, Vec3)> = own
            .iter()
            .map(|[lo, hi]| (corner(lo), corner(hi)))
            .chain(boxes.iter().copied())
            .collect();
        let instance_count = bounds.len() as u32;
        // The hierarchy over the instances' bounds: its leaf order packed four words to a row,
        // then its node rows.
        let tree = self.tree.over(&bounds);
        let tree = tree.map_or_else(Vec::new, GpuBvh::packed_rows);
        let loose_count = boxes.len() as u32;
        let records = instance_rows.len() + boxes.len() * 2 + tree.len();
        let boxes = concordia_core::wide::collect(boxes.len(), |i| {
            let (lo, hi) = boxes[i];
            let record = (records + i * LOOSE_ROWS) as u32;
            [with_word(lo, record), with_word(hi, LOOSE)]
        });
        let mut loose_rows = Vec::new();
        if loose_count > 0 {
            let size = u64::from(loose_count * LOOSE_FACES) * 16;
            self.loose.ensure(device, size, "loose light")?;
            loose_rows = loose_records(loose, cards, self.loose.index());
        }
        if card_rows.is_empty() {
            card_rows.push([0; 4]);
        }
        let spare: &[[u32; 4]] = if instance_count == 0 { &[[0; 4]] } else { &[] };
        self.cards.write_rows(device, &[&card_rows], "card table")?;
        let parts = [
            &instance_rows[..],
            boxes.as_flattened(),
            &tree,
            loose_rows.as_flattened(),
            spare,
        ];
        self.instances
            .write_rows(device, &parts, "card instances")?;
        let work_bytes: Vec<u8> = match work.is_empty() {
            true => vec![0; 4],
            false => work.iter().flat_map(|w| w.to_le_bytes()).collect(),
        };
        self.work.write(device, &work_bytes, "card work")?;
        Ok(TableRefs {
            cards: self.cards.index(),
            card_count: (cards.len() + loose.donors.len()) as u32,
            instances: self.instances.index(),
            instance_count,
            loose_count,
            loose_light: (loose_count > 0).then(|| self.loose.buffer()).transpose()?,
            loose_light_index: self.loose.index(),
            work: self.work.index(),
            work_count: work.len() as u32,
            owners,
        })
    }

    /// Uploads the instance each of `owners` is, `lit` being those with cards and the loose ones
    /// following them; the buffer's index (`u32::MAX` without owners).
    fn upload_owners(
        &mut self,
        device: &dyn Device,
        owners: &[HitOwner],
        lit: &[EntityId],
    ) -> Result<u32, RenderError> {
        debug_assert!(lit.is_sorted());
        if owners.is_empty() {
            return Ok(u32::MAX);
        }
        let words = concordia_core::wide::collect(owners.len(), |i| match owners[i] {
            HitOwner::Loose(k) => lit.len() as u32 + k,
            HitOwner::Cards(entity) => lit.binary_search(&entity).map_or(u32::MAX, |k| k as u32),
        });
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        self.owners.write(device, &bytes, "hit owners")?;
        Ok(self.owners.index())
    }
}

/// Each loose draw's record (`card_cache.slang`); `cards` come before the donors' in the table.
fn loose_records(
    loose: &LooseCards<'_>,
    cards: &[CachedCard],
    light: u32,
) -> Vec<[[u32; 4]; LOOSE_ROWS]> {
    let run = |all: &[CachedCard], entity| {
        let first = all.partition_point(|c| c.entity < entity);
        let count = all[first..].iter().take_while(|c| c.entity == entity);
        (first as u32, count.count() as u32)
    };
    let span = |g: &Group| match g.donor {
        None => (0, 0),
        Some((entity, _)) => match run(loose.donors, entity) {
            (_, 0) => run(cards, entity),
            (first, count) => (cards.len() as u32 + first, count),
        },
    };
    let spans: Vec<(u32, u32)> = loose.set.groups.iter().map(span).collect();
    concordia_core::wide::collect(loose.set.members.len(), |i| {
        let (group, world) = &loose.set.members[i];
        let (at, of) = (spans[*group as usize], &loose.set.groups[*group as usize]);
        let held = of.donor.map_or(*world, |(_, placed)| placed) * world.inverse();
        let scale = held.determinant().abs().cbrt();
        let [x, y, z, _] = matrix_rows(&held);
        let look = |v: Vec3| with_word(v, 0);
        let textures = [loose.textures[0], loose.textures[1], scale.to_bits(), 0];
        let (albedo, emission) = (look(of.look.albedo), look(of.look.emission));
        [
            x,
            y,
            z,
            [at.0, at.1, light, i as u32],
            textures,
            albedo,
            emission,
        ]
    })
}

/// A row's first three words as a point.
pub(crate) fn corner(row: &[u32; 4]) -> Vec3 {
    Vec3::new(
        f32::from_bits(row[0]),
        f32::from_bits(row[1]),
        f32::from_bits(row[2]),
    )
}

/// `v` with `w` (bits) in its fourth lane.
fn with_word(v: Vec3, w: u32) -> [u32; 4] {
    [v.x.to_bits(), v.y.to_bits(), v.z.to_bits(), w]
}

/// One card's rows.
fn rows_of(c: &CachedCard, instance: u32) -> Vec<[u32; 4]> {
    let mut rows = Vec::with_capacity(CARD_ROWS);
    rows.extend(matrix_rows(&c.inv_view_proj));
    rows.extend(matrix_rows(&c.view_proj));
    rows.push([c.rect.x, c.rect.y, c.rect.width, c.rect.height]);
    let normal = c
        .world
        .inverse()
        .transpose()
        .transform_vector3(c.card.normal())
        .normalize_or_zero();
    rows.push(normal.extend(c.depth_extent).to_array().map(f32::to_bits));
    rows.push([c.lit_frames, instance, c.since_change, 0]);
    debug_assert_eq!(rows.len(), CARD_ROWS);
    rows
}

/// `m`'s four rows as float bits.
fn matrix_rows(m: &Mat4) -> [[u32; 4]; 4] {
    [0, 1, 2, 3].map(|k| m.row(k).to_array().map(f32::to_bits))
}

/// A card's box in the world.
fn card_bounds(c: &CachedCard) -> (Vec3, Vec3) {
    world_box((c.card.min, c.card.max), &c.world)
}

/// The world's bounds of a box placed by `world`.
fn world_box(bounds: (Vec3, Vec3), world: &Mat4) -> (Vec3, Vec3) {
    crate::shadow_pass::extents(std::iter::once((bounds, *world)))
}
