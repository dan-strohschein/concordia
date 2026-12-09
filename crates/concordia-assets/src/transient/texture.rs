//! Transient textures: whole-texture checks and region updates of mip 0.

use serde::{Deserialize, Serialize};

use super::TransientError;
use crate::data::{TextureData, TextureFormat};

/// The widest and tallest transient texture.
pub const MAX_TRANSIENT_TEXTURE_SIZE: u32 = 16384;

/// Checks a whole texture: its size, a mip chain no longer than the full one, each mip's byte
/// count, and (RGBA16F) finite texels.
pub(crate) fn checked_texture(texture: TextureData) -> Result<TextureData, TransientError> {
    for (field, size) in [("width", texture.width), ("height", texture.height)] {
        if !(1..=MAX_TRANSIENT_TEXTURE_SIZE).contains(&size) {
            return Err(TransientError::texture(
                field,
                format!("{size} is outside 1..={MAX_TRANSIENT_TEXTURE_SIZE}"),
            ));
        }
    }
    let chain = 32 - texture.width.max(texture.height).leading_zeros() as usize;
    if texture.mips.is_empty() || texture.mips.len() > chain {
        return Err(TransientError::texture(
            "mips",
            format!(
                "{} mips; a {}×{} texture takes 1..={chain}",
                texture.mips.len(),
                texture.width,
                texture.height
            ),
        ));
    }
    for (level, bytes) in texture.mips.iter().enumerate() {
        let (w, h) = mip_size(&texture, level);
        let field = format!("mips[{level}]");
        expect_bytes(bytes, w, h, texture.format, &field)?;
        finite_texels(bytes, texture.format, &field)?;
    }
    Ok(texture)
}

/// New texels for a rectangle of a single-mip texture, rows from the top, tightly packed in
/// the texture's format.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextureRegion {
    /// The rectangle's left column.
    pub x: u32,
    /// Its top row.
    pub y: u32,
    /// Its width.
    pub width: u32,
    /// Its height.
    pub height: u32,
    /// Its texels.
    pub bytes: Vec<u8>,
}

impl TextureRegion {
    /// Checks the region against `texture`.
    pub(crate) fn check(&self, texture: &TextureData) -> Result<(), TransientError> {
        if texture.mips.len() != 1 {
            return Err(TransientError::texture(
                "region",
                "region updates need a single-mip texture; update it whole",
            ));
        }
        let fits = |at: u32, len: u32, size: u32| {
            len > 0 && at.checked_add(len).is_some_and(|end| end <= size)
        };
        if !fits(self.x, self.width, texture.width) || !fits(self.y, self.height, texture.height) {
            return Err(TransientError::texture(
                "region",
                format!(
                    "{}×{} at ({}, {}) is empty or outside the {}×{} texture",
                    self.width, self.height, self.x, self.y, texture.width, texture.height
                ),
            ));
        }
        expect_bytes(
            &self.bytes,
            self.width,
            self.height,
            texture.format,
            "bytes",
        )?;
        finite_texels(&self.bytes, texture.format, "bytes")
    }

    /// Writes the region into mip 0 (already checked).
    pub(crate) fn write(&self, texture: &mut TextureData) {
        let pixel = texture.format.bytes_per_pixel();
        let (row, stride) = (self.width as usize * pixel, texture.width as usize * pixel);
        let Some(mip) = texture.mips.first_mut() else {
            return;
        };
        for (r, src) in self.bytes.chunks_exact(row).enumerate() {
            let at = (self.y as usize + r) * stride + self.x as usize * pixel;
            if let Some(dst) = mip.get_mut(at..at + row) {
                dst.copy_from_slice(src);
            }
        }
    }
}

/// Mip `level`'s size.
fn mip_size(texture: &TextureData, level: usize) -> (u32, u32) {
    (
        (texture.width >> level).max(1),
        (texture.height >> level).max(1),
    )
}

fn expect_bytes(
    bytes: &[u8],
    width: u32,
    height: u32,
    format: TextureFormat,
    field: &str,
) -> Result<(), TransientError> {
    let expected = width as usize * height as usize * format.bytes_per_pixel();
    match bytes.len() == expected {
        true => Ok(()),
        false => Err(TransientError::texture(
            field,
            format!(
                "{width}×{height} {format:?} needs {expected} bytes, got {}",
                bytes.len()
            ),
        )),
    }
}

/// Refuses NaN and infinite half floats in RGBA16F texels.
fn finite_texels(bytes: &[u8], format: TextureFormat, field: &str) -> Result<(), TransientError> {
    if format != TextureFormat::Rgba16Float {
        return Ok(());
    }
    let bad = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .position(|h| !half::f16::from_le_bytes(*h).is_finite());
    match bad {
        None => Ok(()),
        Some(i) => Err(TransientError::texture(
            field,
            format!("texel {} channel {} is NaN or infinite", i / 4, i % 4),
        )),
    }
}
