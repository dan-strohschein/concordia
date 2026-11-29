//! Garments in play (M8 8.10a): the authored `WornGarment` and `ClothWind`, and the
//! presentation-only `ClothStatus` agents read.

use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// Wears a garment in play: the entity's skinned mesh is the garment's source; `[cloth]` solves it
/// each tick from its pose owner's skinning and draws it through a `ClothRenderer`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Physics")]
#[serde(deny_unknown_fields)]
pub struct WornGarment {
    /// Project-relative `.garment.ron`.
    pub garment: String,
    /// Project-relative `.proxies.ron`: the wearer's body as cloth collides with it (none: none).
    #[serde(default)]
    pub proxies: Option<String>,
}

/// Wind for every garment in play (the first one in entity order counts).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Physics", default)]
#[serde(deny_unknown_fields)]
pub struct ClothWind {
    /// The air's velocity (m/s).
    pub velocity: Vec3,
    /// How quickly cloth takes it up (per second, 0 or more).
    #[reflect(range(min = 0.0, max = 1000.0))]
    pub drag: f32,
}

/// What a worn garment is doing this tick (presentation-only, never hashed; for agents).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Physics", presentation, default)]
#[serde(deny_unknown_fields)]
pub struct ClothStatus {
    /// Where it is solved: `cpu` or `gpu`.
    pub backend: String,
    /// Simulation vertices.
    pub vertices: u32,
    /// Vertices skinned exactly (max distance 0).
    pub anchors: u32,
    /// Ticks solved so far.
    pub ticks: u64,
    /// Colliders it met this tick (body proxies and world shapes).
    pub colliders: u32,
    /// Its fastest vertex this tick (m/s).
    pub max_speed: f32,
    /// How far its furthest vertex is from the skinned pose (m).
    pub max_from_skin: f32,
    /// Why it stopped being solved (it then holds its last shape).
    #[serde(default)]
    pub error: Option<String>,
    /// The GPU time of its last step (ms; none on the CPU or when the device can't measure it).
    #[serde(default)]
    pub gpu_ms: Option<f32>,
}
