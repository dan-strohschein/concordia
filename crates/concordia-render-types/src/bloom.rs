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
//!
//! M21 21.99 adds what Godot's glow has beyond that: a luminance cap on what blooms, per-level
//! weights (Unreal's per-size bloom tints; Godot's `glow_levels`) and blend modes other than the
//! energy-conserving mix ([`BloomBlend`]): additive and replace on the HDR, screen and soft light
//! on the display values after the tonemapper (Godot's `glow_blend_mode`).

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

/// The largest `intensity` of the blends other than [`BloomBlend::Mix`] (Godot's glow_intensity).
pub const MAX_GLOW_INTENSITY: f32 = 8.0;
/// The largest per-level weight.
pub const MAX_LEVEL_WEIGHT: f32 = 16.0;

/// How the bloom meets the image (M21 21.99; Godot's `glow_blend_mode`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum BloomBlend {
    /// `lerp(hdr, bloom, intensity)` above the threshold: energy-conserving (the engine's, Unreal's).
    #[default]
    Mix,
    /// `hdr + intensity · bloom`.
    Additive,
    /// Screen on the display values: `d + g − d · g`, g the tonemapped `intensity · bloom`.
    Screen,
    /// Soft light on the display values: `(1 − 2g) · d² + 2g · d` (the Pegtop form).
    Softlight,
    /// `intensity · bloom` in place of the image.
    Replace,
}

impl BloomBlend {
    /// Whether it blends on the display values, after the tonemapper.
    pub fn on_display(self) -> bool {
        matches!(self, Self::Screen | Self::Softlight)
    }

    /// Its index in the shaders.
    pub fn index(self) -> u32 {
        self as u32
    }
}

/// Bloom on a camera (on by default since M16's gate, ADR-0345; off while `intensity` is 0).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(default)]
#[serde(default, deny_unknown_fields)]
pub struct Bloom {
    /// How much of the image is the bloom (0: off; 1: all of it), an energy-conserving mix; with
    /// another `blend`, the bloom's multiplier (up to [`MAX_GLOW_INTENSITY`]).
    #[reflect(range(min = 0.0, max = 8.0))]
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
    /// How it meets the image (M21 21.99).
    #[serde(skip_serializing_if = "is_mix")]
    pub blend: BloomBlend,
    /// Each level's weight, the half-resolution one first (M21 21.99; Unreal's per-size tints,
    /// Godot's `glow_levels`); all 1: every level weighs the same.
    #[serde(skip_serializing_if = "is_even")]
    pub level_weights: [f32; MAX_LEVELS],
    /// The brightest a pixel blooms as, by its largest channel (M21 21.99; Godot's
    /// `glow_hdr_luminance_cap`); 0: no cap.
    #[serde(skip_serializing_if = "is_zero")]
    #[reflect(range(min = 0.0, max = 1000.0))]
    pub luminance_cap: f32,
    /// The share of the whole image that blooms besides the light above the threshold (M21
    /// 21.99; Godot's `glow_bloom`); 0: only the light above it.
    #[serde(skip_serializing_if = "is_zero")]
    #[reflect(range(min = 0.0, max = 1.0))]
    pub whole_image: f32,
}

fn is_mix(b: &BloomBlend) -> bool {
    *b == BloomBlend::Mix
}

