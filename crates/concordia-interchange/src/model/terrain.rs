//! Terrains and landscapes.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::coords::Axis;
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
    /// Raw sample grids instead of PNGs (since 1.5): the heightmap is little-endian `u16` and
    /// weightmaps are `u8`, row-major, `columns` samples per row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid: Option<IxTerrainGrid>,
    /// Height at the heightmap's minimum (since 1.5).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub height_base: f64,
    /// The axes columns and rows run along (since 1.5; none: the document's two axes other than
    /// up, in X, Y, Z order).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axes: Option<[Axis; 2]>,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

/// The size of a raw terrain grid (since 1.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxTerrainGrid {
    /// Samples per row (along the first axis).
    pub columns: u32,
    /// Rows (along the second axis).
    pub rows: u32,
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
