//! Physically based bloom (M16 16.1, ADR-0340): the settings on the `Camera` and the CPU reference
//! `bloom.slang` and the tonemap pass must match (tested).
//!
//! The chain (Jimenez, SIGGRAPH 2014): a half-resolution mip chain built with the 13-tap
//! downsample, the first level Karis-weighted per texel (Karis 2014) so a single-pixel firefly
//! doesn't bloom, then a 3 × 3 tent upsample at `radius`, each level added into the next larger. The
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
/// The largest `threshold`.
const MAX_THRESHOLD: f32 = 64.0;
/// The largest `radius`.
const MAX_RADIUS: f32 = 4.0;
/// The 13-tap downsample's taps (offsets from the destination texel's centre, in source texels,
/// each a 2 × 2 average) and weights: the inner box weighs 0.5, each of the four corner boxes 0.125.
const TAPS: [([i64; 2], f32); 13] = [
    ([-1, -1], 0.125),
    ([1, -1], 0.125),
    ([-1, 1], 0.125),
    ([1, 1], 0.125),
    ([-2, -2], 0.03125),
    ([0, -2], 0.0625),
    ([2, -2], 0.03125),
    ([-2, 0], 0.0625),
    ([0, 0], 0.125),
    ([2, 0], 0.0625),
    ([-2, 2], 0.03125),
    ([0, 2], 0.0625),
    ([2, 2], 0.03125),
];

/// The default intensity, measured on the m9-photon dark room so its look holds (ADR-0345:
/// +0.04 stops, FLIP mean 0.05 against bloom off).
pub const DEFAULT_INTENSITY: f32 = 0.1;

/// Bloom on a camera (on by default since M16's gate, ADR-0345; off while `intensity` is 0).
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
            intensity: DEFAULT_INTENSITY,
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
        let fields = [
            ("intensity", self.intensity, 1.0),
            ("threshold", self.threshold, MAX_THRESHOLD),
            ("knee", self.knee, 1.0),
            ("radius", self.radius, MAX_RADIUS),
        ];
        for (field, value, max) in fields {
            if !(value.is_finite() && (0.0..=max).contains(&value)) {
                return Err(BloomError::OutOfRange {
                    field,
                    value,
                    min: 0.0,
                    max,
                });
            }
        }
        Ok(())
    }

    /// Whether the chain runs (intensity above 0).
    pub fn is_on(&self) -> bool {
        self.intensity > 0.0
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
    let mut size = [width.get(), height.get()];
    let mut levels = Vec::with_capacity(MAX_LEVELS);
    while levels.len() < MAX_LEVELS {
        size = size.map(|s| s.div_ceil(2));
        if size.iter().any(|&s| s < MIN_LEVEL_SIDE) {
            break;
        }
        levels.push(size);
    }
    levels
}

/// Rec. 709 luminance.
pub fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// The part of `c` above the soft-knee threshold (the identity while `threshold` is 0).
pub fn prefilter(c: [f32; 3], threshold: f32, knee: f32) -> [f32; 3] {
    if threshold <= 0.0 {
        return c;
    }
    let k = threshold * knee + 1e-5;
    let brightness = c[0].max(c[1].max(c[2]));
    let soft = (brightness - threshold + k).clamp(0.0, 2.0 * k);
    let soft = soft * soft / (4.0 * k);
    let weight = soft.max(brightness - threshold) / brightness.max(1e-5);
    c.map(|v| v * weight)
}

/// The chain's result at the first level's size: the upsampled sum of every level (the composite
/// divides it by the level count), or `None` when the image is too small for one level.
pub fn chain(hdr: &HdrImage, settings: &Bloom) -> Option<HdrImage> {
    let sizes = level_sizes(hdr.width, hdr.height);
    let first = HdrImage {
        pixels: hdr
            .pixels
            .iter()
            .map(|&c| prefilter(c, settings.threshold, settings.knee))
            .collect(),
        ..hdr.clone()
    };
    let mut downs: Vec<HdrImage> = Vec::with_capacity(sizes.len());
    for (level, &size) in sizes.iter().enumerate() {
        let source = downs.last().unwrap_or(&first);
        downs.push(downsample(source, size, level == 0));
    }
    let mut up = downs.pop()?;
    while let Some(down) = downs.pop() {
        up = upsample_add(&down, &up, settings.radius);
    }
    Some(up)
}

/// The frame after the composite (`hdr` unchanged while bloom is off or the image too small).
pub fn composite(hdr: &HdrImage, settings: &Bloom) -> HdrImage {
    let Some(glow) = glow(hdr, settings) else {
        return hdr.clone();
    };
    let pixels = hdr
        .pixels
        .iter()
        .zip(&glow.pixels)
        .map(|(&c, &g)| composite_pixel(c, g, settings))
        .collect();
    HdrImage {
        pixels,
        ..hdr.clone()
    }
}

/// The chain's glow at each of `hdr`'s pixels (upsampled, divided by the level count), or `None`
/// while bloom is off or the image is too small for one level.
pub fn glow(hdr: &HdrImage, settings: &Bloom) -> Option<HdrImage> {
    if !settings.is_on() {
        return None;
    }
    let bloom = chain(hdr, settings)?;
    let inv_levels = 1.0 / level_sizes(hdr.width, hdr.height).len() as f32;
    let (w, h) = (hdr.width(), hdr.height());
    let pixels = (0..h)
        .flat_map(|y| (0..w).map(move |x| [x, y]))
        .map(|pixel| {
            let p = scaled(pixel, [w, h], [bloom.width(), bloom.height()]);
            tent(&bloom, p, settings.radius).map(|v| v * inv_levels)
        })
        .collect();
    Some(HdrImage {
        pixels,
        ..hdr.clone()
    })
}

