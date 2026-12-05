//! Simple materials (FBX, OBJ/MTL) → textures (`texture/<file stem>`) and materials
//! (`material/<name>`, one `Slab` each). Moved from the FBX importer in M15 15.2a.

use std::collections::BTreeMap;
use std::path::Path;

use concordia_assets::{
    AlphaMode, AssetError, AssetKind, AssetRef, ImportOutput, Material, Slab, SubIds, decode_image,
};

use crate::{TextureUsage, insert_artifact};

/// A material's PBR values and the indices of the texture files it uses.
#[derive(Debug, Clone, PartialEq)]
pub struct MaterialValues {
    /// The source's material name.
    pub name: String,
    /// Linear RGBA (alpha below 1 blends).
    pub base_color: [f32; 4],
    /// Metalness (clamped to 0..=1).
    pub metallic: f32,
    /// Perceptual roughness (clamped to 0..=1).
    pub roughness: f32,
    /// Emitted color (clamped to 0..=1).
    pub emissive: [f32; 3],
    /// Emission strength (0: none).
    pub emissive_strength: f32,
    /// Base color texture file.
    pub base_color_texture: Option<usize>,
    /// Normal map file.
    pub normal_texture: Option<usize>,
    /// Emissive texture file.
    pub emissive_texture: Option<usize>,
}

/// An image a material uses: its path relative to the source and any embedded bytes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TextureFile {
    /// Path relative to the source file (`\` or `/` separated).
    pub relative_filename: String,
    /// Embedded bytes (empty: read the file next to the source).
    pub content: Vec<u8>,
}

impl TextureFile {
    /// The file's stem, which names its texture sub-asset.
    pub fn stem(&self) -> Option<String> {
        let path = self.relative_filename.replace('\\', "/");
        Path::new(&path).file_stem()?.to_str().map(str::to_owned)
    }
}

/// Decodes every texture file a material uses (embedded bytes, else the file next to the source).
/// A missing external file is skipped with a warning; returns the file index → sub-path map.
pub fn import_textures(
    files: &[TextureFile],
    materials: &[MaterialValues],
    names: &[String],
    read_relative: &dyn Fn(&str) -> Result<Vec<u8>, AssetError>,
    out: &mut ImportOutput,
) -> Result<BTreeMap<usize, String>, String> {
    let mut paths = BTreeMap::new();
    for (index, usage) in usages(materials) {
        let file = files
            .get(index)
            .ok_or_else(|| format!("missing texture file {index}"))?;
        let name = names
            .get(index)
            .ok_or_else(|| format!("texture file {index} has no name"))?;
        let Some(bytes) = file_bytes(file, read_relative) else {
            continue;
        };
        let sub = format!("texture/{name}");
        let texture = decode_image(&bytes, &usage.settings()).map_err(|e| format!("{sub}: {e}"))?;
        insert_artifact(out, sub.clone(), AssetKind::Texture, &texture)
            .map_err(|e| e.to_string())?;
        paths.insert(index, sub);
    }
    Ok(paths)
}

fn file_bytes(
    file: &TextureFile,
    read_relative: &dyn Fn(&str) -> Result<Vec<u8>, AssetError>,
) -> Option<Vec<u8>> {
    if !file.content.is_empty() {
        return Some(file.content.clone());
    }
    let path = file.relative_filename.replace('\\', "/");
    match read_relative(&path) {
        Ok(bytes) => Some(bytes),
        Err(e) => {
            tracing::warn!(target: "concordia::assets", texture = %path, error = %e, "model texture not found; the material keeps its factor");
            None
        }
    }
}

/// The first use of each file (base color and emissive are color; normal maps are normals).
fn usages(materials: &[MaterialValues]) -> BTreeMap<usize, TextureUsage> {
    let mut map = BTreeMap::new();
    for m in materials {
        for (file, usage) in [
            (m.base_color_texture, TextureUsage::Color),
            (m.emissive_texture, TextureUsage::Color),
            (m.normal_texture, TextureUsage::Normal),
        ] {
            if let Some(file) = file {
                map.entry(file).or_insert(usage);
            }
        }
    }
    map
}

/// Imports every material as one slab named by `names` (same order); `images` maps texture
/// file indices to their sub-paths.
pub fn import_materials(
    materials: &[MaterialValues],
    images: &BTreeMap<usize, String>,
    names: &[String],
    emission_scale: f32,
    sub_ids: &SubIds,
    out: &mut ImportOutput,
) -> Result<(), AssetError> {
    if names.len() != materials.len() {
        return Err(AssetError::Decode(format!(
            "{} material names for {} materials",
            names.len(),
            materials.len()
        )));
    }
    let parent = sub_ids.parent();
    let texture = |file: Option<usize>| -> Option<AssetRef> {
        format!("asset:{parent}#{}", images.get(&file?)?)
            .parse()
            .ok()
    };
    for (m, name) in materials.iter().zip(names) {
        let mut slab = slab(m, &texture);
        slab.emissive_strength *= emission_scale;
        let material = Material {
            alpha_mode: if slab.base_color[3] < 1.0 {
                AlphaMode::Blend
            } else {
                AlphaMode::Opaque
            },
            ..Material::from_slab(slab)
        };
        let sub = format!("material/{name}");
        material
            .validate()
            .map_err(|e| AssetError::Decode(format!("{sub}: {e}")))?;
        insert_artifact(out, sub, AssetKind::Material, &material)?;
    }
    Ok(())
}

/// The material's values (sanitized into the slab's ranges) and textures as one slab.
fn slab(m: &MaterialValues, texture: &dyn Fn(Option<usize>) -> Option<AssetRef>) -> Slab {
    let defaults = Slab::default();
    let unit = |v: f32, default: f32| {
        if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            default
        }
    };
    let glows = m.emissive_strength.is_finite()
        && m.emissive_strength > 0.0
        && m.emissive.iter().any(|c| *c > 0.0);
    let (emissive, emissive_strength) = match glows {
        true => (
            m.emissive.map(|c| unit(c, 0.0)),
            m.emissive_strength.min(1.0e6),
        ),
        false => ([0.0; 3], 1.0),
    };
    Slab {
        base_color: std::array::from_fn(|i| unit(m.base_color[i], 1.0)),
        base_color_texture: texture(m.base_color_texture),
        metallic: unit(m.metallic, defaults.metallic),
        roughness: unit(m.roughness, defaults.roughness),
        normal_texture: texture(m.normal_texture),
        emissive,
        emissive_strength,
        emissive_texture: texture(m.emissive_texture),
        ..defaults
    }
}
