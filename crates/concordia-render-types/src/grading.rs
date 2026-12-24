//! Colour grading (M16 16.3b, ADR-0342): the settings on the `Camera` and the CPU reference that
//! `grade.slang` and the tonemap pass must match (tested).
//!
//! Scene-referred, as Unreal's Color Grading (Epic's public docs): white balance and the grading
//! set act on the pre-exposed linear HDR (after bloom's composite) **before** the tonemapper; the
//! 3D LUT acts on the display values **after** it, blended by `lut_intensity`.
//!
//! - White balance is a von Kries adaptation in Bradford's cone space (Lam 1985) from the white
//!   of `temperature` (the Planckian locus, Kim et al. 2002's cubic fit) moved `tint` across the
//!   locus in CIE 1960 uv, to the 6500 K white: "the temperature of the light in the scene", so
//!   values below 6500 K cool the image and values above warm it (Unreal's default White Balance).
//! - Each correction set holds RGB plus a luminance channel (`w`), combined as Unreal's: products
//!   for saturation, contrast, gamma and gain (`rgb · w`, global × range) and sums for offset.
//! - Per set: saturation around the pixel's luminance, contrast around middle grey (0.18), then
//!   `x^(1/gamma)`, `· gain`, `+ offset`.
//! - Shadows, midtones and highlights are weighted by luminance: shadows fade out by
//!   `shadows_max`, highlights fade in from `highlights_min` to 1, midtones take the rest.
//!
//! Luminance is Rec. 709's (the working space's primaries), as bloom's.
//!
//! [`DisplayAdjustment`] (M21 21.99) is Godot's `adjustment_*` stage, which Unreal has no twin
//! of: brightness, contrast (around 0.5) and saturation on the sRGB-encoded display values,
//! after the tonemapper and the LUT.

use concordia_assets::{AssetRef, LutData};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::Tonemap;

/// Contrast's pivot: middle grey.
pub const MIDDLE_GREY: f32 = 0.18;
/// The largest value a correction step yields (half float's largest, the HDR target's), so
/// extreme powers stay finite and a zero range weight never meets infinity.
pub const MAX_GRADED: f32 = 65504.0;
/// The white balance's neutral temperature (K).
pub const NEUTRAL_TEMPERATURE: f32 = 6500.0;
/// Rec. 709 luminance weights (linear).
pub const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];
/// The coldest and hottest temperatures the locus fit covers (K).
const TEMPERATURE_RANGE: (f32, f32) = (1667.0, 25000.0);
/// How far a tint of ±1 moves the white off the locus (CIE 1960 Duv).
const TINT_DUV: f64 = 0.05;

/// White balance: the scene light's colour temperature and its green–magenta tint.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct WhiteBalance {
    /// The scene light's temperature in kelvin (6500: neutral; lower cools, higher warms).
    #[reflect(range(min = 1667.0, max = 25000.0))]
    pub temperature: f32,
    /// Green (−) to magenta (+) correction (0: none).
    #[reflect(range(min = -1.0, max = 1.0))]
    pub tint: f32,
}

impl Default for WhiteBalance {
    fn default() -> Self {
        Self {
            temperature: NEUTRAL_TEMPERATURE,
            tint: 0.0,
        }
    }
}

/// One correction set: each value is RGB plus a luminance channel (`w`) applied to all three.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct ColorCorrection {
    /// Purity around the luminance (1: none; 0: grey).
    pub saturation: [f32; 4],
    /// Contrast around middle grey (1: none).
    pub contrast: [f32; 4],
    /// Midtone power, `x^(1/gamma)` (1: none).
    pub gamma: [f32; 4],
    /// Multiplier (1: none).
    pub gain: [f32; 4],
    /// Added after the gain (0: none).
    pub offset: [f32; 4],
}

impl Default for ColorCorrection {
    fn default() -> Self {
        Self {
            saturation: [1.0; 4],
            contrast: [1.0; 4],
            gamma: [1.0; 4],
            gain: [1.0; 4],
            offset: [0.0; 4],
        }
    }
}

