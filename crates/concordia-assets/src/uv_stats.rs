//! UV quality metrics of an asset's meshes, with warnings an agent can act on (`asset.uv_stats`;
//! M15 15.4b).

use std::collections::{BTreeMap, BTreeSet};

use concordia_api::{ApiError, CallCtx, Engine, Method};
use concordia_core::id::AssetId;
use concordia_reflect::{Reflect, TypeRegistry};
use concordia_uv_metrics::{MetricSettings, UvMesh, UvMetrics, measure};
use serde::{Deserialize, Serialize};

use crate::db::prefab_doc;
use crate::module::api_error;
use crate::{
    AssetDb, AssetError, AssetKind, AssetRef, MeshData, MeshRenderer, UvGeneration, UvProvenance,
    UvSet,
};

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
}

/// One UV set's quality (the M15 metric definitions; 1024 texels, 2 texels of padding).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct UvSetStats {
    /// Area-weighted L2 stretch; 1.0 is ideal.
    pub l2_stretch: f64,
    /// Worst-triangle stretch; 1.0 is ideal.
    pub linf_stretch: f64,
    /// Flipped or UV-degenerate triangles.
    pub flips: u32,
    /// Pairs of triangles whose UVs overlap.
    pub overlaps: u32,
    /// Connected UV charts.
    pub charts: u32,
    /// Unit-square fraction used, padding included.
    pub utilisation: f64,
    /// Total 3D length of the seams.
    pub seam_length: f64,
    /// Seam length / √(3D area).
    pub seam_length_normalised: f64,
    /// Triangles with a UV outside [0, 1]².
    pub out_of_unit_square: u32,
    /// How the import generated this set (absent: from the source).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub generated: Option<UvGeneration>,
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
            generated: None,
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

    fn uv1_missing(material: &AssetRef, slots: &[String]) -> Self {
        Self {
            code: Self::UV1_MISSING_BUT_READ.to_owned(),
            set: UvSet::Uv1,
            message: format!(
                "{material} reads uv1 in {}, but the mesh has no uv1, so those textures read uv0 \
                 instead; give the mesh a second UV set or set those slots to Uv0",
                slots.join(", ")
            ),
        }
    }

    fn overlap(set: UvSet, pairs: u32) -> Self {
        let name = set_name(set);
        Self {
            code: Self::UVS_OVERLAP.to_owned(),
            set,
            message: format!(
                "{pairs} pairs of triangles overlap in {name}: fine for tiling or mirrored \
                 textures, but baking (lightmaps, AO, painted textures) needs unique UVs"
            ),
        }
    }

    fn all_zero(set: UvSet) -> Self {
        let name = set_name(set);
        Self {
            code: Self::UVS_ALL_ZERO.to_owned(),
            set,
            message: format!(
                "every {name} coordinate is zero (the source has no UVs), so textures read one \
                 texel; import UVs with the model or generate them"
            ),
        }
    }
}

impl AssetDb {
    /// UV statistics for every mesh of `asset` (or the one sub-asset it names); `registry` reads
    /// the model's prefab to find each part's materials.
    pub fn uv_stats(
        &mut self,
        asset: &AssetRef,
        registry: &TypeRegistry,
    ) -> Result<Vec<MeshUvs>, AssetError> {
        let selection = self.mesh_selection(asset)?;
        let materials = self.part_materials(selection.id, registry)?;
        let mut out = Vec::new();
        for path in selection.selected() {
            let part = selection.part(path);
            let mesh = self.load_mesh(&part)?;
            let generated = self.uv_provenance(&part)?;
            let readers = match mesh.uv1.is_empty() {
                true => self.uv1_readers(materials.get(path))?,
                false => Vec::new(),
            };
            out.push(describe(path, &mesh, &readers, generated)?);
        }
        Ok(out)
    }

