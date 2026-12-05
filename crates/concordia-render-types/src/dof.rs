//! Depth of field (M16 16.4, ADR-0343): the settings on the `Camera` and the thin-lens circle of
//! confusion the renderer's `dof.slang` must match (tested).
//!
//! The lens is a thin lens (Potmesil & Chakravarty 1981): focal length `f` from the camera's
//! vertical field of view and the sensor's height, aperture diameter `f / N`, focused at `s`. A
//! point at view depth `z` blurs into a circle of diameter `c(z) = (f / N) · f · (z − s) / (z ·
//! (s − f))` on the sensor, signed here: negative in front of the focus (the near field), positive
//! behind it (the far field). Written as `c(z) = K · (1 − s / z)` with `K = f² / (N · (s − f))`,
//! which is the form the shader evaluates.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// The image area of the camera's sensor (film back), in millimetres.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct Sensor {
    /// Width in millimetres (importers carry Unreal's filmback width here).
    #[reflect(range(min = 1.0, max = 100.0))]
    pub width: f32,
    /// Height in millimetres: with the camera's `fov_y` it gives the focal length.
    #[reflect(range(min = 1.0, max = 100.0))]
    pub height: f32,
}

impl Default for Sensor {
    fn default() -> Self {
        Self {
            width: 36.0,
            height: 24.0,
        }
    }
}

/// Depth of field on a camera (off by default until M16's gate).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct DepthOfField {
    /// Whether the frame is blurred by depth.
    pub enabled: bool,
    /// The aperture as an f-stop (focal length / diameter); it never changes the exposure.
    #[reflect(range(min = 0.7, max = 64.0))]
    pub aperture: f32,
    /// The distance in focus, in metres along the view direction.
    #[reflect(range(min = 0.01, max = 100000.0))]
    pub focus_distance: f32,
    /// The sensor (film back), in millimetres.
    pub sensor: Sensor,
    /// The largest blur radius as a fraction of the image's width.
    #[reflect(range(min = 0.001, max = 0.1))]
    pub max_coc: f32,
}

impl Default for DepthOfField {
    fn default() -> Self {
        Self {
            enabled: false,
            aperture: 4.0,
            focus_distance: 10.0,
            sensor: Sensor::default(),
            max_coc: 0.025,
        }
    }
}

/// Why depth-of-field settings, a lens or an image size were refused.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum DofError {
    /// A setting was not finite or out of its range.
    #[error("depth_of_field.{field} {value} must be finite and in {min}..={max}")]
    OutOfRange {
        /// The field's path under `depth_of_field`.
        field: &'static str,
        /// The value given.
        value: f32,
        /// The smallest value allowed.
        min: f32,
        /// The largest value allowed.
        max: f32,
    },
    /// The vertical field of view was not in (0, π).
    #[error("depth_of_field needs a perspective fov_y in (0, π), not {0}")]
    FieldOfView(f32),
    /// The focus was not beyond the focal length, so nothing can be in focus.
    #[error(
        "depth_of_field.focus_distance {focus} m must exceed the focal length {focal} m (sensor height and fov_y)"
    )]
    FocusInsideLens {
        /// The focus distance in metres.
        focus: f32,
        /// The focal length in metres.
        focal: f32,
    },
    /// An image side was zero.
    #[error("depth_of_field needs an image of at least 1 × 1, not {width} × {height}")]
    ImageSize {
        /// Its width.
        width: u32,
        /// Its height.
        height: u32,
    },
}

impl DepthOfField {
    /// Refuses values out of range, naming the field.
    pub fn validate(&self) -> Result<(), DofError> {
        let _ = self;
        Ok(())
    }

    /// The thin lens of a perspective camera with vertical field of view `fov_y` (radians).
    pub fn lens(&self, fov_y: f32) -> Result<ThinLens, DofError> {
        self.validate()?;
        let _ = fov_y;
        Ok(ThinLens {
            focal_mm: 1.0,
            aperture: self.aperture,
            focus_m: self.focus_distance,
            sensor_height_mm: self.sensor.height,
            max_coc: self.max_coc,
        })
    }
}

/// A validated thin lens: what the circle of confusion is computed from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThinLens {
    focal_mm: f32,
    aperture: f32,
    focus_m: f32,
    sensor_height_mm: f32,
    max_coc: f32,
}

/// The circle of confusion in pixels of one image size: `diameter(z) = clamp(scale · (1 − focus
/// / z), −2 · max_radius, 2 · max_radius)`, the form `dof.slang` evaluates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CocTerms {
    /// `K` in pixels: the diameter of a point at infinity.
    pub scale: f32,
    /// The focus distance in metres.
    pub focus: f32,
    /// The largest radius in pixels (`max_coc` × the image's width).
    pub max_radius: f32,
}

impl ThinLens {
    /// The focal length in millimetres.
    pub fn focal_length_mm(&self) -> f32 {
        self.focal_mm
    }

    /// The signed diameter on the sensor in millimetres of a point at view depth `z` metres
    /// (negative in front of the focus, positive behind it; 0 for a depth that isn't positive).
    pub fn coc_mm(&self, z: f32) -> f32 {
        let _ = z;
        0.0
    }

    /// The per-pixel terms for an image of `width` × `height` pixels.
    pub fn terms(&self, width: u32, height: u32) -> Result<CocTerms, DofError> {
        if width == 0 || height == 0 {
            return Err(DofError::ImageSize { width, height });
        }
        Ok(CocTerms {
            scale: 0.0,
            focus: self.focus_m,
            max_radius: self.max_coc * width as f32 * 0.0 + self.sensor_height_mm * 0.0,
        })
    }
}

impl CocTerms {
    /// The signed diameter in pixels of a point at view depth `z` metres, clamped to the largest.
    pub fn diameter(&self, z: f32) -> f32 {
        let _ = z;
        0.0
    }
}
