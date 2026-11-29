//! Direct light into the surface cache's cards (M9 9.4a): one compute thread per texel of every
//! captured card, its world position rebuilt from the card's view and captured depth, lit by the
//! sun and the punctual lights (`light.slang`'s `punctual_sample`, shared with probe GI) and
//! shadowed by sphere tracing the global distance field (`clip_visible`; cards are mostly off
//! screen, so screen-space shadow maps don't cover them). Writes the cache's radiance atlas:
//! albedo / π · irradiance + emission. `shaders/card_light.slang` is the kernel.

use concordia_rhi::{Command, Device, Pipeline};
use concordia_shaders::ShaderCompiler;

use super::surface_cache::{CacheTarget, SurfaceCache};
use crate::RenderError;
use crate::gi::gpu::light_rows;
use crate::gi::{GiLight, GiSun, Slot};
use crate::pipelines::compute_pipeline;

/// How the radiance texture is made (written as storage, sampled by hits later).
pub(crate) const RADIANCE_USAGE: concordia_rhi::TextureUsage = concordia_rhi::TextureUsage::SAMPLED
    .union(concordia_rhi::TextureUsage::BINDLESS)
    .union(concordia_rhi::TextureUsage::STORAGE)
    .union(concordia_rhi::TextureUsage::COPY_SRC);

/// Texels per thread group side.
const TILE: u32 = 8;
/// Rows per card in the card buffer: clip → world (four rows), the rectangle.
const CARD_ROWS: usize = 5;

/// What lights the cards this frame.
#[derive(Debug, Clone)]
pub(crate) struct CardLightInputs {
    pub sun: Option<GiSun>,
    pub lights: Vec<GiLight>,
    /// The clipmap's parameter block and level count (`PhotonScene::clip_refs`).
    pub clip: [u32; 2],
}

/// The pass's pipeline and buffers.
pub(crate) struct CardLighting {
    pipeline: Pipeline,
    cards: Slot,
    sun: Slot,
    lights: Slot,
}

impl CardLighting {
    pub(crate) fn new(
        device: &dyn Device,
        compiler: &dyn ShaderCompiler,
    ) -> Result<Self, RenderError> {
        Ok(Self {
            pipeline: compute_pipeline(device, compiler, "card_light.slang", "card_light")?,
            cards: Slot::default(),
            sun: Slot::default(),
            lights: Slot::default(),
        })
    }

    /// The commands lighting every captured card of `cache` (`None`: nothing captured yet).
    pub(crate) fn record(
        &mut self,
        device: &dyn Device,
        cache: &SurfaceCache,
        inputs: &CardLightInputs,
    ) -> Result<Option<Vec<Command>>, RenderError> {
        let cards: Vec<_> = cache.cards().into_iter().filter(|c| c.captured).collect();
        if cards.is_empty() {
            return Ok(None);
        }
        let mut rows: Vec<[u32; 4]> = Vec::with_capacity(cards.len() * CARD_ROWS);
        let mut side = 1;
        for c in &cards {
            for k in 0..4 {
                rows.push(c.inv_view_proj.row(k).to_array().map(f32::to_bits));
            }
            rows.push([c.rect.x, c.rect.y, c.rect.width, c.rect.height]);
            side = side.max(c.rect.width).max(c.rect.height);
        }
        let words = |rows: &[[u32; 4]]| -> Vec<u8> {
            rows.iter()
                .flatten()
                .flat_map(|w| w.to_le_bytes())
                .collect()
        };
        self.cards.write(device, &words(&rows), "card rows")?;
        let sun = inputs.sun.map_or([[0; 4]; 2], |s| {
            [
                s.direction.extend(1.0).to_array().map(f32::to_bits),
                s.illuminance.extend(0.0).to_array().map(f32::to_bits),
            ]
        });
        self.sun.write(device, &words(&sun), "card sun")?;
        let mut lights = light_rows(&inputs.lights);
        if lights.is_empty() {
            lights.push([0.0; 4]);
        }
        let light_bytes: Vec<u8> = lights
            .iter()
            .flatten()
            .flat_map(|f| f.to_le_bytes())
            .collect();
        self.lights.write(device, &light_bytes, "card lights")?;
        let push = [
            self.cards.index(),
            cards.len() as u32,
            cache.texture_index(CacheTarget::Albedo),
            cache.texture_index(CacheTarget::Normal),
            cache.texture_index(CacheTarget::Emission),
            cache.texture_index(CacheTarget::Radiance),
            self.lights.index(),
            inputs.lights.len() as u32,
            self.sun.index(),
            inputs.clip[0],
            inputs.clip[1],
            0,
        ];
        let groups = side.div_ceil(TILE);
        Ok(Some(vec![
            Command::SetPipeline(self.pipeline),
            Command::PushConstants(push.iter().flat_map(|w| w.to_le_bytes()).collect()),
            Command::Dispatch {
                groups: [groups, groups, cards.len() as u32],
            },
        ]))
    }
}