/// Colour grading on a camera (the identity by default).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct Grading {
    /// White balance (before the corrections).
    pub white_balance: WhiteBalance,
    /// Applies to every tonal range.
    pub global: ColorCorrection,
    /// Applies to the shadows (luminance under `shadows_max`).
    pub shadows: ColorCorrection,
    /// Applies to what the shadows and highlights leave.
    pub midtones: ColorCorrection,
    /// Applies to the highlights (luminance over `highlights_min`).
    pub highlights: ColorCorrection,
    /// Luminance at which the shadows' weight reaches 0.
    #[reflect(range(min = 0.001, max = 1.0))]
    pub shadows_max: f32,
    /// Luminance at which the highlights' weight starts to rise (it reaches 1 at 1).
    #[reflect(range(min = 0.001, max = 0.999))]
    pub highlights_min: f32,
    /// A 3D LUT (`.cube`) applied to the display values after the tonemapper.
    pub lut: Option<AssetRef>,
    /// How much of the LUT's result is used (0: none; 1: all).
    #[reflect(range(min = 0.0, max = 1.0))]
    pub lut_intensity: f32,
    /// Brightness, contrast and saturation on the display values after the tonemapper (Godot's
    /// adjustments; M21 21.99). The identity by default.
    #[serde(skip_serializing_if = "concordia_reflect::is_default")]
    pub display: DisplayAdjustment,
}

/// Godot's post-tonemap adjustments (M21 21.99): on the sRGB-encoded display value `e`, then
/// `e · brightness`, `0.5 + (e − 0.5) · contrast`, `y + (e − y) · saturation` (y its Rec. 709
/// luminance), clamped to 0..=1.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(default)]
#[serde(default, deny_unknown_fields)]
pub struct DisplayAdjustment {
    /// Multiplier on the encoded value (1: none).
    #[reflect(range(min = 0.0, max = 8.0))]
    pub brightness: f32,
    /// Contrast around 0.5 (1: none).
    #[reflect(range(min = 0.0, max = 8.0))]
    pub contrast: f32,
    /// Saturation around the luminance (1: none; 0: grey).
    #[reflect(range(min = 0.0, max = 8.0))]
    pub saturation: f32,
}

impl Default for DisplayAdjustment {
    fn default() -> Self {
        Self {
            brightness: 1.0,
            contrast: 1.0,
            saturation: 1.0,
        }
    }
}

impl DisplayAdjustment {
    /// Whether it changes anything.
    pub fn adjusts(&self) -> bool {
        *self != Self::default()
    }

    /// Refuses values out of range.
    pub fn validate(&self) -> Result<(), GradingError> {
        check("display.brightness", self.brightness, (0.0, 8.0))?;
        check("display.contrast", self.contrast, (0.0, 8.0))?;
        check("display.saturation", self.saturation, (0.0, 8.0))
    }

    /// Adjusts linear display value `display` (0..=1) as `grade.slang`'s `grade_display` does.
    pub fn apply(&self, display: [f32; 3]) -> [f32; 3] {
        let e = display.map(|v| crate::tonemap::srgb_encode(v.clamp(0.0, 1.0)) * self.brightness);
        let e = e.map(|v| 0.5 + (v - 0.5) * self.contrast);
        let y = luma(e);
        e.map(|v| crate::tonemap::srgb_decode((y + (v - y) * self.saturation).clamp(0.0, 1.0)))
    }
}

impl Default for Grading {
    fn default() -> Self {
        Self {
            white_balance: WhiteBalance::default(),
            global: ColorCorrection::default(),
            shadows: ColorCorrection::default(),
            midtones: ColorCorrection::default(),
            highlights: ColorCorrection::default(),
            shadows_max: 0.09,
            highlights_min: 0.5,
            lut: None,
            lut_intensity: 1.0,
            display: DisplayAdjustment::default(),
        }
    }
}

/// Why grading settings were refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum GradingError {
    /// A setting was not finite or out of its range.
    #[error("grading {field} {value} must be finite and in {min}..={max}")]
    OutOfRange {
        /// The field's path (e.g. `midtones.gamma[2]`).
        field: String,
        /// The value given.
        value: f32,
        /// The smallest value allowed.
        min: f32,
        /// The largest value allowed.
        max: f32,
    },
    /// The shadows' range ends above where the highlights' begins.
    #[error("grading shadows_max {shadows_max} must not exceed highlights_min {highlights_min}")]
    Overlap {
        /// `shadows_max`.
        shadows_max: f32,
        /// `highlights_min`.
        highlights_min: f32,
    },
}

/// Each correction field's name and allowed range.
const CORRECTION_RANGES: [(&str, f32, f32); 5] = [
    ("saturation", 0.0, 2.0),
    ("contrast", 0.01, 2.0),
    ("gamma", 0.01, 2.0),
    ("gain", 0.0, 2.0),
    ("offset", -1.0, 1.0),
];

fn check(field: impl Into<String>, value: f32, (min, max): (f32, f32)) -> Result<(), GradingError> {
    match value.is_finite() && (min..=max).contains(&value) {
        true => Ok(()),
        false => Err(GradingError::OutOfRange {
            field: field.into(),
            value,
            min,
            max,
        }),
    }
}

