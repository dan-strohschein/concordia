//! The Wavefront OBJ importer (`.obj`, with `.mtl` companions, through tobj): each object or
//! group is a mesh, each `usemtl` material a part, MTL materials one `Slab` each, and the
//! objects a prefab, in the glTF and FBX importers' asset types.
//!
//! OBJ has no unit or axis convention; the importer reads it as meters, Y-up (as exporters
//! write it), and flips V (OBJ's V points up, the engine's down).

#![deny(unsafe_code)]

mod group;
mod material;
mod mesh;
mod outline;
mod parse;
mod prefab;

use std::path::Path;

use concordia_assets::{AssetError, ImportInput, ImportOutput, Importer, companion_path};
use concordia_import_model::{
    MeshletContext, ModelSettings, TextureFile, UvContext, import_materials, import_textures,
    unique_names,
};

/// The OBJ importer's `uvs` default: OBJ files often have no `vt` (M15 R2).
const UVS_DEFAULT: &str = "generate_if_missing";

/// The OBJ importer.
#[derive(Debug, Clone, Copy, Default)]
pub struct ObjImporter;

impl Importer for ObjImporter {
    /// The prefab and materials are named from the file's stem and reference its own sub-assets.
    fn keys_on_identity(&self) -> bool {
        true
    }

    fn name(&self) -> &'static str {
        "obj"
    }

    fn version(&self) -> u32 {
        // 2 (M15 15.2b): `uvs` defaults to `generate_if_missing`; UV generation and import notes.
        // 3 (M21 21.12): materials' cull and depth state.
        // 4 (M21 21.89): meshes carry levels of detail (`MeshData.lods`; the `lods` setting).
        4
    }
    fn output_types(&self) -> Vec<&'static concordia_assets::TypeInfo> {
        concordia_import_model::model_output_types()
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["obj"]
    }

    fn default_settings(&self) -> serde_json::Value {
        let mut settings = ModelSettings::defaults();
        settings["uvs"] = UVS_DEFAULT.into();
        settings
    }

    /// The `mtllib` files beside it.
    fn companions(&self, path: &Path, bytes: &[u8]) -> Vec<String> {
        beside(path, parse::libraries(bytes))
    }

    /// The textures beside it that a material library names (read, like the import, relative to
    /// the OBJ's folder); every companion is a library.
    fn nested_companions(
        &self,
        path: &Path,
        _library: &str,
        load: &dyn Fn() -> Option<Vec<u8>>,
    ) -> Vec<String> {
        let textures = load()
            .map(|bytes| material::texture_names(&parse::mtl_materials(&bytes)))
            .unwrap_or_default();
        beside(path, textures)
    }

    fn import(&self, input: ImportInput<'_>) -> Result<ImportOutput, AssetError> {
        let fail = |reason: String| AssetError::Import {
            path: input.path.to_path_buf(),
            reason: format!("OBJ: {reason}"),
        };
        let settings =
            ModelSettings::from_json(&with_obj_defaults(input.settings)).map_err(&fail)?;
        settings.check_clips([]).map_err(&fail)?;
        let parsed = parse::parse(input.bytes, input.read_relative).map_err(&fail)?;
        let meshes = group::group(&parsed.models);
        if meshes.is_empty() {
            return Err(fail("the file has no faces".into()));
        }
        let stem = stem(input.path);
        let mesh_names = group::mesh_names(&meshes, stem);
        let material_names = unique_names(parsed.materials.iter().map(|m| Some(m.name.as_str())));
        let (materials, files) = material::values(&parsed.materials);
        let stems: Vec<Option<String>> = files.iter().map(TextureFile::stem).collect();
        let texture_names = unique_names(stems.iter().map(Option::as_deref));
        let mut output = ImportOutput::default();
        let images = import_textures(
            &files,
            &materials,
            &texture_names,
            input.read_relative,
            &mut output,
        )
        .map_err(&fail)?;
        import_materials(
            &materials,
            &images,
            &material_names,
            settings.emission_scale(),
            input.sub_ids,
            &mut output,
        )?;
        prefab::prefab(
            &meshes,
            &mesh_names,
            &material_names,
            stem,
            input.sub_ids,
            &mut output,
        )?;
        let meshlets = MeshletContext {
            mode: settings.meshlets,
            lods: settings.lods,
            jobs: input.jobs,
            cache: input.derived,
        };
        let uvs = UvContext {
            settings: settings.uv_settings(),
            jobs: input.jobs,
            cache: input.derived,
        };
        mesh::meshes(
            &parsed.models,
            &meshes,
            &mesh_names,
            (&uvs, &meshlets),
            &mut output,
        )
        .map_err(&fail)?;
        for sub in output.artifacts.keys().filter(|k| !k.is_empty()) {
            input.sub_ids.id(sub);
        }
        Ok(output)
    }
}

/// The file's stem, which names the prefab and faces outside any object or group.
fn stem(path: &Path) -> &str {
    path.file_stem().and_then(|s| s.to_str()).unwrap_or("obj")
}

/// The `names` the OBJ at `path` can read beside it: absolute paths and ones climbing out of the
/// folder they're resolved in are left out (the import warns about them and goes on).
fn beside(path: &Path, names: Vec<String>) -> Vec<String> {
    names
        .into_iter()
        .filter(|n| !is_drive_path(n) && companion_path(path, n).is_ok())
        .collect()
}

/// A Windows path with a drive letter (`C:/...`), which exporters often write into `.mtl` files.
fn is_drive_path(name: &str) -> bool {
    let bytes = name.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// `settings` with the OBJ default for a missing or null `uvs` (sidecars written by version 1
/// lack it).
fn with_obj_defaults(settings: &serde_json::Value) -> serde_json::Value {
    let mut settings = settings.clone();
    if let Some(map) = settings.as_object_mut()
        && map.get("uvs").is_none_or(serde_json::Value::is_null)
    {
        map.insert("uvs".into(), UVS_DEFAULT.into());
    }
    settings
}
