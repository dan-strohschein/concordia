//! UV generation at import (M15 15.2b, ADR-0321): the `uvs`, `uv1` and `uv_resolution`
//! settings, and the unwrap that runs on each material part before `finish_mesh`, cached in the
//! derived cache, splitting vertices along its seams.

use concordia_assets::{
    AssetError, DerivedCache, ImportOutput, MeshData, UvGeneration, UvProvenance, decode, encode,
};
use concordia_core::ddc::DdcKey;
use concordia_core::jobs::JobSystem;
use concordia_unwrap::{
    ALGORITHM_VERSION, UnwrapError, UnwrapInput, UnwrapSettings, remap, unwrap,
};
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};

use crate::finish_mesh;

/// Empty texels kept around each chart, at `uv_resolution` (fixed; ADR-0321).
pub const UV_PADDING_TEXELS: u32 = 2;

/// Version of the cached unwrap's encoding; bump when [`CachedUnwrap`] changes.
const CACHE_FORMAT_VERSION: u32 = 1;

/// The sidecar's `uvs`: what an import does with `uv0`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UvsMode {
    /// The source's UVs (zero-filled when it has none).
    #[default]
    Keep,
    /// Generated when the source has none.
    GenerateIfMissing,
    /// Always generated, replacing the source's (its tangents are recomputed).
    Regenerate,
}

/// The sidecar's `uv1`: what an import does with the second UV set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Uv1Mode {
    /// The source's second set, if any.
    #[default]
    Keep,
    /// A unique, non-overlapping set generated for every part.
    Generate,
}

/// The sidecar's `uv_resolution`: the atlas size padding is measured in (16..=16384).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UvResolution(u32);

impl UvResolution {
    /// The smallest and largest resolutions the unwrapper packs for.
    pub const RANGE: std::ops::RangeInclusive<u32> = 16..=16384;

    /// A resolution, refused outside [`Self::RANGE`] with an error naming the field.
    pub fn new(texels: u32) -> Result<Self, String> {
        match Self::RANGE.contains(&texels) {
            true => Ok(Self(texels)),
            false => Err(format!("uv_resolution {texels} is outside 16..=16384")),
        }
    }

    /// Texels per side.
    pub fn get(self) -> u32 {
        self.0
    }
}

impl Default for UvResolution {
    fn default() -> Self {
        Self(1024)
    }
}

impl<'de> Deserialize<'de> for UvsMode {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        choice(
            d,
            "uvs",
            &[
                ("keep", Self::Keep),
                ("generate_if_missing", Self::GenerateIfMissing),
                ("regenerate", Self::Regenerate),
            ],
        )
    }
}

impl Uv1Mode {
    /// Each mode with its sidecar name.
    const NAMES: [(&'static str, Self); 2] = [("keep", Self::Keep), ("generate", Self::Generate)];

    /// The sidecar's name for this mode.
    pub fn name(self) -> &'static str {
        Self::NAMES
            .iter()
            .find(|(_, mode)| *mode == self)
            .map_or("keep", |(name, _)| name)
    }
}

impl Serialize for Uv1Mode {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.name())
    }
}

impl<'de> Deserialize<'de> for Uv1Mode {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        choice(d, "uv1", &Self::NAMES)
    }
}

impl<'de> Deserialize<'de> for UvResolution {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(d)?;
        let texels = value
            .as_u64()
            .and_then(|t| u32::try_from(t).ok())
            .ok_or_else(|| {
                D::Error::custom(format!(
                    "uv_resolution must be a whole number of texels, not {value}"
                ))
            })?;
        Self::new(texels).map_err(D::Error::custom)
    }
}

/// One of `options` by its string name; anything else is an error naming `field`.
fn choice<'de, D: Deserializer<'de>, T: Copy>(
    d: D,
    field: &str,
    options: &[(&str, T)],
) -> Result<T, D::Error> {
    let value = serde_json::Value::deserialize(d)?;
    options
        .iter()
        .find(|(name, _)| value.as_str() == Some(name))
        .map(|(_, mode)| *mode)
        .ok_or_else(|| {
            let names: Vec<String> = options.iter().map(|(n, _)| format!("{n:?}")).collect();
            D::Error::custom(format!(
                "{field} must be {}, not {value}",
                names.join(" or ")
            ))
        })
}

