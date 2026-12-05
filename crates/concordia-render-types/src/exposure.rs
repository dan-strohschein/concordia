//! Exposure settings and auto-exposure (M16 16.2, ADR-0341): the settings on the `Camera`, the
//! metering histogram's CPU reference (`exposure.slang` must match it; tested), percentile-clipped
//! metering, eye adaptation and the physical-camera EV100 helper.
//!
//! The histogram has [`BINS`] bins of log2 absolute luminance over [`LOG2_MIN`]..[`LOG2_MAX`]
//! (cd/m²); each pixel adds its metering weight (an integer, [`FULL_WEIGHT`] at most, so GPU
//! atomics can't overflow at 8K). The metered EV100 is the weighted mean of log2 luminance between
//! the low and high percentiles plus log2(S / K) = 3 (S = 100, K = 12.5; Lagarde & de Rousiers
//! 2014). Adaptation moves the EV linearly at the speed limit (f-stops per second, Unreal's
//! units), so it never overshoots the target.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// Bins in the metering histogram (Unreal's default histogram size).
pub const BINS: usize = 64;
/// The histogram's lowest log2 luminance (cd/m²); darker pixels fall into the first bin.
pub const LOG2_MIN: f32 = -8.0;
/// The histogram's highest log2 luminance (cd/m²); brighter pixels fall into the last bin.
pub const LOG2_MAX: f32 = 16.0;
/// A pixel's largest metering weight.
pub const FULL_WEIGHT: u32 = 16;
/// The spot meter's radius, in half image heights from the centre.
pub const SPOT_RADIUS: f32 = 0.2;
/// log2(S / K) for ISO 100 and the reflected-light constant K = 12.5.
pub const EV100_OFFSET: f32 = 3.0;

/// How a camera picks its exposure.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
pub enum ExposureMode {
    /// The camera's `exposure_ev100`.
    #[default]
    Manual,
    /// Metered from the image and adapted over time.
    Auto(AutoExposure),
}

/// Which pixels the meter weighs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum Metering {
    /// Every pixel equally.
    #[default]
    Average,
    /// The centre most, falling as 1 − d² to a weight of 1 at one half-height from it.
    CenterWeighted,
    /// Only a circle of `SPOT_RADIUS` half-heights at the centre.
    Spot,
}

/// Auto-exposure settings (Unreal's semantics: speeds in f-stops per second, percentiles,
/// min = max fixes the exposure).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct AutoExposure {
    /// The darkest scene exposure allowed (EV100).
    #[reflect(range(min = -10.0, max = 30.0))]
    pub min_ev100: f32,
    /// The brightest scene exposure allowed (EV100).
    #[reflect(range(min = -10.0, max = 30.0))]
    pub max_ev100: f32,
    /// Adaptation from dark to bright (f-stops per second).
    #[reflect(range(min = 0.01, max = 100.0))]
    pub speed_up: f32,
    /// Adaptation from bright to dark (f-stops per second).
    #[reflect(range(min = 0.01, max = 100.0))]
    pub speed_down: f32,
    /// The percentage of the darkest pixels the meter ignores.
    #[reflect(range(min = 0.0, max = 100.0))]
    pub low_percent: f32,
    /// The percentage below which pixels count (the brightest beyond it are ignored).
    #[reflect(range(min = 0.0, max = 100.0))]
    pub high_percent: f32,
    /// Which pixels the meter weighs.
    pub metering: Metering,
}

impl Default for AutoExposure {
    fn default() -> Self {
        Self {
            min_ev100: -4.0,
            max_ev100: 16.0,
            speed_up: 3.0,
            speed_down: 1.0,
            low_percent: 80.0,
            high_percent: 95.0,
            metering: Metering::Average,
        }
    }
}

/// A camera's exposure: how it is picked and a compensation in stops.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct Exposure {
    /// Manual (the camera's `exposure_ev100`) or auto.
    pub mode: ExposureMode,
    /// Stops brighter (+) or darker (−) than the picked exposure.
    #[reflect(range(min = -15.0, max = 15.0))]
    pub compensation: f32,
}

/// Why exposure settings or inputs were refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ExposureError {
    /// A value was not finite.
    #[error("exposure {field} must be finite, got {value}")]
    NotFinite {
        /// The field's name.
        field: &'static str,
        /// The value given.
        value: f32,
    },
    /// A value broke its rule.
    #[error("exposure {field} {value} must be {rule}")]
    Invalid {
        /// The field's name.
        field: &'static str,
        /// The value given.
        value: f32,
        /// What it must be.
        rule: &'static str,
    },
    /// An image's pixels didn't fill its size.
    #[error("exposure image of {width} × {height} needs {expected} pixels, not {got}")]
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

