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
