//! A model's `.import` `[params]` as model settings: `nodes/root_scale` is baked under the
//! model's root, `meshes/generate_lods` becomes the asset's LOD setting, Static Lightmaps
//! (`meshes/light_baking = 2`) becomes `uv1: generate`, each animation's loop mode loops its
//! clip (M21 21.25), each external material (`use_external`) replaces its glTF material on the
//! surfaces drawing it (M21 21.64), `animation/fps` is measured against the model's keys
//! (M21 21.90), and other changes from Godot's defaults are reported.

use std::collections::BTreeMap;
use std::path::Path;

use concordia_import_model::ModelOutline;
use concordia_interchange::{ReportCategory, ReportEntry, Severity, SourceRef};

use super::import_overrides::{
    ModelContext, Sorted, material_key, mesh_key, node_key, resolve_saved,
};
use super::scene::entry;
use super::value::number;
use crate::document::ResourceDocument;
use crate::import_file::ImportFile;
use crate::res_path::ResPath;
use crate::text::{GodotVariant, parse_variant};
use crate::uid::UidIndex;

/// Godot 4.7's scene-import defaults (a fresh `.glb.import`); a key listed twice takes either
/// value (`root_type` "Node3D" is the type the empty default makes).
const SCENE_DEFAULTS: &[(&str, &str)] = &[
    ("nodes/root_type", "\"\""),
    ("nodes/root_type", "\"Node3D\""),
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

/// The scene importer's defaults an `.fbx` adds or changes (Godot's `ResourceImporterScene` docs:
/// FBX trims animations by default; untrimmed is what the engine does, so it is quiet too).
const FBX_DEFAULTS: &[(&str, &str)] = &[
    ("fbx/importer", "0"),
    ("fbx/allow_geometry_helper_nodes", "false"),
    ("fbx/embedded_image_handling", "1"),
    ("fbx/naming_version", "2"),
    ("animation/trimming", "true"),
    ("animation/trimming", "false"),
];

/// Godot's `ResourceImporterOBJ` defaults (a fresh `.obj.import`).
const OBJ_DEFAULTS: &[(&str, &str)] = &[
    ("generate_tangents", "true"),
    ("generate_lods", "true"),
    ("generate_shadow_mesh", "true"),
    ("generate_lightmap_uv2", "false"),
    ("generate_lightmap_uv2_texel_size", "0.2"),
    ("scale_mesh", "Vector3(1, 1, 1)"),
    ("offset_mesh", "Vector3(0, 0, 0)"),
    ("optimize_mesh", "true"),
    ("force_disable_mesh_compression", "false"),
];

/// How the engine names a model's nodes, whatever naming version Godot uses.
const NAMING: &str = "the engine names the model's nodes from the file; a scene override that \
                      names a node the model doesn't have is reported where the scene sets it";

/// Settings whose other values change nothing the engine imports, each with why (Info).
const NO_EFFECT: &[(&str, &str)] = &[
    (
        "fbx/importer",
        "the engine reads FBX with its own reader, whichever importer Godot uses",
    ),
    ("gltf/naming_version", NAMING),
    ("fbx/naming_version", NAMING),
];

/// `meshes/light_baking`'s Static Lightmaps: Godot generates UV2 for lightmaps at import.
const STATIC_LIGHTMAPS: f64 = 2.0;
/// `meshes/light_baking`'s Static, Godot's default.
const STATIC: f64 = 1.0;
/// `meshes/light_baking`'s Disabled.
const DISABLED: f64 = 0.0;

/// What a model's import settings change.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ModelSettings {
    /// `nodes/root_scale`.
    pub root_scale: f64,
    /// `meshes/generate_lods`, when written.
    pub generate_lods: Option<bool>,
    /// `meshes/light_baking` is Static Lightmaps: generate `uv1`.
    pub generate_uv1: bool,
    /// Each animation's written `settings/loop_mode` other than none, by clip name (M21 21.25).
    pub loop_modes: BTreeMap<String, i64>,
    /// Each glTF material an external `.tres` replaces (`use_external/path`), by its name in the
    /// model (M21 21.64; Unreal's material slot remapping on import).
    pub external_materials: BTreeMap<String, ResPath>,
    /// `animation/fps`: the rate Godot bakes the clips at, and the engine's sample rate for them
    /// (M21 21.90, 21.102).
    pub bake_fps: f64,
    /// `animation/fps` was written other than Godot's default.
    pub bake_fps_set: bool,
    /// The model has clips (so its asset gets the bake rate).
    pub animated: bool,
}