    /// The materials the model's prefab draws each of its mesh sub-assets with (none when the
    /// asset has no prefab as its main artifact).
    fn part_materials(
        &mut self,
        id: AssetId,
        registry: &TypeRegistry,
    ) -> Result<BTreeMap<String, BTreeSet<AssetRef>>, AssetError> {
        let model = AssetRef::Asset { id, sub: None };
        let mut out: BTreeMap<String, BTreeSet<AssetRef>> = BTreeMap::new();
        let (kind, bytes) = match self.load_artifact(&model) {
            Ok(artifact) => artifact,
            // The asset exists (its meshes were found), but has no main artifact.
            Err(AssetError::NotFound(_)) => return Ok(out),
            Err(e) => return Err(e),
        };
        if kind != AssetKind::Prefab {
            return Ok(out);
        }
        let prefab = prefab_doc(&model, kind, bytes, registry)?;
        let renderers = prefab
            .entities
            .iter()
            .filter_map(|e| e.components.get(MeshRenderer::type_info().name))
            .filter_map(|c| c.as_any().downcast_ref::<MeshRenderer>());
        for renderer in renderers {
            if let AssetRef::Asset {
                id: mesh_id,
                sub: Some(sub),
            } = &renderer.mesh
                && *mesh_id == id
            {
                out.entry(sub.clone())
                    .or_default()
                    .insert(renderer.material.clone());
            }
        }
        Ok(out)
    }

    /// Each material that reads `uv1`, with the slots that read it.
    fn uv1_readers(
        &mut self,
        materials: Option<&BTreeSet<AssetRef>>,
    ) -> Result<Vec<(AssetRef, Vec<String>)>, AssetError> {
        let mut out = Vec::new();
        for reference in materials.into_iter().flatten() {
            let slots = self.load_material(reference)?.slots_reading(UvSet::Uv1);
            if !slots.is_empty() {
                out.push((reference.clone(), slots));
            }
        }
        Ok(out)
    }
}

/// One part's entry: both sets measured (with how the import generated them), and its warnings.
fn describe(
    path: &str,
    mesh: &MeshData,
    uv1_readers: &[(AssetRef, Vec<String>)],
    generated: Option<UvProvenance>,
) -> Result<MeshUvs, AssetError> {
    let mut uv0 = measure_set(path, mesh, UvSet::Uv0, &mesh.uv0)?;
    uv0.generated = generated.as_ref().and_then(|g| g.uv0);
    let uv1 = match mesh.uv1.is_empty() {
        true => None,
        false => Some(UvSetStats {
            generated: generated.as_ref().and_then(|g| g.uv1),
            ..measure_set(path, mesh, UvSet::Uv1, &mesh.uv1)?
        }),
    };
    let mut warnings: Vec<UvWarning> = uv1_readers
        .iter()
        .map(|(material, slots)| UvWarning::uv1_missing(material, slots))
        .collect();
    warnings.extend(set_warnings(UvSet::Uv0, &mesh.uv0, &uv0));
    if let Some(stats) = &uv1 {
        warnings.extend(set_warnings(UvSet::Uv1, &mesh.uv1, stats));
    }
    Ok(MeshUvs {
        sub_asset: path.to_owned(),
        vertices: count(mesh.positions.len()),
        triangles: count(mesh.indices.len() / 3),
        uv0,
        uv1,
        warnings,
    })
}

/// A count as reported (meshes are far below `u32::MAX` vertices).
fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// One set's metrics at the default settings.
fn measure_set(
    path: &str,
    mesh: &MeshData,
    set: UvSet,
    uvs: &[[f32; 2]],
) -> Result<UvSetStats, AssetError> {
    let uv_mesh = UvMesh {
        positions: &mesh.positions,
        indices: &mesh.indices,
        uvs,
    };
    measure(&uv_mesh, &MetricSettings::default())
        .map(|m| UvSetStats::from_metrics(&m))
        .map_err(|e| AssetError::Decode(format!("{path}: {}: {e}", set_name(set))))
}

/// The warnings one set's own UVs raise: all zero, or else overlapping.
fn set_warnings(set: UvSet, uvs: &[[f32; 2]], stats: &UvSetStats) -> Option<UvWarning> {
    if uvs.iter().flatten().all(|c| *c == 0.0) {
        return Some(UvWarning::all_zero(set));
    }
    (stats.overlaps > 0).then(|| UvWarning::overlap(set, stats.overlaps))
}

/// "uv0" or "uv1".
fn set_name(set: UvSet) -> &'static str {
    match set {
        UvSet::Uv0 => "uv0",
        UvSet::Uv1 => "uv1",
    }
}

/// UV quality per mesh part and UV set (stretch, flips, overlaps, charts, utilisation, seams), whether the import generated each set, and warnings to act on.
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
        let asset: AssetRef = p
            .asset
            .parse()
            .map_err(|e: crate::AssetRefError| api_error(e.into()))?;
        let (registry, db) = engine.registry_and_state_mut::<AssetDb>();
        let db = db.ok_or_else(crate::module::no_db)?;
        Ok(AssetUvStatsResult {
            meshes: db.uv_stats(&asset, registry).map_err(api_error)?,
        })
    }
}
