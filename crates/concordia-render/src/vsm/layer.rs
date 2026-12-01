//! Virtual shadow maps' transmittance layer (M10 10.3, ADR-0221): beside each physical page, two
//! words per texel (`vsm_layer_word` in `vsm.slang`): the nearest blended caster's depth and the
//! optical depth over it. Its chunks mirror the pool's, so a page's layer is found by its physical
//! page; they exist only while some light has a layer (Q3). A fresh layer pool is zeroed: pages
//! kept from before held no blended caster (there was none in range), and blended casters arriving
//! invalidate the pages they overlap through the caster ledger, as any caster does.

use std::num::NonZeroU64;

use concordia_rhi::{Buffer, BufferDesc, BufferUsage, Command, Device, MemoryLocation, Pipeline};

use super::gpu::{dispatch, pool_barrier, words};
use super::pool::PoolLayout;
use crate::RenderError;
use crate::gpu::Uploads;

/// `u32` words per texel: the nearest translucent depth and the optical depth.
pub(crate) const LAYER_WORDS: u32 = 2;

/// Bytes of layer chunk `chunk`: [`LAYER_WORDS`] words for each of the pool chunk's texels.
pub(crate) fn chunk_bytes(layout: PoolLayout, chunk: u32) -> u64 {
    layout.chunk_bytes(chunk) * u64::from(LAYER_WORDS)
}

/// The words a fresh layer zeroes in each chunk: all of them.
pub(crate) fn zero_counts(layout: PoolLayout) -> Result<Vec<u32>, RenderError> {
    (0..layout.chunks())
        .map(|k| {
            let words = chunk_bytes(layout, k) / 4;
            u32::try_from(words).map_err(|_| {
                RenderError::InvalidSettings(format!("vsm layer chunk {k}: {words} words"))
            })
        })
        .collect()
}

/// The layer's chunks (buffer, bindless index) and whether they are new.
pub(crate) type LayerChunks<'a> = (&'a [(Buffer, u32)], bool);

/// The layer's chunk buffers, kept across frames while some light has a layer.
#[derive(Default)]
pub(crate) struct LayerPool {
    layout: Option<PoolLayout>,
    chunks: Vec<(Buffer, u32)>,
}

impl LayerPool {
    /// The chunks (and bindless indices) for `layout`, and whether they are new (to be zeroed).
    pub(crate) fn ensure(
        &mut self,
        device: &dyn Device,
        layout: PoolLayout,
    ) -> Result<LayerChunks<'_>, RenderError> {
        if self.layout == Some(layout) {
            return Ok((&self.chunks, false));
        }
        self.destroy(device);
        for chunk in 0..layout.chunks() {
            let bytes = chunk_bytes(layout, chunk);
            let buffer = device.create_buffer(&BufferDesc {
                size: NonZeroU64::new(bytes).unwrap_or(NonZeroU64::MIN),
                usage: BufferUsage::STORAGE | BufferUsage::BINDLESS,
                memory: MemoryLocation::GpuOnly,
                label: format!("vsm layer {chunk}"),
            })?;
            self.chunks.push((buffer, device.buffer_index(buffer)?.0));
        }
        self.layout = Some(layout);
        Ok((&self.chunks, true))
    }

    /// Frees the buffers (no light has a layer).
    pub(crate) fn destroy(&mut self, device: &dyn Device) {
        self.chunks
            .drain(..)
            .for_each(|(b, _)| device.destroy_buffer(b));
        self.layout = None;
    }
}

/// One frame's layer: its chunk list (bindless), its buffers (for barriers) and, when fresh, the
/// zeroing of every chunk.
#[derive(Debug, Clone)]
pub(crate) struct LayerJob {
    pub(crate) list: u32,
    pub(crate) buffers: Vec<Buffer>,
    pub(crate) zero: Vec<Command>,
}

impl LayerJob {
    /// The frame's layer over `chunks` (zeroed with `zero` when `fresh`), its chunk list uploaded.
    pub(crate) fn prepare(
        device: &dyn Device,
        up: &mut Uploads,
        (chunks, fresh): LayerChunks<'_>,
        (zero, layout): (Pipeline, PoolLayout),
        keep: &mut Vec<Buffer>,
    ) -> Result<Self, RenderError> {
        let list: Vec<u8> = chunks.iter().flat_map(|(_, i)| i.to_le_bytes()).collect();
        let list_buf = up.buffer(device, &list, "vsm layer chunks")?;
        keep.push(list_buf);
        let buffers: Vec<Buffer> = chunks.iter().map(|(b, _)| *b).collect();
        let mut commands = Vec::new();
        if fresh {
            commands.push(Command::SetPipeline(zero));
            for ((_, index), count) in chunks.iter().zip(zero_counts(layout)?) {
                commands.extend([words([*index, count]), dispatch(count)]);
            }
            commands.push(pool_barrier(&buffers));
        }
        Ok(Self {
            list: device.buffer_index(list_buf)?.0,
            buffers,
            zero: commands,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh layer zeroes every word of every chunk (both words of each texel), whatever the
    /// pool's size (M10 10.3 mutation follow-up: fresh GPU memory is undefined).
    #[test]
    fn fresh_layers_zero_every_word() {
        for pages in [64, 1000, 1024, 1500, 4096, 16_384] {
            let layout = PoolLayout::new(pages).unwrap();
            let counts = zero_counts(layout).unwrap();
            assert_eq!(counts.len() as u32, layout.chunks(), "{pages} pages");
            for (k, words) in counts.iter().enumerate() {
                let k = k as u32;
                assert_eq!(
                    u64::from(*words) * 4,
                    chunk_bytes(layout, k),
                    "{pages}: chunk {k}"
                );
                assert_eq!(
                    chunk_bytes(layout, k),
                    layout.chunk_bytes(k) * u64::from(LAYER_WORDS),
                    "{pages}: chunk {k} holds two words per texel"
                );
            }
        }
    }
}
