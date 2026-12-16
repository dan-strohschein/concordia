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

/// The rectangle of mip 0 that region updates changed (an empty one: none).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TextureChanges {
    /// Its left column.
    pub x: u32,
    /// Its top row.
    pub y: u32,
    /// Its width.
    pub width: u32,
    /// Its height.
    pub height: u32,
}

impl TextureChanges {
    /// Both changes together (the smallest rectangle covering both).
    pub fn union(&self, other: &Self) -> Self {
        match (self.is_empty(), other.is_empty()) {
            (true, _) => *other,
            (_, true) => *self,
            _ => {
                let (x, y) = (self.x.min(other.x), self.y.min(other.y));
                let right = (self.x + self.width).max(other.x + other.width);
                let bottom = (self.y + self.height).max(other.y + other.height);
                Self {
                    x,
                    y,
                    width: right - x,
                    height: bottom - y,
                }
            }
        }
    }

    /// Whether nothing changed.
    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }
}

impl TextureRegion {
    /// The part of mip 0 of `texture` that `changes` covers, as a region update (what a reader
    /// re-sends of a texture that only changed there).
    pub fn of(texture: &TextureData, changes: &TextureChanges) -> Self {
        let pixel = texture.format.bytes_per_pixel();
        let (row, stride) = (
            changes.width as usize * pixel,
            texture.width as usize * pixel,
        );
        let mip = texture.mips.first().map_or(&[][..], Vec::as_slice);
        let bytes = (changes.y as usize..(changes.y + changes.height) as usize)
            .flat_map(|r| {
                let at = r * stride + changes.x as usize * pixel;
                mip.get(at..at + row).unwrap_or_default()
            })
            .copied()
            .collect();
        Self {
            x: changes.x,
            y: changes.y,
            width: changes.width,
            height: changes.height,
            bytes,
        }
    }

    /// The rectangle this region covers.
    pub fn changes(&self) -> TextureChanges {
        TextureChanges {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }

    /// Bytes of one of its rows (tightly packed).
    pub fn bytes_per_row(&self) -> usize {
        self.bytes.len() / self.height.max(1) as usize
    }

    /// Checks the region against `texture` and writes it into mip 0; returns what changed. On
    /// error `texture` is unchanged.
    pub fn apply(&self, texture: &mut TextureData) -> Result<TextureChanges, TransientError> {
        self.check(texture)?;
        self.write(texture);
        Ok(self.changes())
    }

    /// Checks the region against `texture`.
    fn check(&self, texture: &TextureData) -> Result<(), TransientError> {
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
    fn write(&self, texture: &mut TextureData) {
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
