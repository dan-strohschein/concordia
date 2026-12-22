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
/// The histogram's lowest log2 luminance (cd/m²); darker lit pixels fall into the first bin.
pub const LOG2_MIN: f32 = -8.0;
/// The histogram's highest log2 luminance (cd/m²); brighter pixels fall into the last bin.
pub const LOG2_MAX: f32 = 16.0;
/// A pixel's largest metering weight.
pub const FULL_WEIGHT: u32 = 16;
/// The spot meter's radius, in half image heights from the centre.
pub const SPOT_RADIUS: f32 = 0.2;
/// log2(S / K) for ISO 100 and the reflected-light constant K = 12.5.
pub const EV100_OFFSET: f32 = 3.0;

/// How a camera picks its exposure (auto by default since M16's gate, ADR-0345).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
pub enum ExposureMode {
    /// The camera's `exposure_ev100`.
    Manual,
    /// Metered from the image and adapted over time.
    Auto(AutoExposure),
}

impl Default for ExposureMode {
    fn default() -> Self {
        Self::Auto(AutoExposure::default())
    }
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
    /// The meter's calibration in stops: how much brighter than the metered middle grey the
    /// target exposure is (Unreal's old Exposure Calibration Constant; Auto only, ADR-0345).
    #[reflect(range(min = -15.0, max = 15.0))]
    pub calibration_ev: f32,
}

/// The default `calibration_ev`, measured so auto-exposure lands near the m9-photon dark room's
/// and atrium's tuned manual EV (ADR-0345).
pub const DEFAULT_CALIBRATION_EV: f32 = 1.5;
/// The largest `calibration_ev` either way (stops).
pub const MAX_CALIBRATION_EV: f32 = 15.0;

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
            calibration_ev: DEFAULT_CALIBRATION_EV,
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
        finite("compensation", self.compensation)?;
        self.auto().map_or(Ok(()), AutoExposure::validate)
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
        finite("auto.min_ev100", self.min_ev100)?;
        finite("auto.max_ev100", self.max_ev100)?;
        finite("auto.calibration_ev", self.calibration_ev)?;
        check(
            "auto.calibration_ev",
            self.calibration_ev,
            self.calibration_ev.abs() <= MAX_CALIBRATION_EV,
            "within ±15 stops",
        )?;
        check(
            "auto.min_ev100",
            self.min_ev100,
            self.min_ev100 <= self.max_ev100,
            "at most max_ev100",
        )?;
        positive("auto.speed_up", self.speed_up)?;
        positive("auto.speed_down", self.speed_down)?;
        percent("auto.low_percent", self.low_percent)?;
        percent("auto.high_percent", self.high_percent)?;
        check(
            "auto.low_percent",
            self.low_percent,
            self.low_percent < self.high_percent,
            "below high_percent",
        )
    }

    /// The EV100 a view starts from before anything was metered (midway between min and max).
    pub fn start_ev100(&self) -> f32 {
        0.5 * (self.min_ev100 + self.max_ev100)
    }

    /// The EV100 adaptation heads for: `metered` less the calibration (brighter by
    /// `calibration_ev` stops), clamped to min..max.
    pub fn target_ev100(&self, metered: f32) -> f32 {
        (metered - self.calibration_ev).clamp(self.min_ev100, self.max_ev100)
    }

    /// One adaptation step of `dt` seconds from `current` toward `target`, linear in EV at the
    /// speed limit (never past the target), clamped to min..max.
    pub fn adapt(&self, current: f32, target: f32, dt: f32) -> Result<f32, ExposureError> {
        finite("current", current)?;
        finite("target", target)?;
        finite("dt", dt)?;
        check("dt", dt, dt >= 0.0, "at least 0")?;
        let (up, down) = (self.speed_up * dt, self.speed_down * dt);
        let diff = target - current;
        let next = match diff {
            d if d > up => current + up,
            d if d < -down => current - down,
            _ => target,
        };
        Ok(next.clamp(self.min_ev100, self.max_ev100))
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
        finite("exposure", exposure)?;
        check("exposure", exposure, exposure > 0.0, "above 0")?;
        let expected = width.get() as usize * height.get() as usize;
        if pixels.len() != expected {
            return Err(ExposureError::ImageSize {
                width: width.get(),
                height: height.get(),
                expected,
                got: pixels.len(),
            });
        }
        let size = (width.get(), height.get());
        let mut histogram = Self::default();
        for (i, p) in pixels.iter().enumerate() {
            let at = (i as u32 % size.0, i as u32 / size.0);
            let weight = metering_weight(metering, at, size);
            let luminance = (0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]) / exposure;
            if let (Some(bin), true) = (luminance_bin(luminance), weight > 0) {
                histogram.bins[bin] += weight;
            }
        }
        Ok(histogram)
    }

    /// The summed weight of every bin.
    pub fn total(&self) -> u64 {
        self.bins.iter().map(|&b| u64::from(b)).sum()
    }

    /// The EV100 below which `percent` of the weight lies (linear inside its bin), as the metering
    /// clips at it (16.7a's `exposure_histogram` view marks it); `percent` is clamped to 0–100.
    /// `None` when nothing was weighed.
    pub fn percentile_ev100(&self, percent: f32) -> Option<f32> {
        let total = self.total();
        if total == 0 || !percent.is_finite() {
            return None;
        }
        let want = total as f64 * f64::from(percent.clamp(0.0, 100.0)) / 100.0;
        let width = (LOG2_MAX - LOG2_MIN) / BINS as f32;
        let mut below = 0.0;
        for (bin, &count) in self.bins.iter().enumerate() {
            let above = below + f64::from(count);
            if count > 0 && above >= want {
                let within = ((want - below) / f64::from(count)).clamp(0.0, 1.0) as f32;
                return Some(LOG2_MIN + (bin as f32 + within) * width + EV100_OFFSET);
            }
            below = above;
        }
        None
    }

    /// The metered EV100: the weighted mean log2 luminance between the `low` and `high`
    /// percentiles of the weight, plus [`EV100_OFFSET`]; `None` when nothing was weighed.
    pub fn metered_ev100(&self, low: f32, high: f32) -> Option<f32> {
        let total = self.total() as f64;
        let (lo, hi) = (
            total * f64::from(low) / 100.0,
            total * f64::from(high) / 100.0,
        );
        let mut below = 0.0;
        let (mut sum, mut weight) = (0.0, 0.0);
        for (bin, &count) in self.bins.iter().enumerate() {
            let above = below + f64::from(count);
            let inside = above.min(hi) - below.max(lo);
            if inside > 0.0 {
                sum += inside * f64::from(bin_center_log2(bin));
                weight += inside;
            }
            below = above;
        }
        (weight > 0.0).then(|| (sum / weight) as f32 + EV100_OFFSET)
    }
}

