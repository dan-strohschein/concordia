//! A mesh part's UV charts as a PNG mask an agent paints a texture over (`asset.uv_layout`; M15
//! 15.4d).

use std::path::Path;

use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, Method};
use concordia_core::id::AssetId;
use concordia_reflect::Reflect;
use concordia_uv_metrics::{ChartLayout, MetricSettings, UvMesh, chart_layout};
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
        let selection = self.mesh_selection(part)?;
        let Some(path) = selection.only.clone() else {
            return Err(AssetError::Reference {
                input: part.to_string(),
                reason: "name one mesh part, e.g. asset:<id>#mesh/<name>/0".to_owned(),
            }
            .into());
        };
        let mesh = self.load_mesh(part)?;
        let uvs = match set {
            UvSet::Uv0 => &mesh.uv0,
            UvSet::Uv1 => &mesh.uv1,
        };
        if uvs.is_empty() {
            return Err(UvLayoutError::MissingSet {
                part: path,
                set: set_name(set),
            });
        }
        let settings = MetricSettings {
            resolution: size.get(),
            ..MetricSettings::default()
        };
        let uv_mesh = UvMesh {
            positions: &mesh.positions,
            indices: &mesh.indices,
            uvs,
        };
        let layout = chart_layout(&uv_mesh, &settings)
            .map_err(|e| AssetError::Decode(format!("{path}: {}: {e}", set_name(set))))?;
        Ok(UvLayout {
            png: encode_png(&layout)?,
            legend: legend(&layout),
        })
    }
}

/// The R mask value of a chart: 1 + (chart % 254), so 0 stays "no chart".
fn mask(chart: u32) -> u8 {
    // 1 + (0..=253) always fits a u8.
    (1 + chart % 254) as u8
}

/// The legend entries, in chart order.
fn legend(layout: &ChartLayout) -> Vec<UvChart> {
    (0u32..)
        .zip(&layout.charts)
        .map(|(chart, info)| UvChart {
            chart,
            mask: mask(chart),
            area: info.area,
            centroid: info.centroid,
            texels: info.texels,
        })
        .collect()
}

/// The layout as an RGB8 PNG: R the chart mask, G coverage then padding, B 0; row 0 is v = 0.
fn encode_png(layout: &ChartLayout) -> Result<Vec<u8>, AssetError> {
    use image::ImageEncoder;
    let pixels: Vec<u8> = layout
        .texel_chart
        .iter()
        .zip(&layout.padded)
        .flat_map(|(label, padded)| {
            let (r, g) = match (*label, *padded) {
                (0, false) => (0, 0),
                (0, true) => (0, LAYOUT_PADDING),
                (label, _) => (mask(label - 1), LAYOUT_COVERED),
            };
            [r, g, 0]
        })
        .collect();
    let mut out = Vec::new();
    image::codecs::png::PngEncoder::new(&mut out)
        .write_image(
            &pixels,
            layout.resolution,
            layout.resolution,
            image::ExtendedColorType::Rgb8,
        )
        .map_err(|e| AssetError::Io(format!("encoding the UV layout PNG: {e}")))?;
    Ok(out)
}

/// "uv0" or "uv1".
fn set_name(set: UvSet) -> &'static str {
    match set {
        UvSet::Uv0 => "uv0",
        UvSet::Uv1 => "uv1",
    }
}

/// The project-relative file a layout is written to.
fn layout_path(id: AssetId, part: &str, set: UvSet, size: LayoutSize) -> String {
    let safe: String = part
        .chars()
        .map(
            |c| match c.is_ascii_alphanumeric() || c == '-' || c == '.' {
                true => c,
                false => '_',
            },
        )
        .collect();
    format!(
        "{UV_LAYOUT_DIR}/{id}/{safe}-{}-{}.png",
        set_name(set),
        size.get()
    )
}

/// The whole-asset reference `asset` must be, and the part reference it names with `part`.
fn part_ref(asset: &str, part: &str) -> Result<(AssetId, AssetRef), ApiError> {
    let parsed: AssetRef = asset
        .parse()
        .map_err(|e: crate::AssetRefError| api_error(e.into()).at("/asset"))?;
    match parsed {
        AssetRef::Asset { id, sub: None } => Ok((
            id,
            AssetRef::Asset {
                id,
                sub: Some(part.to_owned()),
            },
        )),
        other => Err(ApiError::new(
            ApiErrorKind::InvalidParams,
            format!(
                "asset: {other} must be a whole model, \"asset:<id>\"; name the mesh in `part`"
            ),
        )
        .at("/asset")),
    }
}

/// The API error for a layout that could not be made.
fn layout_error(e: UvLayoutError) -> ApiError {
    let message = e.to_string();
    match e {
        UvLayoutError::Asset(AssetError::NotFound(_)) => {
            ApiError::new(ApiErrorKind::InvalidParams, message).at("/part")
        }
        UvLayoutError::Asset(e) => api_error(e),
        UvLayoutError::Size(_) => ApiError::new(ApiErrorKind::InvalidParams, message).at("/size"),
        UvLayoutError::MissingSet { .. } => {
            ApiError::new(ApiErrorKind::InvalidParams, message).at("/set")
        }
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
        engine: &mut Engine,
        _: &CallCtx,
        p: AssetUvLayoutParams,
    ) -> Result<AssetUvLayoutResult, ApiError> {
        let size = match p.size {
            Some(size) => LayoutSize::try_from(size).map_err(layout_error)?,
            None => LayoutSize::DEFAULT,
        };
        let (id, part) = part_ref(&p.asset, &p.part)?;
        let project = engine.project().to_path_buf();
        let db = crate::module::db(engine)?;
        let layout = db.uv_layout(&part, p.set, size).map_err(layout_error)?;
        let path = layout_path(id, &p.part, p.set, size);
        write_file(&project.join(&path), &layout.png).map_err(api_error)?;
        Ok(AssetUvLayoutResult {
            path,
            charts: u32::try_from(layout.legend.len()).unwrap_or(u32::MAX),
            legend: layout.legend,
        })
    }
}

/// Writes `bytes` to `file`, creating its folders.
fn write_file(file: &Path, bytes: &[u8]) -> Result<(), AssetError> {
    let io = |e: std::io::Error| AssetError::Io(format!("{}: {e}", file.display()));
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(io)?;
    }
    std::fs::write(file, bytes).map_err(io)
}