/// Godot's default `animation/fps`.
const GODOT_FPS: f64 = 30.0;

impl Default for ModelSettings {
    fn default() -> Self {
        Self {
            root_scale: 1.0,
            generate_lods: None,
            generate_uv1: false,
            loop_modes: BTreeMap::new(),
            external_materials: BTreeMap::new(),
            bake_fps: GODOT_FPS,
            bake_fps_set: false,
            animated: false,
        }
    }
}

/// The settings in `model`'s `.import` file (defaults if it has none); `uids` resolve the files
/// its overrides save meshes to.
pub(crate) fn model_settings(
    root: &Path,
    uids: &UidIndex,
    model: &ResPath,
    entries: &mut Vec<ReportEntry>,
) -> ModelSettings {
    let import = format!("{model}.import");
    let fs = root.join(format!("{}.import", model.relative()));
    let Ok(text) = std::fs::read_to_string(&fs) else {
        return ModelSettings::default();
    };
    let mut report = |severity, property: &str, message: String| {
        entries.push(import_entry(&import, severity, property, message));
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
    let defaults = defaults_for(model);
    let mut out = ModelSettings::default();
    let mut texel_size_set = false;
    let mut overrides = None;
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
            (key @ "animation/fps", v) if !is_default(defaults, key, v) => {
                match number(v).filter(|f| f.is_finite() && *f > 0.0) {
                    Some(fps) if concordia_import_model::check_sample_rate(fps).is_ok() => {
                        out.bake_fps = fps;
                        out.bake_fps_set = true;
                    }
                    _ => report(
                        Severity::Dropped,
                        key,
                        format!(
                            "animation/fps is not a rate from 0 to 1000; the clips bake at Godot's \
                             default {GODOT_FPS}"
                        ),
                    ),
                }
            }
            ("meshes/light_baking", v) => out.generate_uv1 = light_baking(v, &mut report),
            (key @ "meshes/lightmap_texel_size", v) => {
                texel_size_set = !is_default(defaults, key, v);
            }
            ("_subresources", GodotVariant::Dictionary(d)) => overrides = Some(d),
            ("_subresources", _) => report(
                Severity::NeedsAgent,
                &p.key,
                "per-node, mesh, material or animation import overrides are set; review them \
                 against the imported model"
                    .into(),
            ),
            (key, value) if is_default(defaults, key, value) => {}
            (key, _) if no_effect(key).is_some() => {
                let why = no_effect(key).unwrap_or_default();
                report(
                    Severity::Info,
                    key,
                    format!("{key} isn't Godot's default; {why}"),
                );
            }
            (key, _) => report(
                Severity::Approximated,
                key,
                format!("{key} differs from Godot's default; the model imports with the engine's"),
            ),
        }
    }
    if let Some(kinds) = overrides {
        let ctx = ModelContext {
            root,
            uids,
            generate_lods: out.generate_lods.unwrap_or(true),
            generate_uv1: out.generate_uv1,
        };
        subresources(kinds, &ctx, &mut out, &mut report);
    }
    if texel_size_set {
        let (severity, message) = texel_size(out.generate_uv1);
        report(severity, "meshes/lightmap_texel_size", message.into());
    }
    out
}

/// An entry about `property` of `import` (a model's `.import` file).
fn import_entry(import: &str, severity: Severity, property: &str, message: String) -> ReportEntry {
    entry(
        severity,
        ReportCategory::Asset,
        SourceRef {
            file: format!("godot:{import}"),
            object: import.to_owned(),
            property_path: property.to_owned(),
        },
        "import_params",
        message,
    )
}

/// Reports the bake of `model`'s clips at its `animation/fps`, which the engine makes as Godot
/// does (M21 21.90, 21.102; measured on the model's keys in `outline`): for a model with clips,
/// or a written rate.
pub(crate) fn report_bake_fps(
    model: &ResPath,
    outline: &ModelOutline,
    settings: &ModelSettings,
    entries: &mut Vec<ReportEntry>,
) {
    if settings.bake_fps_set || settings.animated {
        let (severity, message) = super::bake_fps::report(outline, settings.bake_fps);
        entries.push(import_entry(
            &format!("{model}.import"),
            severity,
            "animation/fps",
            message,
        ));
    }
}