/// The bin holding absolute luminance `luminance` (cd/m²); `None` for a non-finite value and for
/// no light at all (empty background is not metered, so it can't pin the exposure to its limit).
pub fn luminance_bin(luminance: f32) -> Option<usize> {
    if !luminance.is_finite() || luminance <= 0.0 {
        return None;
    }
    let t = (luminance.log2() - LOG2_MIN) * (BINS as f32 / (LOG2_MAX - LOG2_MIN));
    Some((t.floor().max(0.0) as usize).min(BINS - 1))
}

/// The log2 luminance at bin `bin`'s centre.
pub fn bin_center_log2(bin: usize) -> f32 {
    debug_assert!(bin < BINS, "bin {bin}");
    LOG2_MIN + (bin as f32 + 0.5) * (LOG2_MAX - LOG2_MIN) / BINS as f32
}

/// Pixel (`x`, `y`)'s metering weight in a `width` × `height` image (0..=[`FULL_WEIGHT`]).
pub fn metering_weight(metering: Metering, (x, y): (u32, u32), (width, height): (u32, u32)) -> u32 {
    if metering == Metering::Average {
        return FULL_WEIGHT;
    }
    let h = height as f32;
    let dx = (2.0 * x as f32 + 1.0 - width as f32) / h;
    let dy = (2.0 * y as f32 + 1.0 - h) / h;
    let d2 = dx * dx + dy * dy;
    match metering {
        Metering::CenterWeighted => 1 + (15.0 * (1.0 - d2).max(0.0)).floor() as u32,
        _ if d2 <= SPOT_RADIUS * SPOT_RADIUS => FULL_WEIGHT,
        _ => 0,
    }
}

/// The calibration constant K/S of the exposure 1 / (1.2 · 2^EV100) (Lagarde & de Rousiers 2014).
pub const EXPOSURE_CALIBRATION: f32 = 1.2;

/// The EV100 at which a luminance of `nits` displays 1.0: log2(nits / 1.2) (M21 21.101).
pub fn ev100_displaying_one(nits: f32) -> f32 {
    (nits / EXPOSURE_CALIBRATION).log2()
}

/// The EV100 of a physical camera: log2(N² / t · 100 / S) for f-number `aperture`, shutter time
/// `shutter_s` (seconds) and sensitivity `iso` (Lagarde & de Rousiers 2014, eq. 9).
pub fn ev100_from_camera(aperture: f32, shutter_s: f32, iso: f32) -> Result<f32, ExposureError> {
    positive("aperture", aperture)?;
    positive("shutter_s", shutter_s)?;
    positive("iso", iso)?;
    Ok((aperture * aperture / shutter_s * 100.0 / iso).log2())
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
