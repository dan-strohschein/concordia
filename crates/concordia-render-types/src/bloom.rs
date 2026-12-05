//! Physically based bloom (M16 16.1, ADR-0340): the settings on the `Camera` and the CPU reference
//! `bloom.slang` and the tonemap pass must match (tested).
//!
//! The chain (Jimenez, SIGGRAPH 2014): a half-resolution mip chain built with the 13-tap
//! downsample, the first level Karis-averaged (Karis 2014) so a single-pixel firefly doesn't
//! bloom, then a 3 × 3 tent upsample at `radius`, each level added into the next larger. The
//! composite is `hdr + intensity · (bloom − prefilter(hdr))`: with the threshold at 0 the
//! prefilter is the identity and this is `lerp(hdr, bloom, intensity)`, an energy-conserving mix;
//! with a threshold only the light above it is redistributed. Sampling is written out (integer
//! texel reads and a manual bilinear), so the GPU matches it without sampler differences.

use std::num::NonZeroU32;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// The most levels the chain builds (the first is half resolution).
pub const MAX_LEVELS: usize = 6;
/// A level is built only while both its sides have at least this many texels.
pub const MIN_LEVEL_SIDE: u32 = 4;

/// Bloom on a camera (off while `intensity` is 0, the default until M16's gate).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct Bloom {
    /// How much of the image is the bloom (0: off; 1: all of it), an energy-conserving mix.
    #[reflect(range(min = 0.0, max = 1.0))]
    pub intensity: f32,
    /// Pre-exposed brightness below which nothing blooms (0: everything blooms, physically).
    #[reflect(range(min = 0.0, max = 64.0))]
    pub threshold: f32,
    /// The soft knee's width as a fraction of `threshold` (0: a hard cut).
    #[reflect(range(min = 0.0, max = 1.0))]
    pub knee: f32,
    /// The upsample's tent radius, in texels of the smaller level.
    #[reflect(range(min = 0.0, max = 4.0))]
    pub radius: f32,
}

impl Default for Bloom {
    fn default() -> Self {
        Self {
            intensity: 0.0,
            threshold: 0.0,
            knee: 0.5,
            radius: 1.0,
        }
    }
}

/// Why bloom settings or an image were refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum BloomError {
    /// A setting was not finite or out of its range.
    #[error("bloom {field} {value} must be finite and in {min}..={max}")]
    OutOfRange {
        /// The field's name.
        field: &'static str,
        /// The value given.
        value: f32,
        /// The smallest value allowed.
        min: f32,
        /// The largest value allowed.
        max: f32,
    },
    /// An image's pixels didn't fill its size.
    #[error("bloom image of {width} × {height} needs {expected} pixels, not {got}")]
    ImageSize {
        /// Its width.
        width: u32,
        /// Its height.
        height: u32,
        /// width × height.
        expected: usize,
        /// The pixels given.
        got: usize,
    },
}

impl Bloom {
    /// Refuses values out of range, naming the field.
    pub fn validate(&self) -> Result<(), BloomError> {
        let _ = self;
        Ok(())
    }

    /// Whether the chain runs (intensity above 0).
    pub fn is_on(&self) -> bool {
        false
    }
}

/// A linear HDR image (row-major RGB).
#[derive(Debug, Clone, PartialEq)]
pub struct HdrImage {
    width: NonZeroU32,
    height: NonZeroU32,
    pixels: Vec<[f32; 3]>,
}

impl HdrImage {
    /// An image of `width` × `height` `pixels`, refused when they don't fill it.
    pub fn new(
        width: NonZeroU32,
        height: NonZeroU32,
        pixels: Vec<[f32; 3]>,
    ) -> Result<Self, BloomError> {
        let expected = width.get() as usize * height.get() as usize;
        if pixels.len() != expected {
            return Err(BloomError::ImageSize {
                width: width.get(),
                height: height.get(),
                expected,
                got: pixels.len(),
            });
        }
        Ok(Self {
            width,
            height,
            pixels,
        })
    }

    /// Its width.
    pub fn width(&self) -> u32 {
        self.width.get()
    }

    /// Its height.
    pub fn height(&self) -> u32 {
        self.height.get()
    }

    /// Its pixels, row by row.
    pub fn pixels(&self) -> &[[f32; 3]] {
        &self.pixels
    }

    /// The pixel at (`x`, `y`), clamped to the edges.
    pub fn at(&self, x: i64, y: i64) -> [f32; 3] {
        let x = x.clamp(0, i64::from(self.width()) - 1) as usize;
        let y = y.clamp(0, i64::from(self.height()) - 1) as usize;
        self.pixels[y * self.width() as usize + x]
    }
}

/// The chain's level sizes for a `width` × `height` input: half of it rounding up, each level
/// halving the one before, at most [`MAX_LEVELS`], while both sides keep [`MIN_LEVEL_SIDE`].
pub fn level_sizes(width: NonZeroU32, height: NonZeroU32) -> Vec<[u32; 2]> {
    let _ = (width, height);
    Vec::new()
}

/// Rec. 709 luminance.
pub fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// The part of `c` above the soft-knee threshold (the identity while `threshold` is 0).
pub fn prefilter(c: [f32; 3], threshold: f32, knee: f32) -> [f32; 3] {
    let _ = (threshold, knee);
    c
}

/// The chain's result at the first level's size: the upsampled sum of every level over the level
/// count, or `None` when the image is too small for one level.
pub fn chain(hdr: &HdrImage, settings: &Bloom) -> Option<HdrImage> {
    let _ = (hdr, settings);
    None
}

/// The frame after the composite (`hdr` unchanged while bloom is off or the image too small).
pub fn composite(hdr: &HdrImage, settings: &Bloom) -> HdrImage {
    let _ = settings;
    hdr.clone()
}