/// The UV generation settings of one import.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UvSettings {
    /// What to do with `uv0`.
    pub uvs: UvsMode,
    /// What to do with `uv1`.
    pub uv1: Uv1Mode,
    /// The atlas resolution padding is measured in (checked again by the unwrapper).
    pub resolution: u32,
}

impl Default for UvSettings {
    fn default() -> Self {
        Self {
            uvs: UvsMode::default(),
            uv1: Uv1Mode::default(),
            resolution: UvResolution::default().get(),
        }
    }
}

/// What UV generation needs from the import.
pub struct UvContext<'a> {
    /// The settings.
    pub settings: UvSettings,
    /// The import job pool.
    pub jobs: &'a JobSystem,
    /// The unwrap cache (the DDC in an import).
    pub cache: &'a dyn DerivedCache,
}

/// An unwrap as cached: the vertex split, the new triangles and their UVs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct CachedUnwrap {
    xref: Vec<u32>,
    indices: Vec<u32>,
    uvs: Vec<[f32; 2]>,
    charts: u32,
}

/// Generates the UV sets `ctx.settings` asks for on one unfinished part, splitting its vertices
/// along the seams; `None` when nothing was asked for.
pub fn generate_uvs(
    mesh: &mut MeshData,
    ctx: &UvContext<'_>,
) -> Result<Option<UvProvenance>, String> {
    let n = mesh.positions.len();
    let how = |len: usize| match len == n {
        true => UvGeneration::Replaced,
        false => UvGeneration::Filled,
    };
    let uv0 = match ctx.settings.uvs {
        UvsMode::Keep => None,
        UvsMode::GenerateIfMissing => (mesh.uv0.len() != n).then_some(UvGeneration::Filled),
        UvsMode::Regenerate => Some(how(mesh.uv0.len())),
    };
    let uv1 = match ctx.settings.uv1 {
        Uv1Mode::Keep => None,
        Uv1Mode::Generate => Some(how(mesh.uv1.len())),
    };
    if uv0.is_none() && uv1.is_none() {
        return Ok(None);
    }
    let settings = UnwrapSettings {
        resolution: ctx.settings.resolution,
        padding_texels: UV_PADDING_TEXELS,
    };
    let unwrapped = cached_unwrap(mesh, &settings, ctx)?;
    split(mesh, &unwrapped)?;
    if uv0.is_some() {
        mesh.uv0.clone_from(&unwrapped.uvs);
        mesh.tangents.clear();
    }
    if uv1.is_some() {
        mesh.uv1 = unwrapped.uvs;
    }
    Ok(Some(UvProvenance {
        uv0,
        uv1,
        charts: unwrapped.charts,
        source_vertices: u32::try_from(n).map_err(|_| "more than 2^32 vertices")?,
        vertices: u32::try_from(mesh.positions.len()).map_err(|_| "more than 2^32 vertices")?,
        resolution: settings.resolution,
    }))
}

/// Generates UVs as [`generate_uvs`] does, records its notes and provenance under `sub`, then
/// finishes the part.
pub fn finish_part(
    mesh: &mut MeshData,
    sub: &str,
    ctx: &UvContext<'_>,
    out: &mut ImportOutput,
) -> Result<(), String> {
    if let Some(provenance) = generate_uvs(mesh, ctx)? {
        out.notes.extend(provenance.notes(sub));
        out.uv_provenance.insert(sub.to_owned(), provenance);
    }
    finish_mesh(mesh)
}

/// The unwrap of `mesh`: from the cache when a valid entry exists, else run and cached.
fn cached_unwrap(
    mesh: &MeshData,
    settings: &UnwrapSettings,
    ctx: &UvContext<'_>,
) -> Result<CachedUnwrap, String> {
    let key = cache_key(&mesh.positions, &mesh.indices, settings);
    let cached = ctx.cache.get(&key).map_err(|e| e.to_string())?;
    if let Some(hit) = cached.and_then(|bytes| fits(&bytes, mesh)) {
        return Ok(hit);
    }
    let input = UnwrapInput {
        positions: &mesh.positions,
        indices: &mesh.indices,
    };
    let built = unwrap(&input, settings, ctx.jobs).map_err(describe)?;
    let built = CachedUnwrap {
        xref: built.xref,
        indices: built.indices,
        uvs: built.uvs,
        charts: built.charts,
    };
    let bytes = encode(&built).map_err(|e: AssetError| e.to_string())?;
    ctx.cache.put(&key, &bytes).map_err(|e| e.to_string())?;
    Ok(built)
}

