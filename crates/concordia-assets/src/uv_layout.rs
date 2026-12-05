//! A mesh part's UV charts as a PNG mask an agent paints a texture over (`asset.uv_layout`; M15
//! 15.4d).

use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, Method};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::module::api_error;
use crate::{AssetDb, AssetError, AssetRef, UvSet};

/// The project folder layouts are written to (scratch, rebuilt on demand).
pub const UV_LAYOUT_DIR: &str = ".concordia/uv-layout";

/// The G value of a texel a chart touches.
pub const LAYOUT_COVERED: u8 = 255;

/// The G value of a texel in a chart's padding only.
pub const LAYOUT_PADDING: u8 = 128;

/// A layout's side in texels: 256..=4096.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct LayoutSize(u32);

impl LayoutSize {
    /// The smallest side.
    pub const MIN: u32 = 256;
    /// The largest side.
    pub const MAX: u32 = 4096;
    /// The side used when none is given.
    pub const DEFAULT: Self = Self(1024);

    /// Texels per side.
    pub fn get(self) -> u32 {
        self.0
    }
}

impl TryFrom<u32> for LayoutSize {
    type Error = UvLayoutError;

    fn try_from(size: u32) -> Result<Self, UvLayoutError> {
        match (Self::MIN..=Self::MAX).contains(&size) {
            true => Ok(Self(size)),
            false => Err(UvLayoutError::Size(size)),
        }
    }
}

/// Why a layout could not be made.
#[derive(Debug, thiserror::Error)]
pub enum UvLayoutError {
    /// The part could not be found or read.
    #[error(transparent)]
    Asset(#[from] AssetError),
    /// The size is out of range.
    #[error("size: {0} is outside 256..=4096")]
    Size(u32),
    /// The part has no such UV set.
    #[error(
        "set: {part} has no {set}; generate one first (asset.unwrap, or the import setting \
         \"uv1\": \"generate\")"
    )]
    MissingSet {
        /// The part.
        part: String,
        /// "uv0" or "uv1".
        set: &'static str,
    },
}

/// One chart of a layout: its mask value, and where it is on the model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct UvChart {
    /// The chart's number (0-based, as `asset.uv_stats` counts charts).
    pub chart: u32,
    /// Its R value in the PNG: 1 + (chart % 254).
    pub mask: u8,
    /// Its 3D area, in mesh units².
    pub area: f64,
    /// Its area-weighted 3D centroid, in mesh space.
    pub centroid: [f64; 3],
    /// Texels it owns in the PNG.
    pub texels: u32,
}

/// A rendered layout: the PNG's bytes and the chart legend.
#[derive(Debug, Clone, PartialEq)]
pub struct UvLayout {
    /// The encoded RGB8 PNG.
    pub png: Vec<u8>,
    /// Each chart, in chart order.
    pub legend: Vec<UvChart>,
}

impl AssetDb {
    /// The chart layout of one mesh part's UV set (`part` names a `mesh/...` sub-asset).
    pub fn uv_layout(
        &mut self,
        part: &AssetRef,
        set: UvSet,
        size: LayoutSize,
    ) -> Result<UvLayout, UvLayoutError> {
        let _ = (part, set, size);
        Ok(UvLayout {
            png: Vec::new(),
            legend: Vec::new(),
        })
    }
}

/// Writes a PNG of a mesh part's UV charts: R = chart mask (0 none, else 1 + chart % 254), G = 255 on charts and 128 in their padding, B = 0. Returns its project path and a chart legend (3D area, centroid).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AssetUvLayout;

/// `asset.uv_layout` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AssetUvLayoutParams {
    /// The model, "asset:<id>".
    pub asset: String,
    /// The mesh part, e.g. "mesh/Rock/0" (as `asset.uv_stats` names it).
    pub part: String,
    /// The UV set to lay out.
    pub set: UvSet,
    /// Texels per side, 256..=4096 (default 1024).
    #[serde(default)]
    pub size: Option<u32>,
}

/// `asset.uv_layout` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AssetUvLayoutResult {
    /// The PNG, project-relative (under `.concordia/uv-layout/`).
    pub path: String,
    /// Chart count.
    pub charts: u32,
    /// Each chart, in chart order.
    pub legend: Vec<UvChart>,
}

impl Method for AssetUvLayout {
    const NAME: &'static str = "asset.uv_layout";
    const MUTATES: bool = false;
    type Params = AssetUvLayoutParams;
    type Result = AssetUvLayoutResult;

    fn call(
        _engine: &mut Engine,
        _: &CallCtx,
        _p: AssetUvLayoutParams,
    ) -> Result<AssetUvLayoutResult, ApiError> {
        let _ = api_error;
        Err(ApiError::new(ApiErrorKind::Internal, "not yet"))
    }
}
