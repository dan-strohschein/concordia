//! CPU images for gameplay (M21 21.29): Unreal's `FImage` with Godot's `Image` semantics, so
//! translated masks and maps keep their bytes. Texels quantize as Godot 4.7 does (times 255,
//! clamped and truncated; luminance is the largest of r, g and b) and read back as Godot's `get_pixel`. An
//! image becomes a transient texture through [`Image::to_texture`] (`RunCtx::create_texture`,
//! Godot's `ImageTexture.create_from_image`) and updates one through [`Image::to_patch`]
//! (`RunCtx::patch_texture`, `ImageTexture.update`); an imported texture becomes an image
//! through [`Image::from_texture`] (`RunCtx::texture_image`, `Texture2D.get_image`).
//!
//! Modules keep no state between runs, so an image a script edits every tick lives in one of
//! its components (the type is `Reflect`).

use concordia_reflect::Reflect;
use concordia_script_protocol::asset::{MAX_TEXTURE_SIZE, PixelFormat, TextureImage, TexturePatch};
use serde::{Deserialize, Serialize};

/// A colour as Godot's `Color`: r, g, b, a, unclamped for float formats.
pub type Color = [f32; 4];

/// A texel layout (Godot's `Image.Format` values the port uses; `FImage`'s `ERawImageFormat`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "script.ImageFormat")]
pub enum ImageFormat {
    /// One 8-bit luminance channel; reads as (l, l, l, 1).
    L8,
    /// 8-bit luminance and alpha.
    La8,
    /// One 8-bit red channel; reads as (r, 0, 0, 1).
    R8,
    /// 8-bit red and green; reads as (r, g, 0, 1).
    Rg8,
    /// 8-bit red, green and blue.
    Rgb8,
    /// 8-bit red, green, blue and alpha.
    #[default]
    Rgba8,
    /// One 32-bit float red channel.
    Rf,
    /// Four 32-bit float channels.
    Rgbaf,
    /// Four 16-bit float channels.
    Rgbah,
}

impl ImageFormat {
    /// Bytes per texel.
    pub fn bytes_per_pixel(self) -> usize {
        match self {
            Self::L8 | Self::R8 => 1,
            Self::La8 | Self::Rg8 => 2,
            Self::Rgb8 => 3,
            Self::Rgba8 | Self::Rf => 4,
            Self::Rgbah => 8,
            Self::Rgbaf => 16,
        }
    }

    fn is_float(self) -> bool {
        matches!(self, Self::Rf | Self::Rgbaf | Self::Rgbah)
    }
}

/// How a texture made from an image is sampled: as stored (masks, data, normals) or decoded from
/// sRGB (colour; Godot's `source_color` uniforms). Float images are always linear.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ColorSpace {
    /// Sampled as stored.
    #[default]
    Linear,
    /// Decoded from sRGB when sampled.
    Srgb,
}

/// Why an image call was refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ImageError {
    /// A side is 0 or above the texture limit.
    #[error("an image is 1 to {MAX_TEXTURE_SIZE} texels a side, not {0}x{1}")]
    Size(u32, u32),
    /// The data doesn't hold exactly width × height texels.
    #[error("{width}x{height} {format:?} needs {expected} bytes, got {got}")]
    DataLength {
        /// Width.
        width: u32,
        /// Height.
        height: u32,
        /// Format.
        format: ImageFormat,
        /// Bytes needed.
        expected: usize,
        /// Bytes given.
        got: usize,
    },
    /// A texel outside the image.
    #[error("texel ({0}, {1}) is outside the {2}x{3} image")]
    OutOfBounds(i64, i64, u32, u32),
}

/// A CPU image: rows from the top, tightly packed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "script.Image")]
pub struct Image {
    width: u32,
    height: u32,
    format: ImageFormat,
    data: Vec<u8>,
}

impl Image {
    /// A black, transparent image (Godot's `Image.create_empty`).
    pub fn new(width: u32, height: u32, format: ImageFormat) -> Result<Self, ImageError> {
        let len = byte_len(width, height, format)?;
        Ok(Self {
            width,
            height,
            format,
            data: vec![0; len],
        })
    }

