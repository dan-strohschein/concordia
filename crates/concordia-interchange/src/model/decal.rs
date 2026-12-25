//! Decals (since 1.24, M21 21.18): a box on the node that projects a material along the node's
//! −Y onto what it overlaps.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::id::IxId;

/// A decal: its box (centred on the node, lengths in document units) projects `material`, which
/// lowers as a decal material, onto the surfaces inside it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxDecal {
    /// The box's size along the node's axes.
    pub size: [f64; 3],
    /// The material it projects (its base colour, metallic-roughness, normal, occlusion and
    /// emissive textures); none: the engine's built-in decal.
    #[serde(default)]
    pub material: Option<IxId>,
    /// Overlapping decals apply lowest first.
    #[serde(default)]
    pub sort_order: i32,
    /// How much of the surface's base colour the decal's replaces (0..=1).
    #[serde(default = "one")]
    pub albedo_mix: f32,
    /// Linear RGBA tint; alpha scales coverage.
    #[serde(default = "white")]
    pub modulate: [f32; 4],
    /// Scales the material's emission.
    #[serde(default = "one")]
    pub emission_energy: f32,
    /// Fades on surfaces turned away from the projection axis (0: off; 0..1).
    #[serde(default)]
    pub normal_fade: f32,
    /// Share of the box's height fading towards its top (0..=1).
    #[serde(default = "fade")]
    pub upper_fade: f32,
    /// Share of the box's height fading towards its bottom (0..=1).
    #[serde(default = "fade")]
    pub lower_fade: f32,
    /// Fades out with camera distance: begin and length, document units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance_fade: Option<[f64; 2]>,
    /// Render layers it projects onto (none: all; the engine has no decal layers, so a mask is
    /// reported).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cull_mask: Option<u32>,
    /// Its textures are read against a transparent border, so linearly filtered ones fade over
    /// half a texel at the sides (since 1.78; Godot's decals; off: hard sides).
    #[serde(default, skip_serializing_if = "is_false")]
    pub filtered_edges: bool,
}

impl Default for IxDecal {
    fn default() -> Self {
        Self {
            size: [2.0; 3],
            material: None,
            sort_order: 0,
            albedo_mix: 1.0,
            modulate: white(),
            emission_energy: 1.0,
            normal_fade: 0.0,
            upper_fade: fade(),
            lower_fade: fade(),
            distance_fade: None,
            cull_mask: None,
            filtered_edges: false,
        }
    }
}

fn is_false(v: &bool) -> bool {
    !*v
}

fn one() -> f32 {
    1.0
}

fn white() -> [f32; 4] {
    [1.0; 4]
}

fn fade() -> f32 {
    0.3
}
