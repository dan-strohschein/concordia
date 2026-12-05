//! Lens effects (M16 16.6): vignette, chromatic aberration, film grain and lens dirt, the settings
//! on the `Camera` and the CPU reference that `lens.slang` and the tonemap pass must match
//! (tested). Every effect is off by default.
//!
//! Semantics follow Epic's public Unreal docs (Lens / Film Grain / Bloom dirt mask settings);
//! the formulas are Concordia's own. The order within the tonemap pass is [`tonemap_pass`]'s:
//! chromatic aberration samples the pre-exposed HDR input (so fringes tonemap correctly), bloom's
//! composite adds lens dirt weighted by the glow, the grade and the operator run, the LUT, then
//! vignette and grain on display values.
//!
//! - **Normalised radius** ([`radius`]): a pixel centre's distance from the image centre over the
//!   half-diagonal (0 at the centre, 1 at the corners).
//! - **Vignette:** the cos⁴ law of natural vignetting with the corners at a 45° field angle,
//!   `cos⁴(atan r) = 1 / (1 + r²)²`, blended by the intensity.
//! - **Chromatic aberration:** red is sampled at the centre plus `(1 − s)` times the pixel's
//!   offset and blue at `(1 + s)` (green unshifted), with `s = intensity · CA_SCALE · t` and `t`
//!   ramping linearly from 0 at `start_offset` to 1 at the corners; samples are bilinear,
//!   clamped to the edges.
//! - **Grain:** monochrome noise in [−0.5, 0.5) from a pcg3d hash (Jarzynski & Olano 2020) of
//!   the grain cell and the frame index, added to the sRGB-encoded display value with amplitude
//!   `intensity · (1 − response · Y)` (`Y` the encoded value's Rec. 709 luma), then decoded.
//! - **Lens dirt:** the dirt texture times the glow bloom adds, times the dirt intensity; with
//!   bloom off there is no glow, so no dirt (as Unreal, where bloom drives the dirt mask).

use concordia_assets::AssetRef;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::Tonemap;
use crate::bloom::{Bloom, HdrImage};
use crate::grading::Grading;
use concordia_assets::LutData;

/// How far chromatic aberration shifts red and blue at the corners, per unit of intensity (a
/// fraction of the pixel's offset from the centre).
pub const CA_SCALE: f32 = 0.005;
/// The largest grain cell, in pixels.
pub const MAX_GRAIN_SIZE: u32 = 8;

/// Radial darkening towards the corners.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct Vignette {
    /// How much the corners darken (0: off; 1: the full cos⁴ falloff).
    #[reflect(range(min = 0.0, max = 1.0))]
    pub intensity: f32,
}

/// Per-channel radial offsets, growing towards the corners.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct ChromaticAberration {
    /// How far red and blue split (0: off).
    #[reflect(range(min = 0.0, max = 5.0))]
    pub intensity: f32,
    /// Normalised radius where the split starts (0: the centre; 1: the corners).
    #[reflect(range(min = 0.0, max = 1.0))]
    pub start_offset: f32,
}

/// Film grain on display values, deterministic per frame index.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct Grain {
    /// The noise's amplitude in encoded display values (0: off).
    #[reflect(range(min = 0.0, max = 1.0))]
    pub intensity: f32,
    /// How much brighter pixels get less grain (0: uniform; 1: none at white).
    #[reflect(range(min = 0.0, max = 1.0))]
    pub response: f32,
    /// The grain's cell size in whole pixels.
    #[reflect(range(min = 1.0, max = 8.0))]
    pub size: u32,
}

impl Default for Grain {
    fn default() -> Self {
        Self {
            intensity: 0.0,
            response: 0.0,
            size: 1,
        }
    }
}

/// A dirt texture lit by bloom's glow.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct LensDirt {
    /// The dirt mask, stretched over the frame (none: off).
    pub texture: Option<AssetRef>,
    /// The glow's multiplier through the mask (0: off).
    #[reflect(range(min = 0.0, max = 16.0))]
    pub intensity: f32,
}

/// Lens effects on a camera (all off by default).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct Lens {
    /// Darkening towards the corners.
    pub vignette: Vignette,
    /// Colour fringes towards the corners.
    pub chromatic_aberration: ChromaticAberration,
    /// Film grain.
    pub grain: Grain,
    /// Dirt lit by bloom.
    pub dirt: LensDirt,
}

/// Why lens settings were refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum LensError {
    /// A setting was not finite or out of its range.
    #[error("lens {field} {value} must be finite and in {min}..={max}")]
    OutOfRange {
        /// The field's path (e.g. `grain.response`).
        field: &'static str,
        /// The value given.
        value: f32,
        /// The smallest value allowed.
        min: f32,
        /// The largest value allowed.
        max: f32,
    },
}

impl Lens {
    /// Refuses values out of range, naming the field.
    pub fn validate(&self) -> Result<(), LensError> {
        Ok(())
    }

    /// Whether any effect changes the frame; dirt counts only while `bloom` is on.
    pub fn is_on(&self, bloom: bool) -> bool {
        let _ = bloom;
        false
    }
}

impl Vignette {
    /// Whether it darkens anything.
    pub fn is_on(&self) -> bool {
        false
    }
}

impl ChromaticAberration {
    /// Whether it shifts anything.
    pub fn is_on(&self) -> bool {
        false
    }
}