/// A cached unwrap that decodes and fits `mesh` (every reference in range), else `None`.
fn fits(bytes: &[u8], mesh: &MeshData) -> Option<CachedUnwrap> {
    let u: CachedUnwrap = decode(bytes).ok()?;
    let n = mesh.positions.len();
    let ok = u.indices.len() == mesh.indices.len()
        && u.uvs.len() == u.xref.len()
        && u.xref.iter().all(|&v| (v as usize) < n)
        && u.indices.iter().all(|&i| (i as usize) < u.xref.len());
    ok.then_some(u)
}

/// The derived-cache key of an unwrap: only what it reads (positions, indices, resolution,
/// padding) plus the format and algorithm versions; the same on every platform.
fn cache_key(positions: &[[f32; 3]], indices: &[u32], settings: &UnwrapSettings) -> DdcKey {
    let positions: Vec<u8> = positions
        .iter()
        .flatten()
        .flat_map(|f| f.to_le_bytes())
        .collect();
    let indices: Vec<u8> = indices.iter().flat_map(|i| i.to_le_bytes()).collect();
    DdcKey::of(&[
        b"concordia-unwrap",
        &CACHE_FORMAT_VERSION.to_le_bytes(),
        &ALGORITHM_VERSION.to_le_bytes(),
        &settings.resolution.to_le_bytes(),
        &settings.padding_texels.to_le_bytes(),
        &positions,
        &indices,
    ])
}

/// An unwrap error as an import error; a full atlas suggests a larger `uv_resolution`.
fn describe(e: UnwrapError) -> String {
    match e {
        UnwrapError::DoesNotFit {
            charts,
            resolution,
            padding,
        } => format!(
            "UV unwrap: {charts} charts don't fit a {resolution}² atlas with {padding} texels' \
             padding; set a larger uv_resolution"
        ),
        other => format!("UV unwrap: {other}"),
    }
}

/// Carries every per-vertex stream through the split and takes the new triangles. Streams
/// `finish_mesh` would fill anyway (normals, tangents, uv0) are dropped when partial.
fn split(mesh: &mut MeshData, u: &CachedUnwrap) -> Result<(), String> {
    let n = mesh.positions.len();
    for (name, len) in [
        ("uv1", mesh.uv1.len()),
        ("colors", mesh.colors.len()),
        ("joints", mesh.joints.len()),
        ("weights", mesh.weights.len()),
    ] {
        if len != 0 && len != n {
            return Err(format!("mesh: {name} has {len} entries for {n} positions"));
        }
    }
    drop_partial(&mut mesh.normals, n);
    drop_partial(&mut mesh.tangents, n);
    drop_partial(&mut mesh.uv0, n);
    let x = &u.xref;
    mesh.positions = carry(x, &mesh.positions)?;
    mesh.normals = carry(x, &mesh.normals)?;
    mesh.tangents = carry(x, &mesh.tangents)?;
    mesh.uv0 = carry(x, &mesh.uv0)?;
    mesh.uv1 = carry(x, &mesh.uv1)?;
    mesh.colors = carry(x, &mesh.colors)?;
    mesh.joints = carry(x, &mesh.joints)?;
    mesh.weights = carry(x, &mesh.weights)?;
    mesh.indices.clone_from(&u.indices);
    Ok(())
}

fn drop_partial<T>(stream: &mut Vec<T>, n: usize) {
    if stream.len() != n {
        stream.clear();
    }
}