/// One pixel's composite: `c + (glow − prefilter(c)) · intensity`.
pub fn composite_pixel(c: [f32; 3], glow: [f32; 3], settings: &Bloom) -> [f32; 3] {
    let bright = prefilter(c, settings.threshold, settings.knee);
    [0, 1, 2].map(|i| c[i] + (glow[i] - bright[i]) * settings.intensity)
}

/// One level of `size` from `source`: the 13 taps, each a 2 × 2 average that on the first level is
/// Karis-weighted (each texel by `1 / (1 + luma)`), so a lone bright texel weighs almost nothing.
fn downsample(source: &HdrImage, size: [u32; 2], karis: bool) -> HdrImage {
    let pixels = (0..size[1])
        .flat_map(|y| (0..size[0]).map(move |x| [x, y]))
        .map(|[x, y]| {
            let centre = [2 * i64::from(x) + 1, 2 * i64::from(y) + 1];
            let mut sum = [0.0f32; 3];
            for ([dx, dy], kernel) in TAPS {
                let tap = corner(source, [centre[0] + dx, centre[1] + dy], karis);
                sum = [0, 1, 2].map(|i| sum[i] + tap[i] * kernel);
            }
            sum
        })
        .collect();
    image(size, pixels)
}

/// The average of the 2 × 2 texels around the texel corner `c`, Karis-weighted when `karis`.
fn corner(source: &HdrImage, [x, y]: [i64; 2], karis: bool) -> [f32; 3] {
    let texels = [
        source.at(x - 1, y - 1),
        source.at(x, y - 1),
        source.at(x - 1, y),
        source.at(x, y),
    ];
    let mut sum = [0.0f32; 3];
    let mut weights = 0.0f32;
    for t in texels {
        let w = match karis {
            true => 1.0 / (1.0 + luma(t)),
            false => 1.0,
        };
        sum = [0, 1, 2].map(|i| sum[i] + t[i] * w);
        weights += w;
    }
    sum.map(|v| v / weights)
}

/// `down` plus `small`'s tent upsample at `radius`.
fn upsample_add(down: &HdrImage, small: &HdrImage, radius: f32) -> HdrImage {
    let (large, little) = (
        [down.width(), down.height()],
        [small.width(), small.height()],
    );
    let pixels = (0..large[1])
        .flat_map(|y| (0..large[0]).map(move |x| [x, y]))
        .zip(&down.pixels)
        .map(|(pixel, &d)| {
            let up = tent(small, scaled(pixel, large, little), radius);
            [0, 1, 2].map(|i| d[i] + up[i])
        })
        .collect();
    image(large, pixels)
}

/// An image of `size` (its pixels are built to fill it).
fn image(size: [u32; 2], pixels: Vec<[f32; 3]>) -> HdrImage {
    debug_assert_eq!(pixels.len(), size[0] as usize * size[1] as usize);
    HdrImage {
        width: NonZeroU32::new(size[0]).unwrap_or(NonZeroU32::MIN),
        height: NonZeroU32::new(size[1]).unwrap_or(NonZeroU32::MIN),
        pixels,
    }
}

/// Where texel `pixel` of a `large` image's centre falls in a `small` one (texel units).
fn scaled(pixel: [u32; 2], large: [u32; 2], small: [u32; 2]) -> [f32; 2] {
    [0, 1].map(|i| (pixel[i] as f32 + 0.5) * (small[i] as f32 / large[i] as f32))
}

/// The 3 × 3 tent (1 2 1 / 16) over `image` around `p`, `radius` texels apart.
fn tent(image: &HdrImage, p: [f32; 2], radius: f32) -> [f32; 3] {
    let mut sum = [0.0f32; 3];
    for j in -1i32..=1 {
        for i in -1i32..=1 {
            let w = ((2 - i.abs()) * (2 - j.abs())) as f32;
            let at = [p[0] + i as f32 * radius, p[1] + j as f32 * radius];
            let b = bilinear(image, at);
            sum = [0, 1, 2].map(|c| sum[c] + b[c] * w);
        }
    }
    sum.map(|v| v / 16.0)
}

/// `image` at continuous texel coordinate `p` (texel centres at i + 0.5), bilinearly, clamped.
fn bilinear(image: &HdrImage, p: [f32; 2]) -> [f32; 3] {
    let q = [p[0] - 0.5, p[1] - 0.5];
    let f0 = q.map(f32::floor);
    let t = [q[0] - f0[0], q[1] - f0[1]];
    let (x, y) = (f0[0] as i64, f0[1] as i64);
    let (a, b) = (image.at(x, y), image.at(x + 1, y));
    let (c, d) = (image.at(x, y + 1), image.at(x + 1, y + 1));
    [0, 1, 2].map(|i| {
        let top = a[i] + (b[i] - a[i]) * t[0];
        let bottom = c[i] + (d[i] - c[i]) * t[0];
        top + (bottom - top) * t[1]
    })
}