    /// An image over `data` (Godot's `Image.create_from_data`).
    pub fn from_data(
        width: u32,
        height: u32,
        format: ImageFormat,
        data: Vec<u8>,
    ) -> Result<Self, ImageError> {
        let expected = byte_len(width, height, format)?;
        if data.len() != expected {
            return Err(ImageError::DataLength {
                width,
                height,
                format,
                expected,
                got: data.len(),
            });
        }
        Ok(Self {
            width,
            height,
            format,
            data,
        })
    }

    /// Mip 0 of a texture as an image: 8-bit RGBA (sRGB bytes stay encoded, as Godot's
    /// `get_image` keeps them), R8, or half-float RGBA.
    pub fn from_texture(texture: &TextureImage) -> Result<Self, ImageError> {
        let format = match texture.format {
            PixelFormat::Rgba8Srgb | PixelFormat::Rgba8Linear => ImageFormat::Rgba8,
            PixelFormat::R8 => ImageFormat::R8,
            PixelFormat::Rgba16Float => ImageFormat::Rgbah,
        };
        Self::from_data(texture.width, texture.height, format, texture.bytes.clone())
    }

    /// Width.
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Height.
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Texel format.
    pub fn format(&self) -> ImageFormat {
        self.format
    }

    /// The texels (Godot's `get_data`).
    pub fn data(&self) -> &[u8] {
        &self.data
    }

    /// Texel (x, y) (Godot's `get_pixel`).
    pub fn pixel(&self, x: i64, y: i64) -> Result<Color, ImageError> {
        let at = self.offset(x, y)?;
        self.texel(at).ok_or(self.out_of_bounds(x, y))
    }

    /// Writes texel (x, y) in the image's format (Godot's `set_pixel`).
    pub fn set_pixel(&mut self, x: i64, y: i64, color: Color) -> Result<(), ImageError> {
        let at = self.offset(x, y)?;
        let size = self.format.bytes_per_pixel();
        let bytes = encode(self.format, color);
        match self.data.get_mut(at..at + size) {
            Some(texel) => {
                texel.copy_from_slice(&bytes[..size]);
                Ok(())
            }
            None => Err(self.out_of_bounds(x, y)),
        }
    }

    /// Sets every texel to `color` (Godot's `fill`).
    pub fn fill(&mut self, color: Color) {
        self.fill_texels(0, 0, self.width, self.height, color);
    }

    /// Sets the texels of a rectangle, clipped to the image, to `color` (Godot's `fill_rect`).
    pub fn fill_rect(&mut self, x: i64, y: i64, width: i64, height: i64, color: Color) {
        let x0 = x.clamp(0, i64::from(self.width));
        let y0 = y.clamp(0, i64::from(self.height));
        let x1 = x
            .saturating_add(width.max(0))
            .clamp(x0, i64::from(self.width));
        let y1 = y
            .saturating_add(height.max(0))
            .clamp(y0, i64::from(self.height));
        // In range by the clamps above.
        let [x0, y0, x1, y1] = [x0, y0, x1, y1].map(|v| v as u32);
        self.fill_texels(x0, y0, x1 - x0, y1 - y0, color);
    }

    /// The image as a texture to create (Godot's `ImageTexture.create_from_image`). Texels
    /// expand to how Godot samples them: L8 as (l, l, l, 1), RG8 as (r, g, 0, 1); float formats
    /// become half floats.
    pub fn to_texture(&self, space: ColorSpace) -> Result<TextureImage, ImageError> {
        let (format, bytes) = self.gpu_texels(0, 0, self.width, self.height, space)?;
        Ok(TextureImage {
            width: self.width,
            height: self.height,
            format,
            bytes,
        })
    }

    /// The whole image as new texels for the texture made from it (Godot's `ImageTexture.update`).
    pub fn to_patch(&self, space: ColorSpace) -> Result<TexturePatch, ImageError> {
        self.to_patch_rect(0, 0, self.width, self.height, space)
    }

    /// A rectangle of the image as new texels for the texture made from it (Unreal's
    /// `UpdateTextureRegions`): send only what changed.
    pub fn to_patch_rect(
        &self,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        space: ColorSpace,
    ) -> Result<TexturePatch, ImageError> {
        let inside = x.checked_add(width).is_some_and(|r| r <= self.width)
            && y.checked_add(height).is_some_and(|b| b <= self.height);
        if !inside || width == 0 || height == 0 {
            return Err(ImageError::OutOfBounds(
                i64::from(x) + i64::from(width),
                i64::from(y) + i64::from(height),
                self.width,
                self.height,
            ));
        }
        let (_, bytes) = self.gpu_texels(x, y, width, height, space)?;
        Ok(TexturePatch {
            x,
            y,
            width,
            height,
            bytes,
        })
    }

