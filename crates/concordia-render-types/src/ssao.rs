//! Screen-space ambient occlusion (M21 21.99): Unreal's post-process Ambient Occlusion beside
//! Photon's GI, Godot's `ssao_*`. An obscurance estimator in the manner of McGuire et al. 2011
//! ("The Alchemy Screen-Space Ambient Obscurance Algorithm"): taps on a screen-space spiral
//! within `radius` of the shaded point, each occluding by how far above the surface's tangent
//! plane it lies (less `horizon`), faded to zero at `radius`. The forward pass evaluates it per
//! pixel from the camera prepass's depth and scales the ambient (sky and GI) light by it;
//! `ssao_ambient` in `forward.slang` is its shader twin.

use concordia_core::math::{Vec2, Vec3};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// Taps per pixel.
pub const TAPS: u32 = 12;
/// Turns the spiral makes over its taps.
const TURNS: f32 = 7.0;

/// Screen-space ambient occlusion on a camera (off while `intensity` is 0, the default).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(default)]
#[serde(default, deny_unknown_fields)]
pub struct AmbientOcclusion {
    /// How dark the occlusion gets (0: off; Godot's `ssao_intensity`, Unreal's Intensity).
    #[reflect(range(min = 0.0, max = 16.0))]
    pub intensity: f32,
    /// The reach in metres within which surfaces occlude each other (Godot's `ssao_radius`,
    /// Unreal's Radius).
    #[reflect(range(min = 0.01, max = 100.0))]
    pub radius: f32,
    /// The exponent on the result (Godot's `ssao_power`, Unreal's Power).
    #[reflect(range(min = 0.01, max = 16.0))]
    pub power: f32,
    /// The cosine above the tangent plane below which a tap doesn't occlude (Godot's
    /// `ssao_horizon`; Unreal's Bias).
    #[reflect(range(min = 0.0, max = 1.0))]
    pub horizon: f32,
}

impl Default for AmbientOcclusion {
    fn default() -> Self {
        Self {
            intensity: 0.0,
            radius: 1.0,
            power: 1.5,
            horizon: 0.06,
        }
    }
}

impl AmbientOcclusion {
    /// Whether it darkens anything.
    pub fn is_on(&self) -> bool {
        self.intensity > 0.0
    }

    /// Whether it is the default (off, unwritten).
    pub fn is_off(&self) -> bool {
        *self == Self::default()
    }

    /// Refuses values out of range, naming the field.
    pub fn validate(&self) -> Result<(), String> {
        let fields = [
            ("intensity", self.intensity, 0.0, 16.0),
            ("radius", self.radius, 0.01, 100.0),
            ("power", self.power, 0.01, 16.0),
            ("horizon", self.horizon, 0.0, 1.0),
        ];
        match fields
            .iter()
            .find(|(_, v, lo, hi)| !(v.is_finite() && (*lo..=*hi).contains(v)))
        {
            Some((name, v, lo, hi)) => Err(format!(
                "ambient occlusion {name} {v} must be in {lo}..={hi}"
            )),
            None => Ok(()),
        }
    }

    /// Tap `i`'s offset in pixels for a disc of `radius_px`, the spiral turned by `rotation`
    /// radians (the shader's per-pixel turn).
    pub fn tap(i: u32, radius_px: f32, rotation: f32) -> Vec2 {
        let alpha = (i as f32 + 0.5) / TAPS as f32;
        let angle = alpha * TURNS * std::f32::consts::TAU + rotation;
        Vec2::new(angle.cos(), angle.sin()) * (radius_px * alpha)
    }

    /// One tap's occlusion of the point `center` with unit `normal` by the surface point `p`
    /// (same space): `max(0, cos − horizon) · max(0, 1 − d² / radius²)`.
    pub fn occlusion(&self, center: Vec3, normal: Vec3, p: Vec3) -> f32 {
        let v = p - center;
        let d2 = v.length_squared();
        if d2 <= 1e-8 {
            return 0.0;
        }
        let cos = v.dot(normal) / d2.sqrt();
        let fade = (1.0 - d2 / (self.radius * self.radius)).max(0.0);
        (cos - self.horizon).max(0.0) * fade
    }

    /// The ambient light's remaining share at `center` given the surface points its taps found
    /// (`TAPS` of them; a missing tap occludes nothing): `(1 − intensity · mean)^power`.
    pub fn visibility(&self, center: Vec3, normal: Vec3, taps: &[Vec3]) -> f32 {
        let sum: f32 = taps
            .iter()
            .map(|&p| self.occlusion(center, normal, p))
            .sum();
        let mean = sum / TAPS as f32;
        (1.0 - self.intensity * mean)
            .clamp(0.0, 1.0)
            .powf(self.power)
    }
}
