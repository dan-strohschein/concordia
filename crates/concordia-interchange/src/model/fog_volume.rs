//! Fog volumes (since 1.26, M21 21.17): a box or ellipsoid on the node where a fog material adds
//! its medium to the world's fog.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::id::IxId;

/// The volume's shape, centred on the node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum IxFogShape {
    /// An axis-aligned box of `size`.
    #[default]
    Box,
    /// The ellipsoid inscribed in that box.
    Ellipsoid,
}

/// A fog volume: `material` (lowered in the Fog domain) gives the density, albedo and emission at
/// each point inside the shape (`size` in document units along the node's axes).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxFogVolume {
    /// The shape.
    #[serde(default)]
    pub shape: IxFogShape,
    /// The shape's extent along the node's axes.
    pub size: [f64; 3],
    /// The fog material; none: the engine's built-in white fog.
    #[serde(default)]
    pub material: Option<IxId>,
    /// Extinction per metre multiplying the material's density; negative removes fog (since
    /// 1.59).
    #[serde(default = "one")]
    pub density: f64,
    /// Share of the smallest half-extent over which the density fades in from the surface (0..=1).
    #[serde(default = "edge_fade")]
    pub edge_fade: f64,
}

fn one() -> f64 {
    1.0
}

fn edge_fade() -> f64 {
    0.1
}