    fn offset(&self, x: i64, y: i64) -> Result<usize, ImageError> {
        if x < 0 || y < 0 || x >= i64::from(self.width) || y >= i64::from(self.height) {
            return Err(self.out_of_bounds(x, y));
        }
        // Non-negative and inside the image, so the texel index fits.
        let index = y as usize * self.width as usize + x as usize;
        Ok(index * self.format.bytes_per_pixel())
    }

    fn out_of_bounds(&self, x: i64, y: i64) -> ImageError {
        ImageError::OutOfBounds(x, y, self.width, self.height)
    }

    fn texel(&self, at: usize) -> Option<Color> {
        let t = self.data.get(at..at + self.format.bytes_per_pixel())?;
        Some(decode(self.format, t))
    }

    fn fill_texels(&mut self, x: u32, y: u32, width: u32, height: u32, color: Color) {
        let size = self.format.bytes_per_pixel();
        let bytes = encode(self.format, color);
        let stride = self.width as usize * size;
        for row in y as usize..(y + height) as usize {
            let start = row * stride + x as usize * size;
            let end = start + width as usize * size;
            if let Some(span) = self.data.get_mut(start..end) {
                span.chunks_exact_mut(size)
                    .for_each(|t| t.copy_from_slice(&bytes[..size]));
            }
        }
    }

    /// The texels of a rectangle in the GPU format the image uploads as.
    fn gpu_texels(
        &self,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        space: ColorSpace,
    ) -> Result<(PixelFormat, Vec<u8>), ImageError> {
        byte_len(self.width, self.height, self.format)
            .ok()
            .filter(|len| *len == self.data.len())
            .ok_or(ImageError::DataLength {
                width: self.width,
                height: self.height,
                format: self.format,
                expected: byte_len(self.width, self.height, self.format).unwrap_or(0),
                got: self.data.len(),
            })?;
        let format = gpu_format(self.format, space);
        let mut out =
            Vec::with_capacity(width as usize * height as usize * format.bytes_per_pixel());
        for row in y..y + height {
            for column in x..x + width {
                let at = self.offset(i64::from(column), i64::from(row))?;
                let texel = &self.data[at..at + self.format.bytes_per_pixel()];
                push_gpu_texel(&mut out, self.format, format, texel);
            }
        }
        Ok((format, out))
    }
}

/// The bytes a width × height image of `format` holds, or why it can't exist.
pub(crate) fn byte_len(width: u32, height: u32, format: ImageFormat) -> Result<usize, ImageError> {
    let side = 1..=MAX_TEXTURE_SIZE;
    if !side.contains(&width) || !side.contains(&height) {
        return Err(ImageError::Size(width, height));
    }
    Ok(width as usize * height as usize * format.bytes_per_pixel())
}

/// Godot 4.7's 8-bit write: the value times 255 in double precision, clamped to [0, 255] and
/// truncated (so 0.5 is 127).
fn unorm8(v: f32) -> u8 {
    (f64::from(v) * 255.0).clamp(0.0, 255.0) as u8
}

/// Godot's 8-bit read: the byte over 255 in double precision, narrowed.
fn unit(b: u8) -> f32 {
    (f64::from(b) / 255.0) as f32
}

/// Godot's `Color.get_v`: the largest of r, g and b.
fn value(c: Color) -> f32 {
    c[0].max(c[1]).max(c[2])
}

fn f32_at(t: &[u8], i: usize) -> f32 {
    f32::from_le_bytes([t[i * 4], t[i * 4 + 1], t[i * 4 + 2], t[i * 4 + 3]])
}

fn f16_at(t: &[u8], i: usize) -> f32 {
    half::f16::from_le_bytes([t[i * 2], t[i * 2 + 1]]).to_f32()
}

/// A half float as Godot 4.7 stores one (measured): the mantissa truncated, values too small
/// for a normal half zero, too large ones infinite, NaN kept.
fn half_bits(f: f32) -> u16 {
    let x = f.to_bits();
    let sign = ((x >> 31) as u16) << 15;
    let mantissa = x & 0x7f_ffff;
    let exponent = x & (0xff << 23);
    if exponent >= 0x4780_0000 {
        let nan = mantissa != 0 && exponent == 0xff << 23;
        let mantissa = if nan { 0x7f_ffff } else { 0 };
        sign | (0x1f << 10) | (mantissa >> 13) as u16
    } else if exponent <= 0x3800_0000 {
        0
    } else {
        sign | ((exponent - 0x3800_0000) >> 13) as u16 | (mantissa >> 13) as u16
    }
}

