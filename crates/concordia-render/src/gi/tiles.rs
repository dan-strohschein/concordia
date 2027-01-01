//! A probe volume's tiles as textures (M7 7.0d): the probes' buffers stay the full-precision
//! state they blend into, and `gi_border` copies each finished tile here, where a lookup is one
//! filtered fetch instead of four loads (`gi.slang`).

use std::num::NonZeroU32;

use concordia_rhi::{Device, Format, Texture, TextureDesc, TextureUsage};

use crate::RenderError;

/// The widest texture every backend has.
const MAX_SIDE: u32 = 16_384;

/// How the tiles of `probes` probes lie in a texture: columns and rows (`None`: a texture of
/// `tile`-texel tiles can't hold them).
pub(super) fn layout(probes: u64, tile: u32) -> Option<[u32; 2]> {
    let most = u64::from(MAX_SIDE / tile.max(1));
    let columns = (probes as f64).sqrt().ceil() as u64;
    let columns = columns.clamp(1, most.max(1));
    let rows = probes.div_ceil(columns).max(1);
    (rows <= most).then_some([columns as u32, rows as u32])
}

/// One texture of tiles.
#[derive(Debug, Default)]
pub(super) struct TileAtlas {
    held: Option<(Texture, u32, [u32; 2])>,
}

impl TileAtlas {
    /// Makes room for `layout` tiles of `tile` texels a side.
    pub(super) fn ensure(
        &mut self,
        device: &dyn Device,
        layout: [u32; 2],
        tile: u32,
        format: Format,
        label: &str,
    ) -> Result<(), RenderError> {
        let size = layout.map(|n| n * tile);
        if let Some((texture, _, held)) = self.held {
            if held == size {
                return Ok(());
            }
            device.destroy_texture(texture);
            self.held = None;
        }
        let [width, height] = size.map(|n| NonZeroU32::new(n).unwrap_or(NonZeroU32::MIN));
        let texture = device.create_texture(&TextureDesc {
            width,
            height,
            format,
            usage: TextureUsage::SAMPLED | TextureUsage::STORAGE | TextureUsage::BINDLESS,
            label: label.into(),
            ..TextureDesc::default()
        })?;
        self.held = Some((texture, device.texture_index(texture)?.0, size));
        Ok(())
    }

    /// The texture and its bindless index (after `ensure`).
    pub(super) fn texture(&self) -> Result<(Texture, u32), RenderError> {
        let held = self.held.map(|(texture, index, _)| (texture, index));
        held.ok_or_else(|| RenderError::Shader("GI's tiles were used before they existed".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_probe_has_a_tile() {
        for probes in [1, 2, 3, 8_192, 16_384, 800_000] {
            let [columns, rows] = layout(probes, 18).expect("they fit");
            assert!(u64::from(columns) * u64::from(rows) >= probes);
            assert!(columns.max(rows) * 18 <= MAX_SIDE, "{probes}");
        }
        assert_eq!(layout(256 * 256 * 256, 18), None, "too many");
    }
}
