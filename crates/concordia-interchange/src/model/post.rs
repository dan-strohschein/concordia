//! Post-processing settings (since 1.6): what a source's environment, volume or camera sets for
//! the camera's post stack. Every field is optional; an unset one keeps the camera's value.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::id::IxId;

/// Post-processing settings; set fields override, unset ones keep what is under them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxPost {
    /// How strongly these settings apply (0..=1; 1 replaces what is under them).
    #[serde(default = "one")]
    pub weight: f64,
    /// Bloom.
    #[serde(default)]
    pub bloom: IxBloom,
    /// Exposure.
    #[serde(default)]
    pub exposure: IxExposure,
    /// The tonemapper.
    #[serde(default)]
    pub tonemap: Option<IxTonemap>,
    /// Depth of field.
    #[serde(default)]
    pub depth_of_field: IxDepthOfField,
    /// Motion blur.
    #[serde(default)]
    pub motion_blur: IxMotionBlur,
    /// Colour grading.
    #[serde(default)]
    pub grading: IxGrading,
    /// Lens effects.
    #[serde(default)]
    pub lens: IxLens,
    /// Screen-space ambient occlusion (since 1.69).
    #[serde(default, skip_serializing_if = "IxAmbientOcclusion::is_unset")]
    pub ambient_occlusion: IxAmbientOcclusion,
}

/// Screen-space ambient occlusion on the ambient light (since 1.69; Unreal's post-process AO,
/// Godot's `ssao_*`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxAmbientOcclusion {
    /// How dark it gets (0: off).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub intensity: Option<f64>,
    /// The reach within which surfaces occlude each other, in document units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub radius: Option<f64>,
    /// The exponent on the result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power: Option<f64>,
    /// The cosine above the tangent plane below which nothing occludes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub horizon: Option<f64>,
}

impl IxAmbientOcclusion {
    /// Whether nothing is set.
    pub fn is_unset(&self) -> bool {
        *self == Self::default()
    }

    fn overlay(&mut self, o: &Self) {
        pick(&mut self.intensity, &o.intensity);
        pick(&mut self.radius, &o.radius);
        pick(&mut self.power, &o.power);
        pick(&mut self.horizon, &o.horizon);
    }
}

impl Default for IxPost {
    fn default() -> Self {
        Self {
            weight: 1.0,
            bloom: IxBloom::default(),
            exposure: IxExposure::default(),
            tonemap: None,
            depth_of_field: IxDepthOfField::default(),
            motion_blur: IxMotionBlur::default(),
            grading: IxGrading::default(),
            lens: IxLens::default(),
            ambient_occlusion: IxAmbientOcclusion::default(),
        }
    }
}

fn one() -> f64 {
    1.0
}

/// Energy-conserving bloom.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxBloom {
    /// The bloom's share of the image (0: off; 1: all of it).
    #[serde(default)]
    pub intensity: Option<f64>,
    /// Pre-exposed brightness below which nothing blooms (0: everything blooms).
    #[serde(default)]
    pub threshold: Option<f64>,
    /// The soft knee's width as a fraction of the threshold.
    #[serde(default)]
    pub knee: Option<f64>,
    /// How it meets the image (since 1.69; none: the energy-conserving mix).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blend: Option<IxBloomBlend>,
    /// Each blur level's weight, the half-resolution one first (since 1.69; at most six).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_weights: Option<Vec<f64>>,
    /// The brightest a pixel blooms as, by its largest channel (since 1.69).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub luminance_cap: Option<f64>,
    /// The share of the whole image that blooms besides the light above the threshold (since
    /// 1.69; Godot's `glow_bloom`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whole_image: Option<f64>,
}

/// How bloom meets the image (since 1.69; Godot's glow blend modes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum IxBloomBlend {
    /// The energy-conserving mix (`intensity` is the bloom's share).
    Mix,
    /// Added (`intensity` scales the bloom).
    Additive,
    /// Screen on the display values.
    Screen,
    /// Soft light on the display values.
    Softlight,
    /// The bloom in place of the image.
    Replace,
}

/// How exposure is picked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum IxExposureMode {
    /// A fixed EV100.
    Manual,
    /// Metered and adapted.
    Auto,
}

/// A physical camera's exposure triangle (aperture is an f-number, shutter in seconds).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxPhysicalCamera {
    /// f-number.
    pub aperture: f64,
    /// Shutter time in seconds.
    pub shutter_s: f64,
    /// Sensitivity (ISO).
    pub iso: f64,
}

