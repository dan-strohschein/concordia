//! Lights (with their intensity units) and cameras.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// A light; it shines along the document's `forward` axis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxLight {
    /// Directional, point or spot.
    pub kind: IxLightKind,
    /// Linear color.
    pub color: [f32; 3],
    /// Brightness with its unit.
    pub intensity: IxLightIntensity,
    /// Casts shadows.
    #[serde(default)]
    pub shadows: bool,
    /// A directional light's angular radius in radians (its disc; since 1.34).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub angular_radius: f64,
    /// A directional light's shadow placement and softness (since 1.34).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<IxSunShadow>,
    /// A point or spot light's distance falloff power inside its range (since 1.54; none: 2,
    /// inverse square; Godot's `omni_attenuation`/`spot_attenuation`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub falloff_exponent: Option<f64>,
    /// A spot's eased cone instead of its inner one (since 1.69): it fades as 1 − t^this over the
    /// whole cone, t = (1 − cos θ) / (1 − cos outer) (Godot's `spot_angle_attenuation`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle_attenuation: Option<f64>,
    /// Multiplier on its bounced light (since 1.54; Unreal's Indirect Lighting Intensity).
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub indirect_scale: f64,
    /// Multiplier on its specular highlights (since 1.54; Unreal's Specular Scale).
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub specular_scale: f64,
    /// Multiplier on the light it scatters in fog (since 1.54; Unreal's Volumetric Scattering
    /// Intensity).
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub volumetric_scale: f64,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

fn is_one(v: &f64) -> bool {
    *v == 1.0
}

/// A directional light's cascaded shadows (since 1.34; lengths in document units).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxSunShadow {
    /// Cascades (1..=4; none: the engine's default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cascades: Option<u8>,
    /// Shadows end this far from the camera (none: the engine's default).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_distance: Option<f64>,
    /// The first cascades' far ends as fractions of `max_distance` (Godot's splits).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub split_fractions: Option<Vec<f64>>,
    /// Each cascade this many times deeper than the last (Unreal's distribution exponent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distribution_exponent: Option<f64>,
    /// The fraction of each cascade blended into the next, 0..=0.5.
    #[serde(default)]
    pub transition: f64,
    /// Filter width multiplier (1: the engine's).
    #[serde(default = "one")]
    pub softness: f64,
    /// Multiplier on the engine's default depth bias: the source's bias over its own default
    /// (since 1.75; none: 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth_bias_scale: Option<f64>,
    /// Multiplier on the engine's default normal bias, as `depth_bias_scale` (since 1.75).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normal_bias_scale: Option<f64>,
}

fn one() -> f64 {
    1.0
}

/// The shape of a light.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum IxLightKind {
    /// A sun.
    Directional,
    /// Omnidirectional.
    Point {
        /// Distance where it fades out, in document units.
        range: f64,
    },
    /// A cone.
    Spot {
        /// Distance where it fades out, in document units.
        range: f64,
        /// Half-angle of full intensity, radians.
        inner_angle: f64,
        /// Half-angle where it reaches zero, radians.
        outer_angle: f64,
    },
}

/// A light's brightness and the unit it is in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxLightIntensity {
    /// The value.
    pub value: f64,
    /// Its unit.
    pub unit: IxLightUnit,
}

/// Photometric units, or a pipeline-specific unitless scale.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum IxLightUnit {
    /// Illuminance (directional lights).
    Lux,
    /// Luminous power (point and spot lights).
    Lumen,
    /// Luminous intensity (point and spot lights).
    Candela,
    /// Luminance (area and emissive lights).
    Nits,
    /// A unitless multiplier (Godot without physical units, Unity built-in).
    Unitless {
        /// The pipeline whose scale it is, e.g. "godot-energy".
        source_pipeline: String,
    },
}

/// A camera; it looks along the document's `forward` axis.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxCamera {
    /// Projection.
    pub projection: IxProjection,
    /// The highest priority camera is the default view.
    #[serde(default)]
    pub priority: i32,
    /// The camera's own post-processing, over its scene's environment (since 1.6).
    #[serde(default)]
    pub post: Option<crate::model::post::IxPost>,
}

/// How a camera projects (lengths in document units).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum IxProjection {
    /// Perspective.
    Perspective {
        /// Vertical field of view, radians.
        fov_y: f64,
        /// Near plane.
        near: f64,
        /// Far plane.
        far: f64,
    },
    /// Orthographic.
    Orthographic {
        /// Visible height.
        height: f64,
        /// Near plane.
        near: f64,
        /// Far plane.
        far: f64,
    },
}
