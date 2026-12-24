//! Height and volumetric fog (M9 9.8a2): the participating medium both renderers read. Extinction
//! falls exponentially with height above `base_height` (constant when `height_falloff` is 0), a
//! constant albedo scatters part of it, and the Henyey–Greenstein phase function shapes where.

use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// The largest exponent the height term takes (keeps extinction finite far below the base).
const MAX_EXPONENT: f32 = 80.0;
/// Below this |falloff × direction.y × distance| optical depth is taken as a straight line.
const STRAIGHT: f32 = 1e-4;

/// Fog filling the world (the first one is used): extinction per metre at `base_height`, falling
/// by e every 1 / `height_falloff` metres above it; `albedo` of it scatters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Lighting", default, validate = Self::validate)]
#[serde(default, deny_unknown_fields)]
pub struct Fog {
    /// Extinction coefficient at `base_height`, per metre (0.02: ~50 m visibility).
    #[reflect(range(min = 0.0, max = 10.0))]
    pub density: f32,
    /// Fraction of extinction that scatters rather than absorbs (linear RGB).
    #[reflect(widget = "color")]
    pub albedo: [f32; 3],
    /// Henyey–Greenstein asymmetry: > 0 scatters forward, < 0 back, 0 evenly.
    #[reflect(range(min = -0.95, max = 0.95))]
    pub anisotropy: f32,
    /// Density falls by e every 1 / this many metres up (0: the same everywhere).
    #[reflect(range(min = 0.0, max = 10.0))]
    pub height_falloff: f32,
    /// The height where density is `density`, in metres.
    pub base_height: f32,
    /// Multiplier on the ambient light (the lighting volume's irradiance) the volumetric fog
    /// scatters (M21 21.111; Unreal's Volumetric Fog Static Lighting Scattering Intensity, Godot's
    /// `volumetric_fog_ambient_inject`), 0..=16.
    #[reflect(range(min = 0.0, max = 16.0))]
    #[serde(skip_serializing_if = "concordia_reflect::is_one")]
    pub ambient_scale: f32,
}

impl Default for Fog {
    fn default() -> Self {
        Self {
            density: 0.02,
            albedo: [0.9; 3],
            anisotropy: 0.2,
            height_falloff: 0.0,
            base_height: 0.0,
            ambient_scale: 1.0,
        }
    }
}

impl Fog {
    /// Refuses values out of range, naming the field.
    pub fn validate(&self) -> Result<(), String> {
        let within = |v: f32, lo: f32, hi: f32| v.is_finite() && (lo..=hi).contains(&v);
        if !within(self.density, 0.0, 10.0) {
            return Err(format!("fog density {} must be in 0..=10", self.density));
        }
        if !self.albedo.iter().all(|&a| within(a, 0.0, 1.0)) {
            return Err(format!("fog albedo {:?} must be in 0..=1", self.albedo));
        }
        if !within(self.anisotropy, -0.95, 0.95) {
            return Err(format!(
                "fog anisotropy {} must be in -0.95..=0.95",
                self.anisotropy
            ));
        }
        if !within(self.height_falloff, 0.0, 10.0) {
            return Err(format!(
                "fog height_falloff {} must be in 0..=10",
                self.height_falloff
            ));
        }
        if !within(self.ambient_scale, 0.0, 16.0) {
            return Err(format!(
                "fog ambient_scale {} must be in 0..=16",
                self.ambient_scale
            ));
        }
        if !self.base_height.is_finite() {
            return Err(format!(
                "fog base_height {} must be finite",
                self.base_height
            ));
        }
        Ok(())
    }

    /// Extinction per metre at `height`.
    pub fn extinction_at(&self, height: f32) -> f32 {
        self.density * self.height_scale(height)
    }

    /// exp(−falloff · (height − base)), with the exponent bounded.
    fn height_scale(&self, height: f32) -> f32 {
        (-self.height_falloff * (height - self.base_height))
            .clamp(-MAX_EXPONENT, MAX_EXPONENT)
            .exp()
    }

    /// Optical depth from `origin` along unit `dir` over `distance` (may be infinite).
    pub fn optical_depth(&self, origin: Vec3, dir: Vec3, distance: f32) -> f32 {
        let a = self.extinction_at(origin.y);
        let b = self.height_falloff * dir.y;
        if a <= 0.0 || distance <= 0.0 {
            return 0.0;
        }
        if distance.is_infinite() {
            return if b > 0.0 { a / b } else { f32::INFINITY };
        }
        let x = b * distance;
        match x.abs() < STRAIGHT {
            true => a * distance * (1.0 - 0.5 * x),
            false => a * -(-x).exp_m1() / b,
        }
    }

    /// The distance along unit `dir` from `origin` where optical depth reaches `depth` (None: it
    /// never does).
    pub fn distance_for_depth(&self, origin: Vec3, dir: Vec3, depth: f32) -> Option<f32> {
        let a = self.extinction_at(origin.y);
        let b = self.height_falloff * dir.y;
        if depth <= 0.0 {
            return Some(0.0);
        }
        if a <= 0.0 {
            return None;
        }
        let q = depth * b / a;
        if q.abs() < STRAIGHT {
            return Some(depth / a * (1.0 + 0.5 * q));
        }
        (q < 1.0).then(|| -(-q).ln_1p() / b)
    }

    /// Beer–Lambert transmittance from `origin` along unit `dir` over `distance`.
    pub fn transmittance(&self, origin: Vec3, dir: Vec3, distance: f32) -> f32 {
        (-self.optical_depth(origin, dir, distance)).exp()
    }

    /// The Henyey–Greenstein phase function (per steradian) at `cos_theta` between the light's
    /// travel and the scattered direction.
    pub fn phase(&self, cos_theta: f32) -> f32 {
        let g = self.anisotropy;
        let denom = (1.0 + g * g - 2.0 * g * cos_theta).max(1e-6);
        (1.0 - g * g) / (4.0 * std::f32::consts::PI * denom * denom.sqrt())
    }

    /// A unit direction drawn with density `phase(dir · axis)` per steradian from two uniform
    /// numbers in [0, 1) (M9 9.8b1); `axis` is unit length.
    pub fn sample_phase(&self, axis: Vec3, u: f32, w: f32) -> Vec3 {
        let g = self.anisotropy;
        let cos = if g.abs() < 1e-3 {
            1.0 - 2.0 * u
        } else {
            let s = (1.0 - g * g) / (1.0 - g + 2.0 * g * u);
            (1.0 + g * g - s * s) / (2.0 * g)
        }
        .clamp(-1.0, 1.0);
        let sin = (1.0 - cos * cos).max(0.0).sqrt();
        let phi = std::f32::consts::TAU * w;
        let t = axis.any_orthonormal_vector();
        let b = axis.cross(t);
        (t * (phi.cos() * sin) + b * (phi.sin() * sin) + axis * cos).normalize()
    }
}
