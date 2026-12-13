//! Box-filtered mip chains of 8-bit textures (the image importer's, and since M21 21.44 texture
//! arrays scripts make).

use crate::data::{TextureData, TextureFormat};

/// `mip0` (`width` × `height` texels of `format`) followed by up to `levels − 1` 2 × 2 box
/// filtered halvings (`None`: down to 1 × 1); normal maps are renormalized. HDR gets no chain.
pub(crate) fn mip_chain(
    mip0: Vec<u8>,
    (width, height): (u32, u32),
    format: TextureFormat,
    levels: Option<u32>,
    normal: bool,
) -> Vec<Vec<u8>> {
    let channels = match format {
        TextureFormat::Rgba8Srgb | TextureFormat::Rgba8Linear => 4,
        TextureFormat::R8 => 1,
        TextureFormat::Rgba16Float => return vec![mip0],
    };
    let mut mips = vec![mip0];
    let (mut w, mut h) = (width, height);
    let more = |n: usize| levels.is_none_or(|l| (n as u32) < l);
    while (w > 1 || h > 1) && more(mips.len()) {
        let next = downsample(
            mips.last().map(Vec::as_slice).unwrap_or_default(),
            (w, h),
            channels,
            normal,
        );
        w = (w / 2).max(1);
        h = (h / 2).max(1);
        mips.push(next);
    }
    mips
}

/// A texture with `mip0` and its box-filtered chain of `levels` (see [`mip_chain`]).
pub(crate) fn with_mips(texture: TextureData, levels: u32) -> TextureData {
    let mip0 = texture.mips.into_iter().next().unwrap_or_default();
    let mips = mip_chain(
        mip0,
        (texture.width, texture.height),
        texture.format,
        Some(levels),
        false,
    );
    TextureData { mips, ..texture }
}

/// 2×2 box filter of `channels`-channel 8-bit texels (normal maps renormalized).
fn downsample(src: &[u8], (w, h): (u32, u32), channels: usize, normal: bool) -> Vec<u8> {
    let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
    let px = |x: u32, y: u32, c: usize| {
        u32::from(src[((y.min(h - 1) * w + x.min(w - 1)) as usize) * channels + c])
    };
    let mut out = Vec::with_capacity((nw * nh) as usize * channels);
    for y in 0..nh {
        for x in 0..nw {
            let mut texel = [0u8; 4];
            for (c, t) in texel.iter_mut().enumerate().take(channels) {
                let sum = px(2 * x, 2 * y, c)
                    + px(2 * x + 1, 2 * y, c)
                    + px(2 * x, 2 * y + 1, c)
                    + px(2 * x + 1, 2 * y + 1, c);
                *t = ((sum + 2) / 4) as u8;
            }
            if normal && channels == 4 {
                renormalize(&mut texel);
            }
            out.extend_from_slice(&texel[..channels]);
        }
    }
    out
}

fn renormalize(texel: &mut [u8; 4]) {
    let v: [f32; 3] = std::array::from_fn(|i| f32::from(texel[i]) / 127.5 - 1.0);
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-6);
    for i in 0..3 {
        texel[i] = ((v[i] / len + 1.0) * 127.5).round().clamp(0.0, 255.0) as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chains_stop_at_the_level_count_and_average_r8() {
        let mip0 = vec![0, 4, 8, 12, 16, 20, 24, 28, 32, 36, 40, 44, 48, 52, 56, 60];
        let mips = mip_chain(mip0, (4, 4), TextureFormat::R8, Some(2), false);
        assert_eq!(mips.len(), 2);
        // Top-left 2×2: 0, 4, 16, 20 → 10.
        assert_eq!(mips[1], vec![10, 18, 42, 50]);
        let full = mip_chain(vec![0; 64], (4, 4), TextureFormat::Rgba8Linear, None, false);
        assert_eq!(full.iter().map(Vec::len).collect::<Vec<_>>(), [64, 16, 4]);
    }
}
