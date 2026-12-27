//! A packaged game's assets (M19 19.3, ADR-0400): cooked artifacts read from a package's packs
//! by name. Nothing here imports: an asset the package lacks is [`AssetError::NotPacked`].

use std::collections::BTreeMap;
use std::path::Path;

use concordia_core::id::AssetId;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::AssetRef;
use crate::builtin::{Builtin, BuiltinAsset};
use crate::data::{MeshData, TextureData};
use crate::error::AssetError;
use crate::importer::AssetKind;
use crate::lut::LutData;
use crate::material::Material;
use crate::source::AssetSource;

/// The entry holding a package's [`PackedAssets`].
pub const ASSET_INDEX_ENTRY: &str = "assets.index";

/// Leads an encoded [`PackedAssets`] (postcard isn't self-describing).
const INDEX_MAGIC: &[u8] = b"concordia-packed-assets-1";

/// Named entries of a package (its packs, later ones over the base): the bytes of `name`, or
/// `None` when no pack holds it. Errors (a corrupt entry) are human-readable.
pub trait PackEntries: Send + Sync {
    /// The entry `name`'s bytes, checked against its hash.
    fn entry(&self, name: &str) -> Result<Option<Vec<u8>>, String>;
}

/// A shared package (the player's asset source and shader store read the same packs).
impl<T: PackEntries + ?Sized> PackEntries for std::sync::Arc<T> {
    fn entry(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        (**self).entry(name)
    }
}

/// The entry name of asset `id`'s artifact at `sub` (empty: its main artifact).
pub fn artifact_entry(id: AssetId, sub: &str) -> String {
    match sub.is_empty() {
        true => format!("asset/{id}"),
        false => format!("asset/{id}#{sub}"),
    }
}

/// The entry name of the project file `rel` (project-relative, `/`-separated).
pub fn file_entry(rel: &str) -> String {
    format!("file/{rel}")
}

/// What a package knows of one cooked asset: its project path, its artifacts' kinds and its
/// sub-asset ids. The sidecar's importer, settings and provenance are left out (editor-only).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PackedAsset {
    /// Project-relative source path (the source itself isn't packed).
    pub path: String,
    /// Each artifact's kind, by sub-path (empty: the main artifact).
    pub artifacts: BTreeMap<String, AssetKind>,
    /// Sub-asset ids by path, as the sidecar records them.
    pub sub_assets: BTreeMap<String, AssetId>,
}

/// Every cooked asset, by id: the package's stand-in for the project's sidecars.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PackedAssets {
    /// The assets.
    pub assets: BTreeMap<AssetId, PackedAsset>,
}

impl PackedAssets {
    /// Its bytes: postcard after a magic prefix.
    pub fn encode(&self) -> Result<Vec<u8>, AssetError> {
        let body = postcard::to_allocvec(self).map_err(|e| AssetError::Package(e.to_string()))?;
        Ok([INDEX_MAGIC, &body].concat())
    }

    /// Reads [`PackedAssets::encode`]'s bytes.
    pub fn decode(bytes: &[u8]) -> Result<Self, AssetError> {
        let body = bytes.strip_prefix(INDEX_MAGIC).ok_or_else(|| {
            AssetError::Package(format!("{ASSET_INDEX_ENTRY} is not a packed asset index"))
        })?;
        postcard::from_bytes(body)
            .map_err(|e| AssetError::Package(format!("{ASSET_INDEX_ENTRY}: {e}")))
    }
}

/// Assets read from a package only (the player's load path): never imports.
pub struct PackSource {
    entries: Box<dyn PackEntries>,
    index: PackedAssets,
}

impl std::fmt::Debug for PackSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PackSource")
            .field("assets", &self.index.assets.len())
            .finish_non_exhaustive()
    }
}

impl PackSource {
    /// A source over `entries`, reading their asset index (a package without one is refused).
    pub fn open(entries: Box<dyn PackEntries>) -> Result<Self, AssetError> {
        let bytes = entries
            .entry(ASSET_INDEX_ENTRY)
            .map_err(AssetError::Package)?
            .ok_or_else(|| {
                AssetError::Package(format!("the package has no {ASSET_INDEX_ENTRY}"))
            })?;
        let index = PackedAssets::decode(&bytes)?;
        Ok(Self { entries, index })
    }

    /// The package's asset index.
    pub fn index(&self) -> &PackedAssets {
        &self.index
    }

    /// The id of the cooked asset whose source was `rel`.
    pub fn id_at(&self, rel: &Path) -> Option<AssetId> {
        let rel = rel.to_str()?.replace('\\', "/");
        self.index
            .assets
            .iter()
            .find(|(_, a)| a.path == rel)
            .map(|(id, _)| *id)
    }