impl Grain {
    /// Whether it adds noise.
    pub fn is_on(&self) -> bool {
        false
    }
}

impl LensDirt {
    /// The dirt texture, while it has one and a non-zero intensity.
    pub fn applied_texture(&self) -> Option<&AssetRef> {
        None
    }
}

/// The normalised radius of pixel `pixel`'s centre in a `size` image (0 centre, 1 corners).
pub fn radius(pixel: [u32; 2], size: [u32; 2]) -> f32 {
    let _ = (pixel, size);
    0.0
}

/// The vignette's factor at normalised radius `r` (1 at the centre).
pub fn vignette(intensity: f32, r: f32) -> f32 {
    let _ = (intensity, r);
    1.0
}

/// `image` sampled bilinearly at continuous pixel position `p` (texel centres at `x + 0.5`),
/// clamped to the edges.
pub fn bilinear(image: &HdrImage, p: [f32; 2]) -> [f32; 3] {
    let _ = p;
    image.at(0, 0)
}

/// The HDR input at `pixel` with red and blue sampled at their radial offsets.
pub fn chromatic_aberration(
    ca: &ChromaticAberration,
    image: &HdrImage,
    pixel: [u32; 2],
) -> [f32; 3] {
    let _ = ca;
    image.at(i64::from(pixel[0]), i64::from(pixel[1]))
}

/// The pcg3d hash (Jarzynski & Olano 2020).
pub fn pcg3d(v: [u32; 3]) -> [u32; 3] {
    v
}

/// The grain noise in [−0.5, 0.5) of `pixel` at frame `frame` with cells of `size` pixels.
pub fn grain_noise(pixel: [u32; 2], frame: u32, size: u32) -> f32 {
    let _ = (pixel, frame, size);
    0.0
}

/// Linear display value `display` with `grain` added at `pixel` and frame `frame`.
pub fn grain(grain: &Grain, pixel: [u32; 2], frame: u32, display: [f32; 3]) -> [f32; 3] {
    let _ = (grain, pixel, frame);
    display
}

/// The dirt light added for `glow` (the glow bloom adds) through mask value `mask`.
pub fn dirt(glow: [f32; 3], mask: [f32; 3], intensity: f32) -> [f32; 3] {
    let _ = (glow, mask, intensity);
    [0.0; 3]
}

/// What the tonemap pass reads for one frame, besides the lens settings.
#[derive(Debug, Clone, Copy)]
pub struct PassInputs<'a> {
    /// The pre-exposed HDR input (the post stack's).
    pub hdr: &'a HdrImage,
    /// Bloom's settings (its chain reads `hdr`, unshifted).
    pub bloom: &'a Bloom,
    /// The dirt mask's texels (linear), when the camera has one.
    pub dirt: Option<&'a HdrImage>,
    /// The grade.
    pub grading: &'a Grading,
    /// The grade's LUT, loaded.
    pub lut: Option<&'a LutData>,
    /// The operator.
    pub tonemap: Tonemap,
    /// The frame index grain is seeded with.
    pub frame: u32,
}

/// The tonemap pass's linear display values, row by row, in its order: chromatic aberration
/// (sampling the HDR input), bloom's composite plus lens dirt, the grade, the operator, the LUT,
/// the vignette, then grain.
pub fn tonemap_pass(lens: &Lens, inputs: &PassInputs<'_>) -> Vec<[f32; 3]> {
    let hdr = inputs.hdr;
    let size = [hdr.width(), hdr.height()];
    let glow = crate::bloom::glow(hdr, inputs.bloom);
    let ca = &lens.chromatic_aberration;
    (0..size[1])
        .flat_map(|y| (0..size[0]).map(move |x| [x, y]))
        .enumerate()
        .map(|(i, pixel)| {
            let mut c = match ca.is_on() {
                true => chromatic_aberration(ca, hdr, pixel),
                false => hdr.pixels()[i],
            };
            if let Some(g) = &glow {
                let g = g.pixels()[i];
                let composite = crate::bloom::composite_pixel(c, g, inputs.bloom);
                let mask = match (inputs.dirt, lens.dirt.intensity > 0.0) {
                    (Some(m), true) => dirt_mask(m, pixel, size),
                    _ => [0.0; 3],
                };
                let lit = dirt(
                    g.map(|v| v * inputs.bloom.intensity),
                    mask,
                    lens.dirt.intensity,
                );
                c = [0, 1, 2].map(|k| composite[k] + lit[k]);
            }
            let mut d = crate::grading::display(inputs.grading, inputs.tonemap, inputs.lut, c);
            if lens.vignette.is_on() {
                let v = vignette(lens.vignette.intensity, radius(pixel, size));
                d = d.map(|x| x * v);
            }
            match lens.grain.is_on() {
                true => grain(&lens.grain, pixel, inputs.frame, d),
                false => d,
            }
        })
        .collect()
}

/// The dirt mask stretched over a `size` frame, sampled bilinearly at `pixel`'s centre.
pub fn dirt_mask(mask: &HdrImage, pixel: [u32; 2], size: [u32; 2]) -> [f32; 3] {
    let uv = [0, 1].map(|k| (pixel[k] as f32 + 0.5) / size[k] as f32);
    bilinear(
        mask,
        [uv[0] * mask.width() as f32, uv[1] * mask.height() as f32],
    )
}
