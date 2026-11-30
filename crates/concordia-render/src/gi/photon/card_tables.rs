//! The surface cache's cards and instances on the GPU (M9 9.4b), uploaded once a frame for the
//! lighting and radiosity passes and for hit lookups (`card_cache.slang` mirrors the layout).
//! A card: clip → world (4 rows), world → clip (4), its square, its world normal and depth extent
//! in metres, its frames lit, instance and frames lit since the scene changed. An instance: its world bounds with its first card, and
//! the bounds' max with its card count. After the instances, a hierarchy over their bounds (M7
//! 7.0d, `concordia_bvh::Tree`): its leaf order packed four words to a row, then its nodes
//! (`GpuBvh::tree_rows`), so a hit finds its cards in logarithmic time.

use concordia_bvh::{GpuBvh, Tree};
use concordia_core::math::{Mat4, Vec3};
use concordia_rhi::Device;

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
    /// The cards lit this frame (indices into the card table).
    pub work: u32,
    pub work_count: u32,
}

/// The two buffers.
#[derive(Default)]
pub(crate) struct CardTables {
    cards: Slot,
    instances: Slot,
    work: Slot,
}

impl CardTables {
    /// Uploads `cards` (captured ones, grouped by instance, in order), their instances and
    /// `work`, the cards lit this frame.
    pub(crate) fn upload(
        &mut self,
        device: &dyn Device,
        cards: &[CachedCard],
        work: &[u32],
    ) -> Result<TableRefs, RenderError> {
        let mut card_rows: Vec<[u32; 4]> = Vec::with_capacity(cards.len() * CARD_ROWS);
        let mut instance_rows: Vec<[u32; 4]> = Vec::new();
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
                None => (c.entity, i, lo, hi),
            });
            card_rows.extend(rows_of(c, (instance_rows.len() / 2) as u32));
        }
        close(&mut run, &mut instance_rows, cards.len());
        let instance_count = (instance_rows.len() / 2) as u32;
        instance_rows.extend(hierarchy_rows(&instance_rows));
        let words = |rows: &[[u32; 4]]| -> Vec<u8> {
            let rows = if rows.is_empty() { &[[0; 4]][..] } else { rows };
            rows.iter()
                .flatten()
                .flat_map(|w| w.to_le_bytes())
                .collect()
        };
        self.cards.write(device, &words(&card_rows), "card table")?;
        self.instances
            .write(device, &words(&instance_rows), "card instances")?;
        let work_bytes: Vec<u8> = match work.is_empty() {
            true => vec![0; 4],
            false => work.iter().flat_map(|w| w.to_le_bytes()).collect(),
        };
        self.work.write(device, &work_bytes, "card work")?;
        Ok(TableRefs {
            cards: self.cards.index(),
            card_count: cards.len() as u32,
            instances: self.instances.index(),
            instance_count,
            work: self.work.index(),
            work_count: work.len() as u32,
        })
    }
}

/// The hierarchy over the instances' bounds (`rows`, two per instance): its leaf order packed
/// four words to a row, then its node rows.
fn hierarchy_rows(rows: &[[u32; 4]]) -> Vec<[u32; 4]> {
    let corner = |r: &[u32; 4]| {
        Vec3::new(
            f32::from_bits(r[0]),
            f32::from_bits(r[1]),
            f32::from_bits(r[2]),
        )
    };
    let bounds: Vec<(Vec3, Vec3)> = rows
        .as_chunks::<2>()
        .0
        .iter()
        .map(|[lo, hi]| (corner(lo), corner(hi)))
        .collect();
    let tree = Tree::build(&bounds);
    let mut out: Vec<[u32; 4]> = tree
        .order()
        .chunks(4)
        .map(|c| std::array::from_fn(|i| c.get(i).copied().unwrap_or(0)))
        .collect();
    out.extend(GpuBvh::tree_rows(&tree));
    out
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
    (0..8)
        .map(|i| {
            let pick = |bit: u32, a: f32, b: f32| if i & bit == 0 { a } else { b };
            let (lo, hi) = (c.card.min, c.card.max);
            c.world.transform_point3(Vec3::new(
                pick(1, lo.x, hi.x),
                pick(2, lo.y, hi.y),
                pick(4, lo.z, hi.z),
            ))
        })
        .fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(a, b), p| (a.min(p), b.max(p)),
        )
}
