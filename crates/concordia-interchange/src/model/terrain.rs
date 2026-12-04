//! Terrains and landscapes.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::material::IxTextureRef;
use crate::id::IxId;

/// A heightmap terrain (lengths in document units).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxTerrain {
    /// The heightmap (a 16-bit PNG asset).
    pub heightmap: IxId,
    /// Width and depth.
    pub size: [f64; 2],
    /// Height at the heightmap's maximum.
    pub height_scale: f64,
    /// Paint layers, bottom first.
    #[serde(default)]
    pub layers: Vec<IxTerrainLayer>,
    /// Hole mask asset.
    #[serde(default)]
    pub holes: Option<IxId>,
}

/// One paint layer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxTerrainLayer {
    /// Albedo.
    #[serde(default)]
    pub albedo: Option<IxTextureRef>,
    /// Normal map.
    #[serde(default)]
    pub normal: Option<IxTextureRef>,
    /// Weight map asset.
    #[serde(default)]
    pub weightmap: Option<IxId>,
    /// Texture tile size in document units.
    #[serde(default)]
    pub tile_size: [f64; 2],
}