/// `stream` through the split; an absent (empty) stream stays absent.
fn carry<T: Copy>(xref: &[u32], stream: &[T]) -> Result<Vec<T>, String> {
    match stream.is_empty() {
        true => Ok(Vec::new()),
        false => remap(xref, stream).map_err(|e| format!("UV unwrap: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uv1_modes_round_trip_through_their_sidecar_names() {
        for mode in [Uv1Mode::Keep, Uv1Mode::Generate] {
            let json = serde_json::to_value(mode).unwrap();
            assert_eq!(json, mode.name());
            assert_eq!(serde_json::from_value::<Uv1Mode>(json).unwrap(), mode);
        }
        assert_eq!(Uv1Mode::Generate.name(), "generate");
    }

    #[test]
    fn the_cache_key_reads_only_what_the_unwrap_reads() {
        let p = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let s = UnwrapSettings::default();
        let base = cache_key(&p, &[0, 1, 2], &s);
        assert_eq!(base, cache_key(&p, &[0, 1, 2], &s));
        assert_ne!(base, cache_key(&p, &[0, 2, 1], &s));
        assert_ne!(base, cache_key(&p[..2], &[0, 1, 2], &s));
        let wider = UnwrapSettings {
            resolution: 2048,
            ..s
        };
        assert_ne!(base, cache_key(&p, &[0, 1, 2], &wider));
        let padded = UnwrapSettings {
            padding_texels: 4,
            ..s
        };
        assert_ne!(base, cache_key(&p, &[0, 1, 2], &padded));
    }

    #[test]
    fn a_cached_unwrap_that_does_not_fit_the_mesh_is_ignored() {
        let mesh = MeshData {
            positions: vec![[0.0; 3]; 3],
            indices: vec![0, 1, 2],
            ..Default::default()
        };
        let good = CachedUnwrap {
            xref: vec![0, 1, 2],
            indices: vec![0, 1, 2],
            uvs: vec![[0.0; 2]; 3],
            charts: 1,
        };
        assert!(fits(&encode(&good).unwrap(), &mesh).is_some());
        let out_of_range = CachedUnwrap {
            xref: vec![0, 1, 3],
            ..good.clone()
        };
        assert!(fits(&encode(&out_of_range).unwrap(), &mesh).is_none());
        let short_uvs = CachedUnwrap {
            uvs: vec![[0.0; 2]; 2],
            ..good.clone()
        };
        assert!(fits(&encode(&short_uvs).unwrap(), &mesh).is_none());
        let bad_index = CachedUnwrap {
            indices: vec![0, 1, 3],
            ..good.clone()
        };
        assert!(fits(&encode(&bad_index).unwrap(), &mesh).is_none());
        let fewer_triangles = CachedUnwrap {
            indices: vec![],
            ..good
        };
        assert!(fits(&encode(&fewer_triangles).unwrap(), &mesh).is_none());
    }

    #[test]
    fn a_partial_stream_that_finish_mesh_cannot_fill_is_an_error() {
        let mut mesh = MeshData {
            positions: vec![[0.0; 3]; 3],
            indices: vec![0, 1, 2],
            colors: vec![[1.0; 4]; 2],
            ..Default::default()
        };
        let u = CachedUnwrap {
            xref: vec![0, 1, 2],
            indices: vec![0, 1, 2],
            uvs: vec![[0.0; 2]; 3],
            charts: 1,
        };
        let e = split(&mut mesh, &u).unwrap_err();
        assert!(e.contains("colors has 2 entries for 3 positions"), "{e}");
        mesh.colors.clear();
        mesh.normals = vec![[0.0, 0.0, 1.0]; 2];
        split(&mut mesh, &u).unwrap();
        assert!(
            mesh.normals.is_empty(),
            "partial normals are recomputed later"
        );
    }

    #[test]
    fn partial_streams_finish_mesh_fills_are_dropped_not_carried() {
        let mut mesh = MeshData {
            positions: vec![[0.0; 3]; 3],
            indices: vec![0, 1, 2],
            normals: vec![[0.0, 0.0, 1.0]; 2],
            tangents: vec![[1.0, 0.0, 0.0, 1.0]; 2],
            uv0: vec![[0.5; 2]; 2],
            ..Default::default()
        };
        let u = CachedUnwrap {
            xref: vec![0, 1, 2],
            indices: vec![0, 1, 2],
            uvs: vec![[0.0; 2]; 3],
            charts: 1,
        };
        split(&mut mesh, &u).unwrap();
        assert!(mesh.normals.is_empty(), "normals");
        assert!(mesh.tangents.is_empty(), "tangents");
        assert!(mesh.uv0.is_empty(), "uv0");
    }

    #[test]
    fn a_cached_unwrap_with_fewer_triangles_is_rebuilt() {
        let mesh = MeshData {
            positions: vec![[0.0; 3]; 4],
            indices: vec![0, 1, 2, 2, 1, 3],
            ..Default::default()
        };
        let stale = CachedUnwrap {
            xref: vec![0, 1, 2],
            indices: vec![0, 1, 2],
            uvs: vec![[0.0; 2]; 3],
            charts: 1,
        };
        assert!(
            fits(&encode(&stale).unwrap(), &mesh).is_none(),
            "one triangle cached for a mesh of two, every reference in range"
        );
    }
}