impl ColorCorrection {
    /// The fields in `CORRECTION_RANGES`' order.
    fn fields(&self) -> [[f32; 4]; 5] {
        [
            self.saturation,
            self.contrast,
            self.gamma,
            self.gain,
            self.offset,
        ]
    }

    /// Refuses values out of range, naming the field as `<set>.<field>[<channel>]`.
    fn validate(&self, set: &str) -> Result<(), GradingError> {
        for ((name, min, max), values) in CORRECTION_RANGES.iter().zip(self.fields()) {
            for (channel, value) in values.into_iter().enumerate() {
                check(format!("{set}.{name}[{channel}]"), value, (*min, *max))?;
            }
        }
        Ok(())
    }
}

impl Grading {
    /// Refuses values out of range, naming the field.
    pub fn validate(&self) -> Result<(), GradingError> {
        let wb = &self.white_balance;
        check(
            "white_balance.temperature",
            wb.temperature,
            TEMPERATURE_RANGE,
        )?;
        check("white_balance.tint", wb.tint, (-1.0, 1.0))?;
        for (set, correction) in self.sets() {
            correction.validate(set)?;
        }
        check("shadows_max", self.shadows_max, (0.001, 1.0))?;
        check("highlights_min", self.highlights_min, (0.001, 0.999))?;
        check("lut_intensity", self.lut_intensity, (0.0, 1.0))?;
        self.display.validate()?;
        match self.shadows_max <= self.highlights_min {
            true => Ok(()),
            false => Err(GradingError::Overlap {
                shadows_max: self.shadows_max,
                highlights_min: self.highlights_min,
            }),
        }
    }

    /// The four correction sets by name.
    fn sets(&self) -> [(&'static str, &ColorCorrection); 4] {
        [
            ("global", &self.global),
            ("shadows", &self.shadows),
            ("midtones", &self.midtones),
            ("highlights", &self.highlights),
        ]
    }

    /// Whether white balance or a correction changes the HDR (otherwise the pass skips them).
    pub fn grades(&self) -> bool {
        self.white_balance != WhiteBalance::default()
            || self
                .sets()
                .iter()
                .any(|(_, c)| **c != ColorCorrection::default())
    }

    /// The LUT to apply after the tonemapper, if any and with a non-zero intensity.
    pub fn applied_lut(&self) -> Option<&AssetRef> {
        self.lut.as_ref().filter(|_| self.lut_intensity > 0.0)
    }

    /// The folded constants the shader reads (global combined into each range).
    pub fn constants(&self) -> GradeConstants {
        let range = |r: &ColorCorrection| CorrectionSet::combined(&self.global, r);
        GradeConstants {
            white_balance: white_balance(self.white_balance),
            sets: [
                range(&self.shadows),
                range(&self.midtones),
                range(&self.highlights),
            ],
            shadows_max: self.shadows_max,
            highlights_min: self.highlights_min,
        }
    }
}

/// One range's correction with the luminance channel and the global set folded in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CorrectionSet {
    /// Saturation per channel.
    pub saturation: [f32; 3],
    /// Contrast per channel.
    pub contrast: [f32; 3],
    /// Gamma per channel.
    pub gamma: [f32; 3],
    /// Gain per channel.
    pub gain: [f32; 3],
    /// Offset per channel.
    pub offset: [f32; 3],
}

impl Default for CorrectionSet {
    fn default() -> Self {
        Self {
            saturation: [1.0; 3],
            contrast: [1.0; 3],
            gamma: [1.0; 3],
            gain: [1.0; 3],
            offset: [0.0; 3],
        }
    }
}

impl CorrectionSet {
    /// `global` and `range` combined: products for the multiplicative values, sums for offset.
    pub fn combined(global: &ColorCorrection, range: &ColorCorrection) -> Self {
        let product = |g: [f32; 4], r: [f32; 4]| [0, 1, 2].map(|c| g[c] * g[3] * (r[c] * r[3]));
        let sum = |g: [f32; 4], r: [f32; 4]| [0, 1, 2].map(|c| g[c] + g[3] + (r[c] + r[3]));
        Self {
            saturation: product(global.saturation, range.saturation),
            contrast: product(global.contrast, range.contrast),
            gamma: product(global.gamma, range.gamma),
            gain: product(global.gain, range.gain),
            offset: sum(global.offset, range.offset),
        }
    }
}