/// Reports each of `model`'s external materials whose glTF material (`unmatched`) no surface draws.
pub(crate) fn report_unmatched_materials(
    model: &ResPath,
    unmatched: &[&str],
    entries: &mut Vec<ReportEntry>,
) {
    let import = format!("{model}.import");
    entries.extend(unmatched.iter().map(|name| {
        import_entry(
            &import,
            Severity::Dropped,
            &format!("_subresources/materials/{name}"),
            format!("the model has no material {name:?}; its external material replaces nothing"),
        )
    }));
}

/// `_subresources` (the import dock's per-item overrides): each animation's loop mode goes to
/// `loop_modes`, its other overrides are reported by name, slices with theirs (the engine imports
/// the file's clips whole); external materials go to `external_materials`; every other mesh,
/// material and node key is sorted (M21 21.72): those followed or changing nothing are one
/// `Info` entry, approximated ones one `Approximated`, the rest one `NeedsAgent` naming them.
fn subresources(
    kinds: &[(GodotVariant, GodotVariant)],
    ctx: &ModelContext<'_>,
    out: &mut ModelSettings,
    report: &mut impl FnMut(Severity, &str, String),
) {
    let mut sorted = Sorted::default();
    for (kind, items) in kinds {
        let kind = kind.as_str().unwrap_or_default();
        let Some(items) = items.as_dictionary() else {
            sorted.unfollowed.push(kind.to_owned());
            continue;
        };
        for (name, settings) in items {
            let name = name.as_str().unwrap_or_default();
            match kind {
                "animations" => {
                    if let Some(mode) = loop_mode(settings) {
                        out.loop_modes.insert(name.to_owned(), mode);
                    }
                    animation_overrides(name, settings, ctx, report);
                }
                "materials" => match external_material(name, settings, report) {
                    Some(path) => {
                        out.external_materials.insert(name.to_owned(), path);
                    }
                    None => sorted.add(kind, name, settings, |k, _| material_key(k, settings)),
                },
                "meshes" => sorted.add(kind, name, settings, |k, v| mesh_key(k, v, settings, ctx)),
                "nodes" => sorted.add(kind, name, settings, |k, v| node_key(k, v, settings)),
                _ => sorted.unfollowed.push(format!("{kind}/{name}")),
            }
        }
    }
    report_sorted(&sorted, report);
}

/// The sorted override keys as up to three entries at `_subresources`.
fn report_sorted(sorted: &Sorted, report: &mut impl FnMut(Severity, &str, String)) {
    let groups = [
        (
            Severity::Info,
            &sorted.followed,
            "the import follows these per-item import overrides, or they change nothing for \
             the engine",
        ),
        (
            Severity::Approximated,
            &sorted.approximated,
            "these LOD normal angles tune Godot's LOD generation; the engine generates LODs its \
             own way",
        ),
        (
            Severity::NeedsAgent,
            &sorted.unfollowed,
            "these per-node, mesh or material import overrides change the imported model and \
             the import doesn't follow them; review them against the imported model",
        ),
    ];
    for (severity, keys, why) in groups {
        if !keys.is_empty() {
            report(
                severity,
                "_subresources",
                format!("{why}: {}", keys.join(", ")),
            );
        }
    }
}

/// The `.tres` that replaces glTF material `name` (`use_external/enabled` with a
/// `use_external/path`); `None` when it isn't external, a bad path reported.
fn external_material(
    name: &str,
    settings: &GodotVariant,
    report: &mut impl FnMut(Severity, &str, String),
) -> Option<ResPath> {
    let enabled = settings.get("use_external/enabled")?.as_bool()?;
    let path = settings.get("use_external/path")?.as_str()?;
    if !enabled {
        return None;
    }
    match ResPath::new(path) {
        Ok(p) => Some(p),
        Err(e) => {
            report(
                Severity::Dropped,
                &format!("_subresources/materials/{name}"),
                format!(
                    "use_external/path {path:?} is not a res:// path ({e}); the model's own material stays"
                ),
            );
            None
        }
    }
}

