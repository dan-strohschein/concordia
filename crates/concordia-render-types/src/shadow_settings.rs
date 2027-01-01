//! Shadow settings of a directional light (a component field; the renderer fits the cascades).

use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// Percentage-closer filter size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum PcfKernel {
    /// 3×3 texels (tent-filtered).
    #[default]
    X3,
    /// 5×5 texels (softer).
    X5,
}

impl PcfKernel {
    /// Kernel radius in texels.
    pub fn radius(self) -> u32 {
        match self {
            Self::X3 => 1,
            Self::X5 => 2,
        }
    }
}

/// Shadow settings of a point or spot light (M4 4.7c; `None` on the light: unshadowed).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct LocalShadowSettings {
    /// Receiver depth bias in shadow texels.
    #[reflect(range(min = 0.0, max = 10.0))]
    pub depth_bias: f32,
    /// Receiver offset along the normal, in shadow texels.
    #[reflect(range(min = 0.0, max = 10.0))]
    pub normal_bias: f32,
    /// Filter.
    pub pcf: PcfKernel,
    /// How near the light (m) things cast no shadow: a lantern round its flame, say. A cube reaching
    /// this far to each side of the light, or up to a plane this far ahead of a spot no wider than
    /// [`MAX_SPOT_FOV`].
    #[reflect(range(min = 0.01, max = 10.0))]
    #[serde(skip_serializing_if = "is_default_near")]
    pub near: f32,
}

/// [`LocalShadowSettings::near`] unless written (m).
pub const LOCAL_SHADOW_NEAR: f32 = 0.05;

/// Whether a near distance is the default (for `skip_serializing_if`).
fn is_default_near(near: &f32) -> bool {
    *near == LOCAL_SHADOW_NEAR
}

impl LocalShadowSettings {
    /// `near` within its range, the default where it isn't a number.
    pub fn near(&self) -> f32 {
        match self.near.is_finite() {
            true => self.near.clamp(0.01, 10.0),
            false => LOCAL_SHADOW_NEAR,
        }
    }

    /// [`Self::near`] as shadow rays carry it ([`near_reach`]): negative for a spot of half-angle
    /// `outer` drawn as one map, which skips up to a plane; positive for a cube.
    pub fn ray_near(&self, outer: Option<f32>) -> f32 {
        match outer.is_some_and(|o| 2.0 * o <= MAX_SPOT_FOV) {
            true => -self.near(),
            false => self.near(),
        }
    }
}

/// Widest spot cone (full angle, radians) whose shadows are one map; wider cones, like points, use
/// a cube's six faces.
pub const MAX_SPOT_FOV: f32 = 120.0 * std::f32::consts::PI / 180.0;

/// How far along the unit direction `l` from a light its shadows skip casters, as the shadow maps'
/// near planes do; `near` from [`LocalShadowSettings::ray_near`], `axis` a spot's.
pub fn near_reach(near: f32, l: Vec3, axis: Vec3) -> f32 {
    let depth = match near < 0.0 {
        true => l.dot(axis).abs(),
        false => l.abs().max_element(),
    };
    near.abs() / depth.max(1e-4)
}

impl Default for LocalShadowSettings {
    fn default() -> Self {
        Self {
            depth_bias: 1.0,
            normal_bias: 1.0,
            pcf: PcfKernel::X3,
            near: LOCAL_SHADOW_NEAR,
        }
    }
}

/// Shadow settings of a directional light.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct CascadeSettings {
    /// Cascades (1..=4).
    #[reflect(range(min = 1.0, max = 4.0))]
    pub cascades: u8,
    /// Shadows end this far from the camera (view distance).
    #[reflect(range(min = 0.1, max = 10000.0))]
    pub max_distance: f32,
    /// Blend between logarithmic (1) and uniform (0) splits.
    #[reflect(range(min = 0.0, max = 1.0))]
    pub split_lambda: f32,
    /// Shadow map size per cascade (texels per side).
    #[reflect(range(min = 64.0, max = 8192.0))]
    pub resolution: u32,
    /// Constant depth bias in world units.
    #[reflect(range(min = 0.0, max = 1.0))]
    pub depth_bias: f32,
    /// Receiver offset along the normal, in shadow texels.
    #[reflect(range(min = 0.0, max = 10.0))]
    pub normal_bias: f32,
    /// Filter.
    pub pcf: PcfKernel,
    /// Snap cascades to the texel grid so shadows do not shimmer while the camera moves.
    pub stabilize: bool,
    /// Where the cascades split (M21 21.44): `None` blends log and uniform by `split_lambda`.
    pub distribution: Option<CascadeDistribution>,
    /// The fraction of each cascade, at its far end, over which it blends into the next (Unreal's
    /// Cascade Transition Fraction; Godot's `directional_shadow_blend_splits`), 0..=0.5.
    #[reflect(range(min = 0.0, max = 0.5))]
    pub transition: f32,
    /// Filter width multiplier (Godot's `shadow_blur`), 0..=8: with the light's angular radius
    /// the penumbra widens with the distance to the blocker (Unreal's Source Angle).
    #[reflect(range(min = 0.0, max = 8.0))]
    pub softness: f32,
}

