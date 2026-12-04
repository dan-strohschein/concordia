//! A model's `.import` `[params]` as model settings: `nodes/root_scale` is baked under the
//! model's root, `meshes/generate_lods` becomes the asset's LOD setting, and other changes from
//! Godot's defaults are reported.

use std::path::Path;

use concordia_interchange::{ReportCategory, ReportEntry, Severity, SourceRef};

use super::scene::entry;
use super::value::number;
use crate::import_file::ImportFile;
use crate::res_path::ResPath;
use crate::text::{GodotVariant, parse_variant};

/// Godot 4.7's scene-import defaults (a fresh `.glb.import`).
const DEFAULTS: &[(&str, &str)] = &[
    ("nodes/root_type", "\"\""),
    ("nodes/root_name", "\"\""),
    ("nodes/root_script", "null"),
    ("mesh_library/use_node_names_as_mesh_names", "false"),
    ("array_mesh/deduplicate_surfaces", "true"),
    ("nodes/apply_root_scale", "true"),
    ("nodes/import_as_skeleton_bones", "false"),
    ("nodes/use_name_suffixes", "true"),
    ("nodes/use_node_type_suffixes", "true"),
    ("meshes/ensure_tangents", "true"),
    ("meshes/create_shadow_meshes", "true"),
    ("meshes/light_baking", "1"),
    ("meshes/lightmap_texel_size", "0.2"),
    ("meshes/force_disable_compression", "false"),
    ("skins/use_named_skins", "true"),
    ("animation/import", "true"),
    ("animation/fps", "30"),
    ("animation/trimming", "false"),
    ("animation/remove_immutable_tracks", "true"),
    ("animation/import_rest_as_RESET", "false"),
    ("import_script/path", "\"\""),
    ("materials/extract", "0"),
    ("materials/extract_format", "0"),
    ("materials/extract_path", "\"\""),
    ("gltf/naming_version", "2"),
    ("gltf/embedded_image_handling", "1"),
    ("gltf/texture_map_mode", "1"),
];

/// What a model's import settings change.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ModelSettings {
    /// `nodes/root_scale`.
    pub root_scale: f64,
    /// `meshes/generate_lods`, when written.
    pub generate_lods: Option<bool>,
}

impl Default for ModelSettings {
    fn default() -> Self {
        Self {
            root_scale: 1.0,
            generate_lods: None,
        }
    }
}

/// The settings in `model`'s `.import` file (defaults if it has none).
pub(crate) fn model_settings(
    root: &Path,
    model: &ResPath,
    entries: &mut Vec<ReportEntry>,
) -> ModelSettings {
    let import = format!("{model}.import");
    let fs = root.join(format!("{}.import", model.relative()));
    let Ok(text) = std::fs::read_to_string(&fs) else {
        return ModelSettings::default();
    };
    let mut report = |severity, property: &str, message: String| {
        entries.push(entry(
            severity,
            ReportCategory::Asset,
            SourceRef {
                file: format!("godot:{import}"),
                object: import.clone(),
                property_path: property.to_owned(),
            },
            "import_params",
            message,
        ));
    };
    let file = match ImportFile::parse(&text) {
        Ok(f) => f,
        Err(e) => {
            report(
                Severity::Dropped,
                "",
                format!("{e}; the model imports with defaults"),
            );
            return ModelSettings::default();
        }
    };
    let mut out = ModelSettings::default();
    for p in &file.params {
        match (p.key.as_str(), &p.value) {
            ("nodes/root_scale", v) => match number(v).filter(|s| *s > 0.0) {
                Some(s) => out.root_scale = s,
                None => report(
                    Severity::Dropped,
                    &p.key,
                    "root_scale is not a positive number".into(),
                ),
            },
            ("meshes/generate_lods", GodotVariant::Bool(b)) => out.generate_lods = Some(*b),
            ("_subresources", GodotVariant::Dictionary(d)) if d.is_empty() => {}
            ("_subresources", _) => report(
                Severity::NeedsAgent,
                &p.key,
                "per-node, mesh, material or animation import overrides are set; review them \
                 against the imported model"
                    .into(),
            ),
            (key, value) if is_default(key, value) => {}
            (key, _) => report(
                Severity::Approximated,
                key,
                format!("{key} differs from Godot's default; the model imports with the engine's"),
            ),
        }
    }
    out
}

fn is_default(key: &str, value: &GodotVariant) -> bool {
    DEFAULTS
        .iter()
        .find(|(k, _)| *k == key)
        .and_then(|(_, text)| parse_variant(text).ok())
        .is_some_and(|d| d == *value || number(&d).zip(number(value)).is_some_and(|(a, b)| a == b))
}