/// An animation's `settings/loop_mode` other than none (Godot writes the key for every
/// overridden animation, so none leaves the clip's own loop by name).
fn loop_mode(settings: &GodotVariant) -> Option<i64> {
    let mode = settings.get("settings/loop_mode")?.as_int()?;
    (mode != 0).then_some(mode)
}

/// One animation's import overrides that change what plays and the engine can't follow (Godot
/// writes every key, so defaults are quiet): slices (`slices/amount`, `slice_<i>/name`) make clips
/// the engine doesn't have, and custom tracks kept in its saved copy
/// (`save_to_file/keep_custom_tracks`) aren't in the model. Loop modes map (`loop_mode`).
fn animation_overrides(
    name: &str,
    settings: &GodotVariant,
    ctx: &ModelContext<'_>,
    report: &mut impl FnMut(Severity, &str, String),
) {
    let property = format!("_subresources/animations/{name}");
    let int = |key: &str| settings.get(key).and_then(GodotVariant::as_int);
    let set = |key: &str| settings.get(key) == Some(&GodotVariant::Bool(true));
    if let Some(n) = int("slices/amount").filter(|n| *n > 0) {
        let names: Vec<&str> = (1..=n)
            .filter_map(|i| settings.get(&format!("slice_{i}/name"))?.as_str())
            .collect();
        let message = format!(
            "animation {name:?} is split into {n} clips on import ({}); the engine imports it \
             whole under {name:?}, so nothing that names a slice finds it",
            names.join(", ")
        );
        report(Severity::NeedsAgent, &property, message);
    }
    if set("save_to_file/enabled") && set("save_to_file/keep_custom_tracks") {
        let (severity, message) = match saved_custom_tracks(settings, ctx) {
            Some(kinds) if kinds.is_empty() => (
                Severity::Info,
                format!(
                    "animation {name:?} is saved to a file on import keeping custom tracks, but \
                     the saved file has none (only the model's transform and blend-shape \
                     tracks); the engine plays the model's own clip, which is the same"
                ),
            ),
            Some(kinds) => (
                Severity::Approximated,
                format!(
                    "animation {name:?} is saved to a file on import keeping custom tracks ({}); \
                     the engine plays the model's own clip, without them",
                    kinds.join(", ")
                ),
            ),
            None => (
                Severity::Approximated,
                format!(
                    "animation {name:?} is saved to a file on import keeping custom tracks, and \
                     the saved file can't be read; the engine plays the model's own clip, \
                     without them"
                ),
            ),
        };
        report(severity, &property, message);
    }
}

/// The kinds of the custom tracks (other than `position_3d`, `rotation_3d`, `scale_3d` and
/// `blend_shape`, which the model makes) in an animation's saved file (`save_to_file/path` or
/// `fallback_path`), each once; `None` when no saved file can be read.
fn saved_custom_tracks(settings: &GodotVariant, ctx: &ModelContext<'_>) -> Option<Vec<String>> {
    let doc = ["save_to_file/path", "save_to_file/fallback_path"]
        .iter()
        .filter_map(|k| settings.get(k)?.as_str())
        .filter_map(|p| resolve_saved(p, ctx.uids))
        .find_map(|p| ResourceDocument::from_bytes(&std::fs::read(p.to_fs(ctx.root)).ok()?).ok())?;
    let mut kinds: Vec<String> = Vec::new();
    for p in &doc.resource?.properties {
        let custom = match (p.key.strip_prefix("tracks/"), p.value.as_str()) {
            (Some(rest), Some(kind)) if rest.ends_with("/type") => (!matches!(
                kind,
                "position_3d" | "rotation_3d" | "scale_3d" | "blend_shape"
            ))
            .then_some(kind),
            _ => None,
        };
        if let Some(kind) = custom.filter(|k| !kinds.iter().any(|seen| seen == k)) {
            kinds.push(kind.to_owned());
        }
    }
    Some(kinds)
}