impl Exposure {
    /// Refuses non-finite or inconsistent settings, naming the field.
    pub fn validate(&self) -> Result<(), ExposureError> {
        let _ = self;
        Ok(())
    }

    /// The auto settings, when the mode is auto.
    pub fn auto(&self) -> Option<&AutoExposure> {
        match &self.mode {
            ExposureMode::Manual => None,
            ExposureMode::Auto(a) => Some(a),
        }
    }
}

impl AutoExposure {
    /// Refuses non-finite or inconsistent settings, naming the field.
    pub fn validate(&self) -> Result<(), ExposureError> {
        Ok(())
    }

    /// The EV100 a view starts from before anything was metered (midway between min and max).
    pub fn start_ev100(&self) -> f32 {
        0.0
    }

    /// The EV100 adaptation heads for: `metered` clamped to min..max.
    pub fn target_ev100(&self, metered: f32) -> f32 {
        metered
    }

    /// One adaptation step of `dt` seconds from `current` toward `target`, linear in EV at the
    /// speed limit (never past the target), clamped to min..max.
    pub fn adapt(&self, current: f32, target: f32, dt: f32) -> Result<f32, ExposureError> {
        let _ = (target, dt);
        Ok(current)
    }
}

/// A metering histogram: per bin, the summed weights of the pixels in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Histogram {
    /// Weighted pixel counts, darkest bin first.
    pub bins: [u32; BINS],
}

impl Default for Histogram {
    fn default() -> Self {
        Self { bins: [0; BINS] }
    }
}

impl Histogram {
    /// The histogram of a pre-exposed `width` × `height` HDR image (rows top to bottom), each
    /// pixel's luminance divided by `exposure` and weighted by `metering`.
    pub fn from_pixels(
        pixels: &[[f32; 3]],
        (width, height): (std::num::NonZeroU32, std::num::NonZeroU32),
        exposure: f32,
        metering: Metering,
    ) -> Result<Self, ExposureError> {
        let _ = (pixels, width, height, exposure, metering);
        Ok(Self::default())
    }

    /// The summed weight of every bin.
    pub fn total(&self) -> u64 {
        self.bins.iter().map(|&b| u64::from(b)).sum()
    }

    /// The metered EV100: the weighted mean log2 luminance between the `low` and `high`
    /// percentiles of the weight, plus [`EV100_OFFSET`]; `None` when nothing was weighed.
    pub fn metered_ev100(&self, low: f32, high: f32) -> Option<f32> {
        let _ = (low, high);
        None
    }
}

/// The bin holding absolute luminance `luminance` (cd/m²); `None` for a non-finite value.
pub fn luminance_bin(luminance: f32) -> Option<usize> {
    let _ = luminance;
    None
}

/// The log2 luminance at bin `bin`'s centre.
pub fn bin_center_log2(bin: usize) -> f32 {
    let _ = bin;
    0.0
}

/// Pixel (`x`, `y`)'s metering weight in a `width` × `height` image (0..=[`FULL_WEIGHT`]).
pub fn metering_weight(metering: Metering, (x, y): (u32, u32), (width, height): (u32, u32)) -> u32 {
    let _ = (metering, x, y, width, height);
    FULL_WEIGHT
}

/// The EV100 of a physical camera: log2(N² / t · 100 / S) for f-number `aperture`, shutter time
/// `shutter_s` (seconds) and sensitivity `iso` (Lagarde & de Rousiers 2014, eq. 9).
pub fn ev100_from_camera(aperture: f32, shutter_s: f32, iso: f32) -> Result<f32, ExposureError> {
    let _ = (aperture, shutter_s, iso);
    Ok(0.0)
}

/// `value`, refused unless finite.
fn finite(field: &'static str, value: f32) -> Result<(), ExposureError> {
    match value.is_finite() {
        true => Ok(()),
        false => Err(ExposureError::NotFinite { field, value }),
    }
}

/// `value`, refused unless `ok`.
fn check(
    field: &'static str,
    value: f32,
    ok: bool,
    rule: &'static str,
) -> Result<(), ExposureError> {
    match ok {
        true => Ok(()),
        false => Err(ExposureError::Invalid { field, value, rule }),
    }
}

/// `value`, refused unless finite and above 0.
fn positive(field: &'static str, value: f32) -> Result<(), ExposureError> {
    finite(field, value)?;
    check(field, value, value > 0.0, "above 0")
}

/// `value`, refused unless a finite percentage.
fn percent(field: &'static str, value: f32) -> Result<(), ExposureError> {
    finite(field, value)?;
    check(field, value, (0.0..=100.0).contains(&value), "in 0..=100")
}