/// Where a directional light's cascades split (M21 21.44).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum CascadeDistribution {
    /// Each cascade this many times deeper than the one before (Unreal's Cascade Distribution
    /// Exponent; 1: uniform), > 0.
    Exponent(f32),
    /// The first splits' far ends as fractions of `max_distance`, ascending in (0, 1) (Godot's
    /// `directional_shadow_split_1..3`; the last cascade ends at `max_distance`).
    Fractions(Vec<f32>),
}

impl Default for CascadeSettings {
    fn default() -> Self {
        Self {
            cascades: 3,
            max_distance: 60.0,
            split_lambda: 0.75,
            resolution: 2048,
            depth_bias: 0.02,
            normal_bias: 1.5,
            pcf: PcfKernel::X3,
            stabilize: true,
            distribution: None,
            transition: 0.0,
            softness: 1.0,
        }
    }
}

impl CascadeSettings {
    /// Why these settings are invalid, if they are.
    pub fn validate(&self) -> Result<(), String> {
        match () {
            _ if !(1..=4).contains(&self.cascades) => Err("cascades must be 1..=4".into()),
            _ if !(64..=8192).contains(&self.resolution) => {
                Err("resolution must be 64..=8192".into())
            }
            _ if !(0.0..=1.0).contains(&self.split_lambda) => {
                Err("split_lambda must be in [0, 1]".into())
            }
            _ if !(self.max_distance > 0.0 && self.max_distance.is_finite()) => {
                Err("max_distance must be positive".into())
            }
            _ if !(self.depth_bias >= 0.0 && self.normal_bias >= 0.0) => {
                Err("biases must be non-negative".into())
            }
            _ if !(0.0..=0.5).contains(&self.transition) => {
                Err("transition must be in [0, 0.5]".into())
            }
            _ if !(0.0..=8.0).contains(&self.softness) => Err("softness must be in [0, 8]".into()),
            _ => self.check_distribution(),
        }
    }

    /// Why the split distribution is invalid, if it is.
    fn check_distribution(&self) -> Result<(), String> {
        match &self.distribution {
            None => Ok(()),
            Some(CascadeDistribution::Exponent(e)) if e.is_finite() && *e > 0.0 && *e <= 16.0 => {
                Ok(())
            }
            Some(CascadeDistribution::Exponent(e)) => {
                Err(format!("distribution exponent {e} must be in (0, 16]"))
            }
            Some(CascadeDistribution::Fractions(f)) => {
                let ascending = f.windows(2).all(|w| w[0] < w[1]);
                let inside = f.iter().all(|v| v.is_finite() && *v > 0.0 && *v < 1.0);
                let enough = f.len() + 1 >= usize::from(self.cascades) && f.len() < 4;
                match ascending && inside && enough {
                    true => Ok(()),
                    false => Err(format!(
                        "split fractions {f:?} must ascend in (0, 1), one per cascade but the \
                         last (at most three)"
                    )),
                }
            }
        }
    }

    /// The far view distance of each cascade over [`near`, `far`] (Unreal's distribution
    /// exponent, Godot's split fractions, or the practical λ blend of log and uniform splits).
    pub fn split_distances(&self, near: f32, far: f32) -> Vec<f32> {
        let n = self.cascades.max(1);
        match &self.distribution {
            None => practical_splits(near, far, n, self.split_lambda),
            Some(CascadeDistribution::Exponent(e)) => exponent_splits(near, far, n, *e),
            Some(CascadeDistribution::Fractions(f)) => (1..=n)
                .map(|i| match f.get(usize::from(i) - 1) {
                    Some(t) if i < n => (near + (far - near) * t).max(near),
                    _ => far,
                })
                .collect(),
        }
    }

    /// The start of cascade `c`'s blend into the next, from its near and far view distances.
    pub fn blend_start(&self, near: f32, far: f32) -> f32 {
        far - (far - near) * self.transition
    }
}

/// Far distances of `n` cascades over [near, far]: λ·log + (1-λ)·uniform.
pub fn practical_splits(near: f32, far: f32, n: u8, lambda: f32) -> Vec<f32> {
    (1..=n)
        .map(|i| {
            let t = f32::from(i) / f32::from(n);
            lambda * near * (far / near).powf(t) + (1.0 - lambda) * (near + (far - near) * t)
        })
        .collect()
}

/// Far distances of `n` cascades over [near, far], each `e` times deeper than the last.
pub fn exponent_splits(near: f32, far: f32, n: u8, e: f32) -> Vec<f32> {
    let weights: Vec<f32> = (0..n).map(|i| e.powi(i32::from(i))).collect();
    let total: f32 = weights.iter().sum();
    let mut at = 0.0;
    weights
        .iter()
        .map(|w| {
            at += w;
            near + (far - near) * at / total
        })
        .collect()
}
