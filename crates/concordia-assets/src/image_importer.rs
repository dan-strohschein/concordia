//! PNG, JPEG and Radiance HDR → `TextureData` with a box-filtered mip chain.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::data::{TextureData, TextureFormat};
use crate::error::AssetError;
use crate::importer::{Artifact, AssetKind, ImportInput, ImportOutput, Importer, encode};

/// How 8-bit pixels are encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum ColorSpace {
    /// Color data (base color, emissive).
    #[default]
    Srgb,
    /// Non-color data (normals, roughness, masks).
    Linear,
}

/// Image import settings (in the sidecar).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct ImageSettings {
    /// Color space of 8-bit images (HDR is always linear float).
    pub color_space: ColorSpace,
    /// Build the full mip chain.
    pub generate_mips: bool,
    /// Treat as a normal map (linear, renormalized mips).
    pub normal_map: bool,
    /// Channel repacking applied to 8-bit images before mips (identity: omitted).
    #[serde(skip_serializing_if = "ChannelMap::is_identity")]
    pub channels: ChannelMap,
}

/// Where an output channel comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum ChannelSource {
    /// The source's red channel.
    R,
    /// The source's green channel.
    G,
    /// The source's blue channel.
    B,
    /// The source's alpha channel.
    A,
    /// Constant 0.
    Zero,
    /// Constant 1 (255).
    One,
}

/// Swizzle plus per-channel invert (`1 - x`), e.g. a DirectX normal map's inverted green.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ChannelMap {
    /// Source of the output's R, G, B and A.
    pub swizzle: [ChannelSource; 4],
    /// Invert the output's R, G, B and A after the swizzle.
    pub invert: [bool; 4],
}

impl Default for ChannelMap {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl ChannelMap {
    /// RGBA unchanged.
    pub const IDENTITY: Self = Self {
        swizzle: [
            ChannelSource::R,
            ChannelSource::G,
            ChannelSource::B,
            ChannelSource::A,
        ],
        invert: [false; 4],
    };

    /// Whether it leaves pixels unchanged.
    pub fn is_identity(&self) -> bool {
        *self == Self::IDENTITY
    }

    /// Repacks RGBA8 pixels in place.
    pub fn apply_rgba8(&self, pixels: &mut [u8]) {
        if self.is_identity() {
            return;
        }
        for texel in pixels.as_chunks_mut::<4>().0 {
            let src = *texel;
            for (c, out) in texel.iter_mut().enumerate() {
                let v = match self.swizzle[c] {
                    ChannelSource::R => src[0],
                    ChannelSource::G => src[1],
                    ChannelSource::B => src[2],
                    ChannelSource::A => src[3],
                    ChannelSource::Zero => 0,
                    ChannelSource::One => 255,
                };
                *out = if self.invert[c] { 255 - v } else { v };
            }
        }
    }
}

impl Default for ImageSettings {
    fn default() -> Self {
        Self {
            color_space: ColorSpace::Srgb,
            generate_mips: true,
            normal_map: false,
            channels: ChannelMap::IDENTITY,
        }
    }
}

/// The image importer.
#[derive(Debug, Clone, Copy, Default)]
pub struct ImageImporter;

impl Importer for ImageImporter {
    fn name(&self) -> &'static str {
        "image"
    }

    fn version(&self) -> u32 {
        1
    }
    fn output_types(&self) -> Vec<&'static concordia_reflect::TypeInfo> {
        vec![<crate::TextureData as concordia_reflect::Reflect>::type_info()]
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["png", "jpg", "jpeg", "hdr"]
    }

    fn default_settings(&self) -> serde_json::Value {
        serde_json::to_value(ImageSettings::default()).unwrap_or_default()
    }

    fn import(&self, input: ImportInput<'_>) -> Result<ImportOutput, AssetError> {
        let settings: ImageSettings =
            serde_json::from_value(input.settings.clone()).map_err(|e| AssetError::Import {
                path: input.path.to_path_buf(),
                reason: format!("settings: {e}"),
            })?;
        let texture = decode(input.bytes, &settings).map_err(|reason| AssetError::Import {
            path: input.path.to_path_buf(),
            reason,
        })?;
        let mut output = ImportOutput::default();
        output.artifacts.insert(
            String::new(),
            Artifact {
                kind: AssetKind::Texture,
                bytes: encode(&texture)?,
            },
        );
        Ok(output)
    }
}

/// Decodes image bytes into a texture (used by the glTF importer for embedded images too).
pub fn decode(bytes: &[u8], settings: &ImageSettings) -> Result<TextureData, String> {
    let image = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    let (width, height) = (image.width(), image.height());
    let hdr = matches!(
        image.color(),
        image::ColorType::Rgb32F | image::ColorType::Rgba32F
    );
    if hdr && !settings.channels.is_identity() {
        return Err("channel maps apply to 8-bit images only, not HDR".into());
    }
    let (format, mip0) = match hdr {
        true => (
            TextureFormat::Rgba16Float,
            half_bytes(&image.to_rgba32f().into_raw()),
        ),
        false => {
            let linear = settings.normal_map || settings.color_space == ColorSpace::Linear;
            (
                if linear {
                    TextureFormat::Rgba8Linear
                } else {
                    TextureFormat::Rgba8Srgb
                },
                {
                    let mut pixels = image.to_rgba8().into_raw();
                    settings.channels.apply_rgba8(&mut pixels);
                    pixels
                },
            )
        }
    };
    let mips = match settings.generate_mips && !hdr {
        true => crate::mips::mip_chain(mip0, (width, height), format, None, settings.normal_map),
        false => vec![mip0],
    };
    Ok(TextureData {
        width,
        height,
        format,
        mips,
    })
}

/// f32 RGBA → IEEE half RGBA bytes (round to nearest even via f32 bit manipulation).
fn half_bytes(values: &[f32]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|v| f32_to_f16(*v).to_le_bytes())
        .collect()
}

fn f32_to_f16(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let mant = bits & 0x7f_ffff;
    if exp == 0xff {
        return sign | 0x7c00 | if mant != 0 { 0x200 } else { 0 };
    }
    let e = exp - 127 + 15;
    if e >= 0x1f {
        return sign | 0x7c00;
    }
    if e <= 0 {
        if e < -10 {
            return sign;
        }
        let m = (mant | 0x80_0000) >> (1 - e);
        return sign | ((m + 0x1000) >> 13) as u16;
    }
    let half = sign | ((e as u16) << 10) | (mant >> 13) as u16;
    half + ((mant & 0x1fff) > 0x1000 || (mant & 0x3fff) == 0x3000) as u16
}
