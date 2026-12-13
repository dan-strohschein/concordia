//! Ambient light apart from the sky (M21 21.44, ADR-0459): Unreal's Sky Light intensity, tint and
//! lower hemisphere, and Godot's `ambient_light_source`, `ambient_light_color`,
//! `ambient_light_energy` and `ambient_light_sky_contribution`. Diffuse ambient is SH9 irradiance
//! (pre-convolved, Ramamoorthi and Hanrahan 2001, the renderer's `sh9_irradiance` convention);
//! [`AmbientLight::irradiance_sh`] composes it from the sky's SH9 on the CPU, and the renderer
//! uploads the result.

use std::f32::consts::PI;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// SH9 irradiance coefficients (linear RGB each).
pub type Sh9 = [[f32; 3]; 9];

/// Where ambient light comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum AmbientSource {
    /// The environment's sky (its map or captured sky material), mixed with `color` by
    /// `sky_contribution` (Godot's Background and Sky sources; Unreal's Sky Light).
    #[default]
    Sky,
    /// `color` alone (Godot's Color source).
    Color,
    /// No ambient diffuse light (Godot's Disabled source); reflections stay the sky's.
    Disabled,
}

/// Ambient light of an [`Environment`](crate::Environment): what lights surfaces besides the
/// lights, apart from what the background shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(default)]
#[serde(default, deny_unknown_fields)]
pub struct AmbientLight {
    /// Where it comes from.
    pub source: AmbientSource,
    /// Radiance multiplier in nits per unit (Unreal's Intensity Scale on the sky; `None`: the
    /// environment's `intensity`).
    pub intensity: Option<f32>,
    /// Linear tint of the sky's light, diffuse and reflected (Unreal's Light Color).
    #[reflect(widget = "color")]
    pub tint: [f32; 3],
    /// A uniform ambient radiance (linear RGB per unit of intensity; Godot's
    /// `ambient_light_color`).
    #[reflect(widget = "color")]
    pub color: [f32; 3],
    /// How much of the diffuse light is the sky's rather than `color`, 0..=1 (Godot's
    /// `ambient_light_sky_contribution`).
    #[reflect(range(min = 0.0, max = 1.0))]
    pub sky_contribution: f32,
    /// A solid colour standing in for the sky below the horizon (Unreal's Lower Hemisphere Is
    /// Solid Color with its Lower Hemisphere Color; diffuse only).
    pub lower_hemisphere: Option<[f32; 3]>,
}

impl Default for AmbientLight {
    fn default() -> Self {
        Self {
            source: AmbientSource::Sky,
            intensity: None,
            tint: [1.0; 3],
            color: [0.0; 3],
            sky_contribution: 1.0,
            lower_hemisphere: None,
        }
    }
}

/// SH9 basis constant of band 0 and band 1.
const Y0: f32 = 0.282_095;
const Y1: f32 = 0.488_603;

impl AmbientLight {
    /// Whether this is the default (the sky's light, untouched).
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Refuses values out of range, naming the field.
    pub fn validate(&self) -> Result<(), String> {
        let finite = |c: &[f32; 3]| c.iter().all(|v| v.is_finite() && *v >= 0.0);
        if let Some(i) = self
            .intensity
            .filter(|i| !(i.is_finite() && (0.0..=1.0e6).contains(i)))
        {
            return Err(format!("ambient intensity {i} must be in 0..=1000000"));
        }
        if !(self.sky_contribution.is_finite() && (0.0..=1.0).contains(&self.sky_contribution)) {
            return Err(format!(
                "ambient sky_contribution {} must be in 0..=1",
                self.sky_contribution
            ));
        }
        let colors = [Some(("tint", self.tint)), Some(("color", self.color))]
            .into_iter()
            .chain(std::iter::once(
                self.lower_hemisphere.map(|c| ("lower_hemisphere", c)),
            ))
            .flatten();
        for (name, c) in colors {
            if !finite(&c) {
                return Err(format!(
                    "ambient {name} {c:?} must be non-negative and finite"
                ));
            }
        }
        Ok(())
    }

    /// The radiance multiplier, given the environment's `intensity`.
    pub fn scale(&self, environment: f32) -> f32 {
        self.intensity.unwrap_or(environment)
    }

    /// The reflected (specular) light's multiplier per channel: intensity × tint.
    pub fn specular_scale(&self, environment: f32) -> [f32; 3] {
        self.tint.map(|t| t * self.scale(environment))
    }

    /// The diffuse ambient SH9 (in nits, before exposure) from the sky's SH9 `sky` and its upper
    /// hemisphere alone `upper` (both per unit of radiance).
    pub fn irradiance_sh(&self, sky: &Sh9, upper: &Sh9, environment: f32) -> Sh9 {
        let scale = self.scale(environment);
        let weight = match self.source {
            AmbientSource::Sky => self.sky_contribution,
            AmbientSource::Color => 0.0,
            AmbientSource::Disabled => return [[0.0; 3]; 9],
        };
        let sky_part = match self.lower_hemisphere {
            Some(c) => add(upper, &lower_hemisphere_sh(c)),
            None => *sky,
        };
        let tinted = mul(&sky_part, self.tint.map(|t| t * weight));
        let flat = mul(&uniform_sh(self.color), [1.0 - weight; 3]);
        mul(&add(&tinted, &flat), [scale; 3])
    }
}

/// The SH9 irradiance of a uniform sky of radiance `color` (E = π · color everywhere).
pub fn uniform_sh(color: [f32; 3]) -> Sh9 {
    let mut sh = [[0.0; 3]; 9];
    // ∫ L Y0 dω = 4π Y0 L, convolved by A0 = π.
    sh[0] = color.map(|c| c * 4.0 * PI * Y0 * PI);
    sh
}

/// The SH9 irradiance of radiance `color` arriving from below the horizon only (y < 0).
pub fn lower_hemisphere_sh(color: [f32; 3]) -> Sh9 {
    let mut sh = [[0.0; 3]; 9];
    // Band 0: 2π Y0 L · π; band 1 along y: −π Y1 L · 2π/3; band 2 integrates to zero over a
    // hemisphere about the y axis.
    sh[0] = color.map(|c| c * 2.0 * PI * Y0 * PI);
    sh[1] = color.map(|c| -c * PI * Y1 * 2.0 * PI / 3.0);
    sh
}

fn add(a: &Sh9, b: &Sh9) -> Sh9 {
    std::array::from_fn(|i| std::array::from_fn(|c| a[i][c] + b[i][c]))
}

fn mul(a: &Sh9, k: [f32; 3]) -> Sh9 {
    a.map(|c| std::array::from_fn(|i| c[i] * k[i]))
}