/// What the shader's grade needs: the white balance matrix and the three ranges' sets.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GradeConstants {
    /// Linear RGB → white-balanced linear RGB (rows).
    pub white_balance: [[f32; 3]; 3],
    /// Shadows, midtones and highlights.
    pub sets: [CorrectionSet; 3],
    /// See [`Grading::shadows_max`].
    pub shadows_max: f32,
    /// See [`Grading::highlights_min`].
    pub highlights_min: f32,
}

impl GradeConstants {
    /// Grades pre-exposed linear HDR `c`: white balance, then the luminance-weighted ranges.
    pub fn apply(&self, c: [f32; 3]) -> [f32; 3] {
        let balanced = mul(&self.white_balance, c);
        let weights = range_weights(luma(balanced), self.shadows_max, self.highlights_min);
        let mut out = [0.0; 3];
        for (set, w) in self.sets.iter().zip(weights) {
            let graded = correct(balanced, set);
            (0..3).for_each(|k| out[k] += graded[k] * w);
        }
        out
    }
}

/// Rec. 709 luminance of linear `c`.
pub fn luma(c: [f32; 3]) -> f32 {
    c[0] * LUMA[0] + c[1] * LUMA[1] + c[2] * LUMA[2]
}

fn mul(m: &[[f32; 3]; 3], v: [f32; 3]) -> [f32; 3] {
    m.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

/// Hermite smoothstep of `x` from `e0` to `e1` (`e0 < e1`).
fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    debug_assert!(e0 < e1, "smoothstep edges {e0} {e1}");
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The shadows', midtones' and highlights' weights at luminance `luma` (they sum to 1).
pub fn range_weights(luma: f32, shadows_max: f32, highlights_min: f32) -> [f32; 3] {
    let shadows = 1.0 - smoothstep(0.0, shadows_max, luma);
    let highlights = smoothstep(highlights_min, 1.0, luma);
    [shadows, 1.0 - shadows - highlights, highlights]
}

/// One set's correction of `c`: saturation, contrast, gamma, gain, offset (each step within
/// 0..=`MAX_GRADED`).
pub fn correct(c: [f32; 3], set: &CorrectionSet) -> [f32; 3] {
    let y = luma(c);
    let bound = |v: f32| v.clamp(0.0, MAX_GRADED);
    [0, 1, 2].map(|k| {
        let saturated = bound(y + (c[k] - y) * set.saturation[k]);
        let contrasted = bound((saturated / MIDDLE_GREY).powf(set.contrast[k]) * MIDDLE_GREY);
        let gamma = bound(contrasted.powf(1.0 / set.gamma[k]));
        bound(gamma * set.gain[k] + set.offset[k])
    })
}

/// Linear sRGB (D65) → CIE XYZ.
const RGB_TO_XYZ: [[f64; 3]; 3] = [
    [0.412_456_4, 0.357_576_1, 0.180_437_5],
    [0.212_672_9, 0.715_152_2, 0.072_175_0],
    [0.019_333_9, 0.119_192_0, 0.950_304_1],
];
/// CIE XYZ → Bradford cone responses (Lam 1985).
const BRADFORD: [[f64; 3]; 3] = [
    [0.8951, 0.2664, -0.1614],
    [-0.7502, 1.7135, 0.0367],
    [0.0389, -0.0685, 1.0296],
];

/// The white balance matrix for `wb`: exactly the identity at 6500 K and no tint.
pub fn white_balance(wb: WhiteBalance) -> [[f32; 3]; 3] {
    let source = white_xy(wb.temperature as f64, wb.tint as f64);
    let target = white_xy(NEUTRAL_TEMPERATURE as f64, 0.0);
    if source == target {
        return [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    }
    let cone = |xy| mul64(&BRADFORD, xyz(xy));
    let (from, to) = (cone(source), cone(target));
    let scale = [0, 1, 2].map(|k| {
        let mut row = [0.0; 3];
        row[k] = to[k] / from[k];
        row
    });
    let forward = matmul(&BRADFORD, &RGB_TO_XYZ);
    let m = matmul(&inverse(&forward), &matmul(&scale, &forward));
    m.map(|row| row.map(|v| v as f32))
}

/// The linear sRGB colour (luminance 1) of the white `wb` names: what the balance neutralises.
pub fn white_rgb(wb: WhiteBalance) -> [f32; 3] {
    let rgb = mul64(
        &inverse(&RGB_TO_XYZ),
        xyz(white_xy(wb.temperature as f64, wb.tint as f64)),
    );
    rgb.map(|v| v as f32)
}

/// The CIE xy of the Planckian locus at `t` kelvin (Kim et al. 2002), moved `tint` · `TINT_DUV`
/// across it in CIE 1960 uv (positive towards green, so the balance pushes towards magenta).
fn white_xy(t: f64, tint: f64) -> [f64; 2] {
    let on_locus = planck_xy(t);
    if tint == 0.0 {
        return on_locus;
    }
    let [u, v] = uv(on_locus);
    let [u2, v2] = uv(planck_xy(t + 1.0));
    let (du, dv) = (u2 - u, v2 - v);
    let len = (du * du + dv * dv).sqrt();
    // u falls as the temperature rises over the whole fit (1667–25000 K), so this normal points
    // up in v (towards green).
    debug_assert!(du < 0.0, "the locus runs towards lower u at {t} K");
    let (nu, nv) = (dv / len, -du / len);
    xy_from_uv([u + nu * tint * TINT_DUV, v + nv * tint * TINT_DUV])
}

/// Kim et al.'s cubic fit of the Planckian locus (valid for 1667–25000 K).
fn planck_xy(t: f64) -> [f64; 2] {
    let (t2, t3) = (t * t, t * t * t);
    let x = match t <= 4000.0 {
        true => -0.266_123_9e9 / t3 - 0.234_358_9e6 / t2 + 0.877_695_6e3 / t + 0.179_910,
        false => -3.025_846_9e9 / t3 + 2.107_037_9e6 / t2 + 0.222_634_7e3 / t + 0.240_390,
    };
    let (x2, x3) = (x * x, x * x * x);
    let y = if t <= 2222.0 {
        -1.106_381_4 * x3 - 1.348_110_20 * x2 + 2.185_558_32 * x - 0.202_196_83
    } else if t <= 4000.0 {
        -0.954_947_6 * x3 - 1.374_185_93 * x2 + 2.091_370_15 * x - 0.167_488_67
    } else {
        3.081_758_0 * x3 - 5.873_386_70 * x2 + 3.751_129_97 * x - 0.370_014_83
    };
    [x, y]
}

fn uv([x, y]: [f64; 2]) -> [f64; 2] {
    let d = -2.0 * x + 12.0 * y + 3.0;
    [4.0 * x / d, 6.0 * y / d]
}

fn xy_from_uv([u, v]: [f64; 2]) -> [f64; 2] {
    let d = 2.0 * u - 8.0 * v + 4.0;
    [3.0 * u / d, 2.0 * v / d]
}

/// XYZ of chromaticity `xy` at Y = 1.
fn xyz([x, y]: [f64; 2]) -> [f64; 3] {
    [x / y, 1.0, (1.0 - x - y) / y]
}

fn mul64(m: &[[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    m.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2])
}

fn matmul(a: &[[f64; 3]; 3], b: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    [0, 1, 2].map(|i| [0, 1, 2].map(|j| (0..3).map(|k| a[i][k] * b[k][j]).sum()))
}

/// The inverse of an invertible 3 × 3 matrix (the constant ones above).
fn inverse(m: &[[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let c = |r: usize, k: usize| {
        let (r1, r2) = ((r + 1) % 3, (r + 2) % 3);
        let (k1, k2) = ((k + 1) % 3, (k + 2) % 3);
        m[r1][k1] * m[r2][k2] - m[r1][k2] * m[r2][k1]
    };
    let det: f64 = (0..3).map(|k| m[0][k] * c(0, k)).sum();
    debug_assert!(det.abs() > 1e-12, "singular matrix");
    [0, 1, 2].map(|i| [0, 1, 2].map(|j| c(j, i) / det))
}

/// `lut` applied to linear display values `display`: sampled on sRGB-encoded values (as LUTs
/// are authored), blended by `intensity` there, and decoded back to linear.
pub fn apply_lut(lut: &LutData, intensity: f32, display: [f32; 3]) -> [f32; 3] {
    let encoded = display.map(crate::tonemap::srgb_encode);
    let graded = lut.sample(encoded);
    [0, 1, 2]
        .map(|k| crate::tonemap::srgb_decode(encoded[k] + (graded[k] - encoded[k]) * intensity))
}

/// The tonemap pass's colour for pre-exposed HDR `hdr` (after any bloom composite): the grade,
/// the operator, then `lut` (the camera's `grading.lut`, loaded) at `lut_intensity`.
pub fn display(
    grading: &Grading,
    tonemap: Tonemap,
    lut: Option<&LutData>,
    hdr: [f32; 3],
) -> [f32; 3] {
    let graded = match grading.grades() {
        true => grading.constants().apply(hdr),
        false => hdr,
    };
    let mapped = crate::tonemap::apply(tonemap, graded);
    match lut.filter(|_| grading.lut_intensity > 0.0) {
        Some(l) => apply_lut(l, grading.lut_intensity, mapped),
        None => mapped,
    }
}