    /// A packed project file's bytes (a scene, a template, the manifest).
    pub fn file(&self, rel: &str) -> Result<Vec<u8>, AssetError> {
        self.entries
            .entry(&file_entry(rel))
            .map_err(AssetError::Package)?
            .ok_or_else(|| AssetError::NotPacked(rel.to_owned()))
    }

    /// The artifact `reference` names, with its kind; built-ins and transient assets are refused.
    pub fn load_artifact(&self, reference: &AssetRef) -> Result<(AssetKind, Vec<u8>), AssetError> {
        let AssetRef::Asset { id, sub } = reference else {
            return Err(AssetError::NotFound(format!(
                "{reference} is not an imported asset; packages hold only those"
            )));
        };
        let sub = sub.as_deref().unwrap_or_default();
        let kind = self
            .index
            .assets
            .get(id)
            .and_then(|a| a.artifacts.get(sub))
            .copied()
            .ok_or_else(|| AssetError::NotPacked(reference.to_string()))?;
        let bytes = self
            .entries
            .entry(&artifact_entry(*id, sub))
            .map_err(AssetError::Package)?
            .ok_or_else(|| AssetError::NotPacked(reference.to_string()))?;
        Ok((kind, bytes))
    }

    /// Any postcard-encoded artifact of kind `want`.
    pub fn load<T: DeserializeOwned>(
        &self,
        reference: &AssetRef,
        want: AssetKind,
    ) -> Result<T, AssetError> {
        let (kind, bytes) = self.load_artifact(reference)?;
        if kind != want {
            return Err(AssetError::Decode(format!(
                "{reference} is a {kind:?}, not a {want:?}"
            )));
        }
        postcard::from_bytes(&bytes).map_err(|e| AssetError::Decode(format!("{reference}: {e}")))
    }

    /// The prefab document a cooked model holds, read with `registry`'s types.
    pub fn load_prefab_doc(
        &self,
        reference: &AssetRef,
        registry: &concordia_reflect::TypeRegistry,
    ) -> Result<concordia_scene::PrefabDoc, AssetError> {
        let (kind, bytes) = self.load_artifact(reference)?;
        crate::db::prefab_doc(reference, kind, bytes, registry)
    }

    /// A built-in, or the cooked artifact of kind `want`.
    fn builtin_or<T: DeserializeOwned>(
        &self,
        reference: &AssetRef,
        want: AssetKind,
        builtin: impl FnOnce(BuiltinAsset) -> Option<T>,
    ) -> Result<T, AssetError> {
        match Builtin::of(reference) {
            Some(found) => builtin(found)
                .ok_or_else(|| AssetError::Decode(format!("{reference} is not a {want:?}"))),
            None => self.load(reference, want),
        }
    }
}

impl AssetSource for PackSource {
    fn artifact(&mut self, reference: &AssetRef, kind: AssetKind) -> Result<Vec<u8>, String> {
        let (found, bytes) = self.load_artifact(reference).map_err(|e| e.to_string())?;
        match found == kind {
            true => Ok(bytes),
            false => Err(format!("{reference} is a {found:?}, not a {kind:?}")),
        }
    }

    fn mesh(&mut self, reference: &AssetRef) -> Result<MeshData, String> {
        self.builtin_or(reference, AssetKind::Mesh, |b| match b {
            BuiltinAsset::Mesh(m) => Some(m),
            _ => None,
        })
        .map_err(|e| e.to_string())
    }

    fn material(&mut self, reference: &AssetRef) -> Result<Material, String> {
        self.builtin_or(reference, AssetKind::Material, |b| match b {
            BuiltinAsset::Material(m) => Some(m),
            _ => None,
        })
        .map_err(|e| e.to_string())
    }

    fn texture(&mut self, reference: &AssetRef) -> Result<TextureData, String> {
        self.builtin_or(reference, AssetKind::Texture, |b| match b {
            BuiltinAsset::Texture(t) => Some(t),
            _ => None,
        })
        .map_err(|e| e.to_string())
    }

    fn lut(&mut self, reference: &AssetRef) -> Result<LutData, String> {
        let lut: LutData = self
            .builtin_or(reference, AssetKind::Lut, |b| match b {
                BuiltinAsset::Lut(l) => Some(l),
                _ => None,
            })
            .map_err(|e| e.to_string())?;
        lut.validate().map_err(|e| format!("{reference}: {e}"))?;
        Ok(lut)
    }
}
