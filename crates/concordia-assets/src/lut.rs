//! 3D colour LUTs (M16 16.3a): `LutData`, stored GPU-ready as RGBA16F, and its CPU trilinear
//! reference, which the GPU's `lut_sample` (`concordia-render`'s `lut.slang`) matches.

use serde::{Deserialize, Serialize};

/// The smallest and largest LUT sides accepted (a 64³ LUT is 2 MiB as RGBA16F).
pub const LUT_SIZES: std::ops::RangeInclusive<u32> = 2..=64;

/// Side of the built-in identity LUT: its grid points `k / 32` are exact in f16, and a fine grid
/// keeps the GPU's 8-bit filtering weights' error small.
pub const IDENTITY_LUT_SIZE: u32 = 33;

/// Bytes per texel (RGBA16F).
const TEXEL_BYTES: usize = 8;

/// Why a LUT's data is invalid.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum LutError {
    /// The side is outside [`LUT_SIZES`].
    #[error("LUT size {0} is outside 2..=64")]
    Size(u32),
    /// A channel's domain is empty, reversed or not finite.
    #[error("LUT domain: channel {channel} has min {min} and max {max}; min must be below max")]
    Domain {
        /// 0 red, 1 green, 2 blue.
        channel: usize,
        /// Its minimum.
        min: f32,
        /// Its maximum.
        max: f32,
    },
    /// The table doesn't hold size³ entries.
    #[error("LUT of size {size} needs {expected} entries, got {found}")]
    Count {
        /// The side.
        size: u32,
        /// size³.
        expected: usize,
        /// What it holds.
        found: usize,
    },
    /// An entry isn't finite or doesn't fit in f16.
    #[error("LUT entry {index} has {value}, which is not a finite value within ±65504 (f16)")]
    Value {
        /// The entry (red fastest).
        index: usize,
        /// The bad value.
        value: f32,
    },
}

/// A 3D LUT: `size`³ RGB entries over a per-channel input domain, red varying fastest, then green,
/// then blue (the `.cube` order, and a 3D texture's x, y, z), stored as RGBA16F with alpha 1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, concordia_reflect::Reflect)]
pub struct LutData {
    size: u32,
    domain_min: [f32; 3],
    domain_max: [f32; 3],
    title: Option<String>,
    texels: Vec<u8>,
}

impl LutData {
    /// A LUT of side `size` over `domain_min..domain_max` from `rows` (red fastest), validated.
    pub fn new(
        size: u32,
        domain_min: [f32; 3],
        domain_max: [f32; 3],
        rows: &[[f32; 3]],
    ) -> Result<Self, LutError> {
        check_size(size)?;
        check_domain(domain_min, domain_max)?;
        let expected = (size as usize).pow(3);
        if rows.len() != expected {
            return Err(LutError::Count {
                size,
                expected,
                found: rows.len(),
            });
        }
        let mut texels = Vec::with_capacity(expected * TEXEL_BYTES);
        for (index, row) in rows.iter().enumerate() {
            for &value in row {
                if !value.is_finite() || value.abs() > f32::from(half::f16::MAX) {
                    return Err(LutError::Value { index, value });
                }
            }
            for value in [row[0], row[1], row[2], 1.0] {
                texels.extend_from_slice(&half::f16::from_f32(value).to_le_bytes());
            }
        }
        Ok(Self {
            size,
            domain_min,
            domain_max,
            title: None,
            texels,
        })
    }

    /// The identity over 0..1 (`builtin:lut/identity` has size [`IDENTITY_LUT_SIZE`]).
    pub fn identity(size: u32) -> Result<Self, LutError> {
        check_size(size)?;
        let at = |i: u32| i as f32 / (size - 1) as f32;
        let mut rows = Vec::with_capacity((size as usize).pow(3));
        for b in 0..size {
            for g in 0..size {
                for r in 0..size {
                    rows.push([at(r), at(g), at(b)]);
                }
            }
        }
        Self::new(size, [0.0; 3], [1.0; 3], &rows)
    }