/// Whether every level weighs 1 (the default).
fn is_even(w: &[f32; MAX_LEVELS]) -> bool {
    w.iter().all(concordia_reflect::is_one)
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

impl Default for Bloom {
    fn default() -> Self {
        Self {
            intensity: DEFAULT_INTENSITY,
            threshold: 0.0,
            knee: 0.5,
            radius: 1.0,
            blend: BloomBlend::Mix,
            level_weights: [1.0; MAX_LEVELS],
            luminance_cap: 0.0,
            whole_image: 0.0,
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
        let most = match self.blend {
            BloomBlend::Mix => 1.0,
            _ => MAX_GLOW_INTENSITY,
        };
        let weights = self
            .level_weights
            .map(|w| ("level_weights", w, MAX_LEVEL_WEIGHT));
        let fields = [
            ("intensity", self.intensity, most),
            ("threshold", self.threshold, MAX_THRESHOLD),
            ("knee", self.knee, 1.0),
            ("radius", self.radius, MAX_RADIUS),
            ("luminance_cap", self.luminance_cap, 1000.0),
            ("whole_image", self.whole_image, 1.0),
        ]
        .into_iter()
        .chain(weights);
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

/// `c` scaled down so its largest channel is at most `cap` (0: no cap; M21 21.99).
pub fn capped(c: [f32; 3], cap: f32) -> [f32; 3] {
    let brightness = c[0].max(c[1].max(c[2]));
    match cap > 0.0 && brightness > cap {
        true => c.map(|v| v * (cap / brightness)),
        false => c,
    }
}

/// What pixel `c` puts into the chain: capped at `luminance_cap`, the part above the soft-knee
/// threshold plus `whole_image` of it (M21 21.99; [`prefilter`] while both are 0).
pub fn source(c: [f32; 3], settings: &Bloom) -> [f32; 3] {
    let c = capped(c, settings.luminance_cap);
    let above = prefilter(c, settings.threshold, settings.knee);
    match settings.whole_image > 0.0 {
        true => [0, 1, 2].map(|k| above[k] + c[k] * settings.whole_image),
        false => above,
    }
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
        pixels: hdr.pixels.iter().map(|&c| source(c, settings)).collect(),
        ..hdr.clone()
    };
    let mut downs: Vec<HdrImage> = Vec::with_capacity(sizes.len());
    for (level, &size) in sizes.iter().enumerate() {
        let source = downs.last().unwrap_or(&first);
        downs.push(downsample(source, size, level == 0));
    }
    let w = settings.level_weights;
    let mut up = downs.pop()?;
    let last = downs.len();
    if last > 0 {
        up = weighted(&up, w[last]);
    }
    while let Some(down) = downs.pop() {
        let level = downs.len();
        up = upsample_add(&weighted(&down, w[level]), &up, settings.radius);
    }
    Some(up)
}

/// `image` × `weight` (the same image while the weight is 1).
fn weighted(image: &HdrImage, weight: f32) -> HdrImage {
    match weight == 1.0 {
        true => image.clone(),
        false => HdrImage {
            pixels: image.pixels.iter().map(|p| p.map(|v| v * weight)).collect(),
            ..image.clone()
        },
    }
}

/// The scale on the chain's result in the composite: 1 / the level count, times the only
/// level's weight when there is one (a single level is never weighted in the chain).
pub fn glow_scale(levels: usize, settings: &Bloom) -> f32 {
    let inv = 1.0 / levels.max(1) as f32;
    match levels {
        1 => inv * settings.level_weights[0],
        _ => inv,
    }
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
    let inv_levels = glow_scale(level_sizes(hdr.width, hdr.height).len(), settings);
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

/// One pixel's composite: [`hdr_blend`], then for the display blends [`display_blend`] under the
/// linear-clamp tonemapper (what `bloom_composite_check` computes; the tonemap pass applies the
/// display blends after its own operator).
pub fn composite_pixel(c: [f32; 3], glow: [f32; 3], settings: &Bloom) -> [f32; 3] {
    let hdr = hdr_blend(c, glow, settings);
    match settings.blend.on_display() {
        true => {
            let clamp = |v: [f32; 3]| v.map(|x| x.clamp(0.0, 1.0));
            let g = glow.map(|v| v * settings.intensity);
            display_blend(clamp(hdr), clamp(g), settings.blend)
        }
        false => hdr,
    }
}

/// The blend on the HDR: Mix `c + (glow − source(c)) · intensity`; Additive `c + glow ·
/// intensity`; Replace `glow · intensity`; the display blends leave `c`.
pub fn hdr_blend(c: [f32; 3], glow: [f32; 3], settings: &Bloom) -> [f32; 3] {
    let i = settings.intensity;
    match settings.blend {
        BloomBlend::Mix => {
            let bright = source(c, settings);
            [0, 1, 2].map(|k| c[k] + (glow[k] - bright[k]) * i)
        }
        BloomBlend::Additive => [0, 1, 2].map(|k| c[k] + glow[k] * i),
        BloomBlend::Replace => glow.map(|v| v * i),
        BloomBlend::Screen | BloomBlend::Softlight => c,
    }
}

/// The display blends of display value `d` with the tonemapped glow `g` (both 0..=1): screen
/// `d + g − d·g`, soft light `(1 − 2g)·d² + 2g·d`; the others leave `d`.
pub fn display_blend(d: [f32; 3], g: [f32; 3], blend: BloomBlend) -> [f32; 3] {
    match blend {
        BloomBlend::Screen => [0, 1, 2].map(|k| d[k] + g[k] - d[k] * g[k]),
        BloomBlend::Softlight => {
            [0, 1, 2].map(|k| (1.0 - 2.0 * g[k]) * d[k] * d[k] + 2.0 * g[k] * d[k])
        }
        _ => d,
    }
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
