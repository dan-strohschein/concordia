//! Format-neutral model import shared by the glTF, FBX and OBJ importers.
//!
//! An importer reads its format into a [`ModelTree`] and mesh streams; this crate names the
//! sub-assets, writes the prefab, generates UVs, finishes meshes (normals, UVs, tangents), picks texture color
//! spaces and reduces skin weights, so every model format produces the same artifacts.

mod lods;
mod material;
mod mesh;
mod meshlets;
mod names;
mod outline;
mod prefab;
mod settings;
mod skin;
mod texture;
mod uvs;

pub use lods::attach_lods;
pub use material::{MaterialValues, TextureFile, import_materials, import_textures};
pub use mesh::{finish_mesh, generate_tangents};
pub use meshlets::{AUTO_MIN_TRIANGLES, MeshletContext, MeshletMode, attach_meshlets};
pub use names::unique_names;
pub use outline::{ModelOutline, OutlineReader};
pub use prefab::{
    EntitySummary, MeshPart, ModelNode, ModelTree, PrefabSummary, load_prefab, load_prefab_doc,
    write_prefab,
};
pub use settings::{ModelSettings, check_sample_rate};
pub use skin::{MAX_INFLUENCES, reduce_influences};
pub use texture::TextureUsage;
pub use uvs::{
    UV_PADDING_TEXELS, Uv1Mode, UvContext, UvResolution, UvSettings, UvsMode, finish_part,
    generate_uvs,
};

use concordia_assets::{
    Artifact, AssetError, AssetKind, CameraData, ClipData, ImportOutput, LightData, Material,
    MeshData, SkinData, TextureData, encode,
};
use concordia_reflect::{Reflect, TypeInfo};

/// The reflected artifact types every model importer writes (its `Importer::output_types`).
pub fn model_output_types() -> Vec<&'static TypeInfo> {
    vec![
        MeshData::type_info(),
        TextureData::type_info(),
        Material::type_info(),
        SkinData::type_info(),
        ClipData::type_info(),
        LightData::type_info(),
        CameraData::type_info(),
    ]
}

/// Postcard-encodes `data` as the artifact at `sub`.
pub fn insert_artifact<T: serde::Serialize>(
    out: &mut ImportOutput,
    sub: String,
    kind: AssetKind,
    data: &T,
) -> Result<(), AssetError> {
    let bytes = encode(data)?;
    out.artifacts.insert(sub, Artifact { kind, bytes });
    Ok(())
}