/// A texel of `format` as Godot's `get_pixel` reads it.
fn decode(format: ImageFormat, t: &[u8]) -> Color {
    match format {
        ImageFormat::L8 => [unit(t[0]), unit(t[0]), unit(t[0]), 1.0],
        ImageFormat::La8 => [unit(t[0]), unit(t[0]), unit(t[0]), unit(t[1])],
        ImageFormat::R8 => [unit(t[0]), 0.0, 0.0, 1.0],
        ImageFormat::Rg8 => [unit(t[0]), unit(t[1]), 0.0, 1.0],
        ImageFormat::Rgb8 => [unit(t[0]), unit(t[1]), unit(t[2]), 1.0],
        ImageFormat::Rgba8 => [unit(t[0]), unit(t[1]), unit(t[2]), unit(t[3])],
        ImageFormat::Rf => [f32_at(t, 0), 0.0, 0.0, 1.0],
        ImageFormat::Rgbaf => [0, 1, 2, 3].map(|i| f32_at(t, i)),
        ImageFormat::Rgbah => [0, 1, 2, 3].map(|i| f16_at(t, i)),
    }
}

/// `color` as a texel of `format` (the first `bytes_per_pixel` bytes), as Godot's `set_pixel`.
fn encode(format: ImageFormat, c: Color) -> [u8; 16] {
    let mut out = [0u8; 16];
    match format {
        ImageFormat::L8 => out[0] = unorm8(value(c)),
        ImageFormat::La8 => out[..2].copy_from_slice(&[unorm8(value(c)), unorm8(c[3])]),
        ImageFormat::R8 => out[0] = unorm8(c[0]),
        ImageFormat::Rg8 => out[..2].copy_from_slice(&[unorm8(c[0]), unorm8(c[1])]),
        ImageFormat::Rgb8 => out[..3].copy_from_slice(&[c[0], c[1], c[2]].map(unorm8)),
        ImageFormat::Rgba8 => out[..4].copy_from_slice(&c.map(unorm8)),
        ImageFormat::Rf => out[..4].copy_from_slice(&c[0].to_le_bytes()),
        ImageFormat::Rgbaf => {
            for (i, v) in c.iter().enumerate() {
                out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
        ImageFormat::Rgbah => {
            for (i, v) in c.iter().enumerate() {
                out[i * 2..i * 2 + 2].copy_from_slice(&half_bits(*v).to_le_bytes());
            }
        }
    }
    out
}

/// The texture format an image of `format` uploads as.
fn gpu_format(format: ImageFormat, space: ColorSpace) -> PixelFormat {
    match (format, space) {
        (f, _) if f.is_float() => PixelFormat::Rgba16Float,
        (ImageFormat::R8, ColorSpace::Linear) => PixelFormat::R8,
        (_, ColorSpace::Linear) => PixelFormat::Rgba8Linear,
        (_, ColorSpace::Srgb) => PixelFormat::Rgba8Srgb,
    }
}

/// Appends one texel of `from` in GPU format `to`, expanded as Godot samples it.
fn push_gpu_texel(out: &mut Vec<u8>, from: ImageFormat, to: PixelFormat, t: &[u8]) {
    match to {
        PixelFormat::R8 => out.push(t[0]),
        PixelFormat::Rgba16Float => decode(from, t)
            .iter()
            .for_each(|v| out.extend_from_slice(&half_bits(*v).to_le_bytes())),
        PixelFormat::Rgba8Linear | PixelFormat::Rgba8Srgb => out.extend_from_slice(&match from {
            ImageFormat::L8 => [t[0], t[0], t[0], 255],
            ImageFormat::La8 => [t[0], t[0], t[0], t[1]],
            ImageFormat::R8 => [t[0], 0, 0, 255],
            ImageFormat::Rg8 => [t[0], t[1], 0, 255],
            ImageFormat::Rgb8 => [t[0], t[1], t[2], 255],
            _ => [t[0], t[1], t[2], t[3]],
        }),
    }
}
