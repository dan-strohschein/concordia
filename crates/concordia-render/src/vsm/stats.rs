//! `render.stats.shadows`: which shadow technique ran, why `vsm` fell back, the virtual shadow
//! maps' page counts (read back when the frame's GPU work is done), the local lights shadowed,
//! the transmittance layers, the views' page tables and CSM's cascades.

use concordia_reflect::Reflect;
use concordia_rhi::{Buffer, Device};
use serde::{Deserialize, Serialize};

use super::cache::CacheReset;
use super::gpu::COUNT_WORDS;
use super::settings::ShadowTechnique;
use crate::RenderError;

/// The last frame's shadows: what ran and what it cost (pages, casters, lights, layers, cascades).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub struct ShadowStats {
    /// The technique asked for (`[render] shadows` or `render.set_shadows`).
    pub requested: ShadowTechnique,
    /// The technique that ran (`csm` when `vsm` can't run on the device).
    pub technique: ShadowTechnique,
    /// Why `vsm` fell back to `csm`, when it did.
    pub reason: Option<String>,
    /// Physical pages in the pool (virtual shadow maps).
    pub pool_pages: u32,
    /// Clipmap levels.
    pub levels: u32,
    /// Pages some pixel asked for.
    pub pages_requested: u64,
    /// Requested pages that hold a physical page this frame (resident).
    pub pages_allocated: u64,
    /// Requested pages the pool had no room for (their pixels read a coarser level).
    pub pages_starved: u64,
    /// Meshlets drawn into the levels (each culled for its level and its pages).
    pub shadow_meshlets: u64,
    /// Caster-page pairs drawn: each caster drawn once per page due under it (4.7a2).
    pub page_draws: u64,
    /// Pairs past the pair buffers' room, not drawn (their pages lose those casters' shadows).
    pub page_draws_dropped: u64,
    /// Whether pages are kept across frames (`[render.vsm] cache`, M4 4.7b).
    pub cache: bool,
    /// Why kept pages were last thrown away, if they ever were.
    pub cache_reset: Option<CacheReset>,
    /// Resident pages kept from earlier frames and not drawn.
    pub pages_cached: u64,
    /// Resident pages that got a physical page this frame (drawn).
    pub pages_new: u64,
    /// Static pages drawn this frame (new or invalidated).
    pub pages_rendered_static: u64,
    /// Resident pages redrawn because a caster under them changed.
    pub pages_invalidated: u64,
    /// Pages held though no pixel asked for them (kept for `keep_frames`, or other views' pages).
    pub pages_kept: u64,
    /// Kept pages evicted, oldest first, to make room for new ones.
    pub pages_evicted: u64,
    /// Physical pages in use (resident, kept and dynamic).
    pub pool_used: u64,
    /// Resident pages with a dynamic page this frame (redrawn with the dynamic casters).
    pub pages_dynamic: u64,
    /// Pages under dynamic casters without room for a dynamic page (drawn into the static page,
    /// which is redrawn next frame).
    pub pages_dynamic_fallback: u64,
    /// Casters drawn into dynamic pages (skinned, `Movable`, or moved in the last 60 frames).
    pub casters_dynamic: u64,
    /// `Static`-hinted casters that moved this frame (their static pages were redrawn).
    pub static_hint_moved: u64,
    /// Spot and point lights given virtual shadow maps this frame (4.7c).
    pub local_lights_shadowed: u64,
    /// Shadowed spot and point lights beyond `max_local_lights` (shaded unshadowed).
    pub local_lights_dropped: u64,
    /// Shadowed spot and point lights left unshadowed because `vsm` fell back to CSM, which
    /// shadows only the sun (M10 S2; 0 when CSM was asked for).
    pub local_lights_unshadowed_by_fallback: u64,
    /// The local lights' pages some pixel asked for.
    pub local_pages_requested: u64,
    /// The local lights' requested pages that hold a physical page.
    pub local_pages_allocated: u64,
    /// Lights given a transmittance layer this frame: those with a blended caster in range (the
    /// sun and shadowed local lights; M10 10.3).
    pub transmittance_layers: u64,
    /// Particle draws (an effect instance's sprite renderer) casting into the transmittance
    /// layers this frame (M10 10.3b).
    pub particle_casters: u64,
    /// Views holding a page table over the pool (`[render.vsm] views`, M10 10.6).
    pub view_tables: u64,
    /// The sun's cascades drawn this frame (CSM; 0 under VSM or without a shadowing sun).
    pub cascades: u32,
    /// Each cascade's shadow map size in texels per side (CSM; 0 when no cascade was drawn).
    pub cascade_resolution: u32,
}

/// A frame's VSM counts and the levels' cull codes on their way back (readback buffers).
#[derive(Debug, Clone)]
pub(crate) struct VsmReadback {
    pub(crate) counts: Buffer,
    /// How many of the levels' cull codes say Drawn (one word, tallied on the GPU; M8 8.14).
    pub(crate) drawn: Option<Buffer>,
    /// Each binning's (pairs wanted, pairs kept).
    pub(crate) totals: Vec<Buffer>,
    /// The binnings' room when the frame was recorded.
    pub(crate) room: super::PairRoom,
}

impl VsmReadback {
    /// Reads the counts into `stats`; returns the (wanted, kept) pairs of the binning shortest of
    /// room.
    pub(crate) fn read(
        &self,
        device: &dyn Device,
        stats: &mut ShadowStats,
    ) -> Result<(u64, u64), RenderError> {
        let words = words_of(device, self.counts, COUNT_WORDS)?;
        stats.pages_requested = u64::from(words[0]);
        stats.pages_allocated = u64::from(words[1]);
        stats.pages_starved = u64::from(words[2]);
        stats.pages_new = u64::from(words[6]);
        stats.pages_rendered_static = u64::from(words[7]);
        stats.pages_invalidated = u64::from(words[7].saturating_sub(words[6]));
        stats.pages_cached = u64::from(words[1].saturating_sub(words[7]));
        stats.pages_evicted = u64::from(words[8]);
        stats.pages_kept = u64::from(words[9]);
        stats.pool_used = u64::from(words[10]);
        stats.pages_dynamic = u64::from(words[14]);
        stats.pages_dynamic_fallback = u64::from(words[15]);
        stats.local_pages_requested = u64::from(words[16]);
        stats.local_pages_allocated = u64::from(words[17]);
        stats.shadow_meshlets = match self.drawn {
            Some(buffer) => u64::from(words_of(device, buffer, 1)?[0]),
            None => 0,
        };
        let (mut wanted, mut kept) = (0u64, 0u64);
        let mut shortest = (0u64, 0u64);
        for buffer in &self.totals {
            let w = words_of(device, *buffer, 2)?;
            let pair = (u64::from(w[0]), u64::from(w[1]));
            (wanted, kept) = (wanted + pair.0, kept + pair.1);
            if pair.0 * shortest.1.max(1) > shortest.0 * pair.1.max(1) {
                shortest = pair;
            }
        }
        (stats.page_draws, stats.page_draws_dropped) = (kept, wanted - kept);
        Ok(shortest)
    }
}

fn words_of(device: &dyn Device, buffer: Buffer, count: u32) -> Result<Vec<u32>, RenderError> {
    Ok(device
        .read_buffer(buffer, 0, u64::from(count) * 4)?
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| u32::from_le_bytes(*c))
        .collect())
}