/// Exposure: a mode, a manual EV100 (or a physical camera giving it), auto limits and a
/// compensation.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxExposure {
    /// Manual or auto.
    #[serde(default)]
    pub mode: Option<IxExposureMode>,
    /// The manual exposure (EV100).
    #[serde(default)]
    pub ev100: Option<f64>,
    /// A physical camera whose EV100 is the manual exposure (wins over `ev100`).
    #[serde(default)]
    pub camera: Option<IxPhysicalCamera>,
    /// Stops brighter (+) or darker (−).
    #[serde(default)]
    pub compensation: Option<f64>,
    /// Auto: the darkest scene exposure allowed (EV100).
    #[serde(default)]
    pub min_ev100: Option<f64>,
    /// Auto: the brightest scene exposure allowed (EV100).
    #[serde(default)]
    pub max_ev100: Option<f64>,
    /// Auto: adaptation from dark to bright (f-stops per second).
    #[serde(default)]
    pub speed_up: Option<f64>,
    /// Auto: adaptation from bright to dark (f-stops per second).
    #[serde(default)]
    pub speed_down: Option<f64>,
    /// Auto: the percentage of the darkest pixels ignored.
    #[serde(default)]
    pub low_percent: Option<f64>,
    /// Auto: the percentage below which pixels count.
    #[serde(default)]
    pub high_percent: Option<f64>,
    /// Auto: the meter's calibration in stops, brighter than metered middle grey (since 1.7).
    #[serde(default)]
    pub calibration_ev: Option<f64>,
}

/// The engine's tonemappers.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
pub enum IxTonemap {
    /// AgX.
    AgX,
    /// Khronos PBR Neutral.
    KhronosPbrNeutral,
    /// ACES fitted.
    AcesFitted,
    /// Clamp to 0..1.
    Linear,
    /// Hable's filmic curve with the input shown as 1.0 (since 1.73).
    Filmic {
        /// The white point.
        white: f64,
    },
}

/// Thin-lens depth of field.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxDepthOfField {
    /// Whether the frame is blurred by depth.
    #[serde(default)]
    pub enabled: Option<bool>,
    /// f-number.
    #[serde(default)]
    pub aperture: Option<f64>,
    /// The distance in focus (document units).
    #[serde(default)]
    pub focus_distance: Option<f64>,
    /// Sensor width in millimetres.
    #[serde(default)]
    pub sensor_width: Option<f64>,
    /// Sensor height in millimetres.
    #[serde(default)]
    pub sensor_height: Option<f64>,
    /// The largest blur radius as a fraction of the image width.
    #[serde(default)]
    pub max_coc: Option<f64>,
}

/// Motion blur.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxMotionBlur {
    /// The shutter as a fraction of the frame (0: off).
    #[serde(default)]
    pub amount: Option<f64>,
    /// The longest blur as a fraction of the screen width.
    #[serde(default)]
    pub max: Option<f64>,
    /// The frame rate the shutter is relative to (0: the real one).
    #[serde(default)]
    pub target_fps: Option<f64>,
}

/// One correction set: RGB plus a luminance channel (`w`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxColorCorrection {
    /// Saturation (1: none).
    #[serde(default)]
    pub saturation: Option<[f64; 4]>,
    /// Contrast around middle grey (1: none).
    #[serde(default)]
    pub contrast: Option<[f64; 4]>,
    /// Midtone power (1: none).
    #[serde(default)]
    pub gamma: Option<[f64; 4]>,
    /// Multiplier (1: none).
    #[serde(default)]
    pub gain: Option<[f64; 4]>,
    /// Added after the gain (0: none).
    #[serde(default)]
    pub offset: Option<[f64; 4]>,
}

/// Scene-referred colour grading and a display LUT.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxGrading {
    /// The scene light's temperature in kelvin (white-balance convention).
    #[serde(default)]
    pub temperature: Option<f64>,
    /// Green (−) to magenta (+).
    #[serde(default)]
    pub tint: Option<f64>,
    /// Every tonal range.
    #[serde(default)]
    pub global: IxColorCorrection,
    /// The shadows.
    #[serde(default)]
    pub shadows: IxColorCorrection,
    /// The midtones.
    #[serde(default)]
    pub midtones: IxColorCorrection,
    /// The highlights.
    #[serde(default)]
    pub highlights: IxColorCorrection,
    /// Luminance at which the shadows' weight reaches 0.
    #[serde(default)]
    pub shadows_max: Option<f64>,
    /// Luminance at which the highlights' weight starts to rise.
    #[serde(default)]
    pub highlights_min: Option<f64>,
    /// A `.cube` 3D LUT asset applied after the tonemapper.
    #[serde(default)]
    pub lut: Option<IxId>,
    /// How much of the LUT's result is used.
    #[serde(default)]
    pub lut_intensity: Option<f64>,
    /// Brightness on the display values after the tonemapper (since 1.69; Godot's adjustment).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_brightness: Option<f64>,
    /// Contrast around 0.5 on the display values (since 1.69).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_contrast: Option<f64>,
    /// Saturation on the display values (since 1.69).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_saturation: Option<f64>,
}

