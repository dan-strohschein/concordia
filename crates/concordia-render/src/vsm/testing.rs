//! CPU references for the virtual shadow maps' GPU tests.

use concordia_core::math::{IVec2, Vec3, Vec4};

use super::gpu::LEVEL_ENTRIES;
use super::local::{LOCAL_MIPS, MAP_ENTRIES, map_entry, mip_side};
use super::{Clipmap, PageEntry, PageFlags, texel_world};

/// The in-level pages of `level` under the world sphere `sphere` (centre, radius), row by row, as
/// `vsm_sphere_rect` finds them: centre ± radius in texels, one texel wider, clamped to the level.
pub(crate) fn pages_under(clipmap: &Clipmap, level: u32, sphere: Vec4) -> Vec<IVec2> {
    let l = &clipmap.levels[level as usize];
    let clip = l.view_proj * sphere.truncate().extend(1.0);
    let t = Vec3::new(clip.x * 0.5 + 0.5, 0.5 - clip.y * 0.5, 0.0).truncate() * 16_384.0;
    let r = sphere.w / texel_world(level) + 1.0;
    let (lo, hi) = (
        ((t - r) / 128.0).floor().as_ivec2(),
        ((t + r) / 128.0).floor().as_ivec2(),
    );
    if hi.min_element() < 0 || lo.max_element() > 127 {
        return Vec::new();
    }
    let (lo, hi) = (lo.max(IVec2::ZERO), hi.min(IVec2::splat(127)));
    (lo.y..=hi.y)
        .flat_map(|y| (lo.x..=hi.x).map(move |x| IVec2::new(x, y)))
        .collect()
}

/// Each view's bounds of the pages `table` is due to redraw, as `vsm_widen_due` keeps them: (128 -
/// lowest x, 128 - lowest y, highest x + 1, highest y + 1), zeros without one.
pub(crate) fn due_bounds(clipmap: &Clipmap, table: &[u32]) -> Vec<u32> {
    let levels = clipmap.levels.len() as u32;
    let sun = levels * LEVEL_ENTRIES;
    let maps = (table.len() as u32 - sun) / MAP_ENTRIES;
    let due = |entry: u32| {
        let e = PageEntry::from_bits(table[entry as usize]);
        e.physical().is_some() && e.flags().contains(PageFlags::DIRTY)
    };
    let bounds = |side: u32, entry: &dyn Fn(u32, u32) -> u32| {
        let mut b = [0u32; 4];
        for (x, y) in (0..side).flat_map(|y| (0..side).map(move |x| (x, y))) {
            if due(entry(x, y)) {
                let at = [128 - x, 128 - y, x + 1, y + 1];
                b = std::array::from_fn(|k| b[k].max(at[k]));
            }
        }
        b
    };
    let sun_views = (0..levels).map(|level| {
        let l = &clipmap.levels[level as usize];
        bounds(128, &|x, y| {
            super::table_slot(level, l.world_page(IVec2::new(x as i32, y as i32)).into())
        })
    });
    let local_views = (0..maps).flat_map(|map| {
        (0..LOCAL_MIPS)
            .map(move |mip| bounds(mip_side(mip), &|x, y| map_entry(sun, map, mip, [x, y])))
    });
    sun_views.chain(local_views).flatten().collect()
}
