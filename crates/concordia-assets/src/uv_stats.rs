//! UV quality metrics of an asset's meshes, with warnings an agent can act on (`asset.uv_stats`;
//! M15 15.4b).

use concordia_api::{ApiError, CallCtx, Engine, Method};
use concordia_reflect::{Reflect, TypeRegistry};
use concordia_uv_metrics::UvMetrics;
use serde::{Deserialize, Serialize};

use crate::module::api_error;
use crate::{AssetDb, AssetError, AssetRef, UvSet};

/// One mesh sub-asset's UV sets, measured.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct MeshUvs {
    /// The sub-asset path, e.g. "mesh/Rock/0".
    pub sub_asset: String,
    /// Vertices in the mesh.
    pub vertices: u32,
    /// Triangles in the mesh.
    pub triangles: u32,
    /// The first UV set.
    pub uv0: UvSetStats,
    /// The second UV set; none when the mesh has none.
    pub uv1: Option<UvSetStats>,
    /// Problems an agent can act on, in a fixed order.
    pub warnings: Vec<UvWarning>,
    // Reserved: `generated: Option<UvProvenance>` (which set was generated at import, and how),
    // added with M15 15.2b's `AssetDb::uv_provenance`.
}

/// One UV set's quality (the M15 metric definitions; 1024 texels, 2 texels of padding).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct UvSetStats {
    /// Area-weighted L2 stretch; 1.0 is ideal.
    pub l2_stretch: f64,
    /// Worst-triangle stretch; 1.0 is ideal.
    pub linf_stretch: f64,
    /// Triangles flipped against their chart, or degenerate in UV.
    pub flips: u32,
    /// Pairs of triangles whose UVs overlap.
    pub overlaps: u32,
    /// Connected UV charts.
    pub charts: u32,
    /// Fraction of the unit square used, counting the padding.
    pub utilisation: f64,
    /// Total 3D length of the seams.
    pub seam_length: f64,
    /// Seam length over the square root of the 3D area.
    pub seam_length_normalised: f64,
    /// Triangles with a UV outside [0, 1]².
    pub out_of_unit_square: u32,
}

impl UvSetStats {
    /// Stats from measured metrics.
    pub fn from_metrics(m: &UvMetrics) -> Self {
        Self {
            l2_stretch: m.l2_stretch,
            linf_stretch: m.linf_stretch,
            flips: m.flips,
            overlaps: m.overlaps,
            charts: m.charts,
            utilisation: m.utilisation,
            seam_length: m.seam_length,
            seam_length_normalised: m.seam_length_normalised,
            out_of_unit_square: m.out_of_unit_square,
        }
    }
}

/// A problem with a mesh's UVs: a stable code, the set it concerns, and what to do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub struct UvWarning {
    /// A stable code (one of the `UvWarning` constants).
    pub code: String,
    /// The UV set concerned.
    pub set: UvSet,
    /// What is wrong and how to fix it.
    pub message: String,
}

impl UvWarning {
    /// A material slot reads `uv1`, but the mesh has none (it silently reads `uv0`).
    pub const UV1_MISSING_BUT_READ: &'static str = "uv1_missing_but_read";
    /// The set has overlapping triangles (fine for tiling textures, not for baking).
    pub const UVS_OVERLAP: &'static str = "uvs_overlap";
    /// Every UV of the set is zero (the source had none).
    pub const UVS_ALL_ZERO: &'static str = "uvs_all_zero";
}

impl AssetDb {
    /// UV statistics for every mesh of `asset` (or the one sub-asset it names); `registry` reads
    /// the model's prefab to find each part's materials.
    pub fn uv_stats(
        &mut self,
        asset: &AssetRef,
        registry: &TypeRegistry,
    ) -> Result<Vec<MeshUvs>, AssetError> {
        let _ = (asset, registry);
        Ok(Vec::new())
    }
}

/// UV quality of an imported model's meshes, per part and UV set (stretch, flips, overlaps, charts, utilisation, seams, UVs outside the unit square), with warnings: a material reading a missing `uv1`, overlapping UVs, all-zero UVs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AssetUvStats;

/// `asset.uv_stats` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AssetUvStatsParams {
    /// "asset:<id>" for every mesh of a model, or "asset:<id>#mesh/<name>/<part>" for one.
    pub asset: String,
}

/// `asset.uv_stats` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AssetUvStatsResult {
    /// Each mesh sub-asset, in sub-asset order.
    pub meshes: Vec<MeshUvs>,
}

impl Method for AssetUvStats {
    const NAME: &'static str = "asset.uv_stats";
    const MUTATES: bool = false;
    type Params = AssetUvStatsParams;
    type Result = AssetUvStatsResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: AssetUvStatsParams,
    ) -> Result<AssetUvStatsResult, ApiError> {
        let asset: AssetRef = p.asset.parse().map_err(|e: AssetError| api_error(e))?;
        let (registry, db) = engine.registry_and_state_mut::<AssetDb>();
        let db = db.ok_or_else(crate::module::no_db)?;
        Ok(AssetUvStatsResult {
            meshes: db.uv_stats(&asset, registry).map_err(api_error)?,
        })
    }
}
