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
mod parse;
mod prefab;

use concordia_assets::{AssetError, ImportInput, ImportOutput, Importer};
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
        3
    }

    fn extensions(&self) -> &'static [&'static str] {
        &["obj"]
    }

    fn default_settings(&self) -> serde_json::Value {
        let mut settings = ModelSettings::defaults();
        settings["uvs"] = UVS_DEFAULT.into();
        settings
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
        let stem = input
            .path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("obj");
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