    /// The same LUT titled `title` (a `.cube`'s `TITLE`).
    pub fn with_title(mut self, title: Option<String>) -> Self {
        self.title = title;
        self
    }

    /// Checks decoded derived data (a bad DDC entry is an error, never a panic).
    pub fn validate(&self) -> Result<(), LutError> {
        check_size(self.size)?;
        check_domain(self.domain_min, self.domain_max)?;
        let expected = (self.size as usize).pow(3);
        let found = self.texels.len() / TEXEL_BYTES;
        if self.texels.len() != expected * TEXEL_BYTES {
            return Err(LutError::Count {
                size: self.size,
                expected,
                found,
            });
        }
        Ok(())
    }

    /// Entries along each side.
    pub fn size(&self) -> u32 {
        self.size
    }

    /// The input that maps to the first entry, per channel.
    pub fn domain_min(&self) -> [f32; 3] {
        self.domain_min
    }

    /// The input that maps to the last entry, per channel.
    pub fn domain_max(&self) -> [f32; 3] {
        self.domain_max
    }

    /// The `.cube` title, if it had one.
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// The texels as uploaded: RGBA16F little-endian, red fastest, then green, then blue.
    pub fn rgba16f_bytes(&self) -> &[u8] {
        &self.texels
    }

    /// The entry at grid point (`r`, `g`, `b`), clamped to the grid, as stored (f16).
    pub fn texel(&self, r: u32, g: u32, b: u32) -> [f32; 3] {
        let last = self.size.saturating_sub(1);
        let n = self.size as usize;
        let [r, g, b] = [r, g, b].map(|i| i.min(last) as usize);
        let at = ((b * n + g) * n + r) * TEXEL_BYTES;
        debug_assert!(at + TEXEL_BYTES <= self.texels.len(), "validated LUT");
        let Some(texel) = self.texels.get(at..at + 6) else {
            return [0.0; 3];
        };
        [0, 2, 4].map(|i| half::f16::from_le_bytes([texel[i], texel[i + 1]]).to_f32())
    }

    /// Trilinear sample at `rgb`: each channel mapped through the domain to 0..1 and clamped (NaN
    /// reads as the domain's minimum); the GPU samples the same texels at
    /// `(t · (size − 1) + 0.5) / size`.
    pub fn sample(&self, rgb: [f32; 3]) -> [f32; 3] {
        let [(x0, fx), (y0, fy), (z0, fz)] = [0, 1, 2].map(|c| self.cell(c, rgb[c]));
        let lerp = |a: [f32; 3], b: [f32; 3], t: f32| [0, 1, 2].map(|c| a[c] + (b[c] - a[c]) * t);
        let row = |y: u32, z: u32| lerp(self.texel(x0, y, z), self.texel(x0 + 1, y, z), fx);
        let plane = |z: u32| lerp(row(y0, z), row(y0 + 1, z), fy);
        lerp(plane(z0), plane(z0 + 1), fz)
    }

    /// The lower grid index and the fraction towards the next for channel `c` at `value`.
    fn cell(&self, c: usize, value: f32) -> (u32, f32) {
        let (min, max) = (self.domain_min[c], self.domain_max[c]);
        let t = ((value - min) / (max - min)).clamp(0.0, 1.0);
        let t = if t.is_nan() { 0.0 } else { t };
        let x = t * (self.size.saturating_sub(1)) as f32;
        let i = (x.floor() as u32).min(self.size.saturating_sub(2));
        (i, x - i as f32)
    }
}

fn check_size(size: u32) -> Result<(), LutError> {
    match LUT_SIZES.contains(&size) {
        true => Ok(()),
        false => Err(LutError::Size(size)),
    }
}

fn check_domain(min: [f32; 3], max: [f32; 3]) -> Result<(), LutError> {
    match (0..3).find(|&c| !(min[c].is_finite() && max[c].is_finite() && min[c] < max[c])) {
        None => Ok(()),
        Some(channel) => Err(LutError::Domain {
            channel,
            min: min[channel],
            max: max[channel],
        }),
    }
}