/// Lens effects.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxLens {
    /// Vignette intensity (0..=1).
    #[serde(default)]
    pub vignette: Option<f64>,
    /// Chromatic aberration intensity (0..=5).
    #[serde(default)]
    pub chromatic_aberration: Option<f64>,
    /// Normalised radius where the aberration starts.
    #[serde(default)]
    pub chromatic_aberration_start: Option<f64>,
    /// Grain amplitude (0..=1).
    #[serde(default)]
    pub grain: Option<f64>,
    /// How much brighter pixels get less grain (0..=1).
    #[serde(default)]
    pub grain_response: Option<f64>,
    /// Grain cell size in pixels.
    #[serde(default)]
    pub grain_size: Option<f64>,
    /// A dirt mask image asset.
    #[serde(default)]
    pub dirt: Option<IxId>,
    /// The dirt's intensity (0..=16).
    #[serde(default)]
    pub dirt_intensity: Option<f64>,
}

/// Replaces `a` by `b` where `b` is set.
fn pick<T: Clone>(a: &mut Option<T>, b: &Option<T>) {
    if b.is_some() {
        a.clone_from(b);
    }
}

impl IxPost {
    /// Lays `over`'s set fields over these (its weight is not blended; callers report it).
    pub fn overlay(&mut self, over: &IxPost) {
        self.bloom.overlay(&over.bloom);
        self.exposure.overlay(&over.exposure);
        pick(&mut self.tonemap, &over.tonemap);
        self.depth_of_field.overlay(&over.depth_of_field);
        self.motion_blur.overlay(&over.motion_blur);
        self.grading.overlay(&over.grading);
        self.lens.overlay(&over.lens);
        self.ambient_occlusion.overlay(&over.ambient_occlusion);
    }
}

impl IxBloom {
    fn overlay(&mut self, o: &Self) {
        pick(&mut self.intensity, &o.intensity);
        pick(&mut self.threshold, &o.threshold);
        pick(&mut self.knee, &o.knee);
        pick(&mut self.blend, &o.blend);
        pick(&mut self.level_weights, &o.level_weights);
        pick(&mut self.luminance_cap, &o.luminance_cap);
        pick(&mut self.whole_image, &o.whole_image);
    }
}

impl IxExposure {
    fn overlay(&mut self, o: &Self) {
        pick(&mut self.mode, &o.mode);
        if o.camera.is_some() || o.ev100.is_some() {
            self.camera = o.camera;
            self.ev100 = o.ev100;
        }
        pick(&mut self.compensation, &o.compensation);
        pick(&mut self.min_ev100, &o.min_ev100);
        pick(&mut self.max_ev100, &o.max_ev100);
        pick(&mut self.speed_up, &o.speed_up);
        pick(&mut self.speed_down, &o.speed_down);
        pick(&mut self.low_percent, &o.low_percent);
        pick(&mut self.high_percent, &o.high_percent);
        pick(&mut self.calibration_ev, &o.calibration_ev);
    }
}

impl IxDepthOfField {
    fn overlay(&mut self, o: &Self) {
        pick(&mut self.enabled, &o.enabled);
        pick(&mut self.aperture, &o.aperture);
        pick(&mut self.focus_distance, &o.focus_distance);
        pick(&mut self.sensor_width, &o.sensor_width);
        pick(&mut self.sensor_height, &o.sensor_height);
        pick(&mut self.max_coc, &o.max_coc);
    }
}

impl IxMotionBlur {
    fn overlay(&mut self, o: &Self) {
        pick(&mut self.amount, &o.amount);
        pick(&mut self.max, &o.max);
        pick(&mut self.target_fps, &o.target_fps);
    }
}

impl IxColorCorrection {
    fn overlay(&mut self, o: &Self) {
        pick(&mut self.saturation, &o.saturation);
        pick(&mut self.contrast, &o.contrast);
        pick(&mut self.gamma, &o.gamma);
        pick(&mut self.gain, &o.gain);
        pick(&mut self.offset, &o.offset);
    }
}

impl IxGrading {
    fn overlay(&mut self, o: &Self) {
        pick(&mut self.temperature, &o.temperature);
        pick(&mut self.tint, &o.tint);
        self.global.overlay(&o.global);
        self.shadows.overlay(&o.shadows);
        self.midtones.overlay(&o.midtones);
        self.highlights.overlay(&o.highlights);
        pick(&mut self.shadows_max, &o.shadows_max);
        pick(&mut self.highlights_min, &o.highlights_min);
        pick(&mut self.lut, &o.lut);
        pick(&mut self.lut_intensity, &o.lut_intensity);
        pick(&mut self.display_brightness, &o.display_brightness);
        pick(&mut self.display_contrast, &o.display_contrast);
        pick(&mut self.display_saturation, &o.display_saturation);
    }
}

impl IxLens {
    fn overlay(&mut self, o: &Self) {
        pick(&mut self.vignette, &o.vignette);
        pick(&mut self.chromatic_aberration, &o.chromatic_aberration);
        pick(
            &mut self.chromatic_aberration_start,
            &o.chromatic_aberration_start,
        );
        pick(&mut self.grain, &o.grain);
        pick(&mut self.grain_response, &o.grain_response);
        pick(&mut self.grain_size, &o.grain_size);
        pick(&mut self.dirt, &o.dirt);
        pick(&mut self.dirt_intensity, &o.dirt_intensity);
    }
}