/// Whether `meshes/light_baking` asks for lightmap UVs, reporting what isn't Godot's default.
fn light_baking(value: &GodotVariant, report: &mut impl FnMut(Severity, &str, String)) -> bool {
    let key = "meshes/light_baking";
    match number(value) {
        Some(STATIC_LIGHTMAPS) => {
            report(
                Severity::Info,
                key,
                "Static Lightmaps: the model's import settings get `uv1: generate` (lightmap UVs \
                 in UV set 1, Godot's UV2)"
                    .into(),
            );
            true
        }
        Some(STATIC) => false,
        Some(DISABLED) => {
            report(
                Severity::Dropped,
                key,
                "Disabled leaves the meshes out of Godot's baked GI; the engine has no per-mesh \
                 GI exclusion, and the model's UVs are kept"
                    .into(),
            );
            false
        }
        _ => {
            report(
                Severity::Approximated,
                key,
                format!(
                    "light_baking {} is not Disabled (0), Static (1) or Static Lightmaps (2); \
                     imported as Static, keeping the model's UVs",
                    crate::text::emit_variant(value, crate::text::Format::V4)
                ),
            );
            false
        }
    }
}

/// How a non-default `meshes/lightmap_texel_size` is reported.
fn texel_size(generate_uv1: bool) -> (Severity, &'static str) {
    match generate_uv1 {
        true => (
            Severity::Approximated,
            "lightmap_texel_size is world units per lightmap texel; the engine pads generated UVs \
             in atlas texels (`uv_resolution`), which keeps its default",
        ),
        false => (
            Severity::Dropped,
            "lightmap_texel_size only sizes Static Lightmaps, which this model doesn't use",
        ),
    }
}

/// The default tables for `model`'s importer, most specific first.
fn defaults_for(model: &ResPath) -> &'static [&'static [(&'static str, &'static str)]] {
    let ext = model
        .relative()
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase());
    match ext.as_deref() {
        Some("fbx") => &[FBX_DEFAULTS, SCENE_DEFAULTS],
        Some("obj") => &[OBJ_DEFAULTS],
        _ => &[SCENE_DEFAULTS],
    }
}

/// Why another value of `key` changes nothing for the engine, if it doesn't.
fn no_effect(key: &str) -> Option<&'static str> {
    NO_EFFECT
        .iter()
        .find(|(k, _)| *k == key)
        .map(|(_, why)| *why)
}

/// Whether `value` is `key`'s default in the first of `tables` that lists `key`.
fn is_default(tables: &[&[(&str, &str)]], key: &str, value: &GodotVariant) -> bool {
    let Some(table) = tables.iter().find(|t| t.iter().any(|(k, _)| *k == key)) else {
        return false;
    };
    table
        .iter()
        .filter(|(k, _)| *k == key)
        .filter_map(|(_, text)| parse_variant(text).ok())
        .any(|d| d == *value || number(&d).zip(number(value)).is_some_and(|(a, b)| a == b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_for(model: &str, key: &str, value: &str) -> bool {
        let model = ResPath::new(model).unwrap();
        is_default(defaults_for(&model), key, &parse_variant(value).unwrap())
    }

    /// M21 21.74: FBX and OBJ files are judged against their own importer's defaults.
    #[test]
    fn each_importer_has_its_own_defaults() {
        for (key, value) in [
            ("fbx/importer", "0"),
            ("fbx/allow_geometry_helper_nodes", "false"),
            ("fbx/embedded_image_handling", "1"),
            ("fbx/naming_version", "2"),
            ("animation/trimming", "true"),
            ("animation/trimming", "false"),
            ("nodes/root_type", "\"Node3D\""),
        ] {
            assert!(default_for("res://a.fbx", key, value), "{key}={value}");
        }
        assert!(!default_for("res://a.glb", "animation/trimming", "true"));
        assert!(!default_for("res://a.glb", "fbx/importer", "0"));
        for (key, value) in [
            ("generate_tangents", "true"),
            ("scale_mesh", "Vector3(1, 1, 1)"),
            ("offset_mesh", "Vector3(0, 0, 0)"),
            ("optimize_mesh", "true"),
            ("force_disable_mesh_compression", "false"),
        ] {
            assert!(default_for("res://a.obj", key, value), "{key}={value}");
        }
        assert!(!default_for(
            "res://a.obj",
            "scale_mesh",
            "Vector3(2, 2, 2)"
        ));
        assert_eq!(
            no_effect("fbx/importer").map(|w| w.contains("own reader")),
            Some(true)
        );
    }
}
