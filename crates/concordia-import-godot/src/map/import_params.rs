//! A model's `.import` `[params]` as model settings: `nodes/root_scale` is baked under the
//! model's root, `meshes/generate_lods` becomes the asset's LOD setting, Static Lightmaps
//! (`meshes/light_baking = 2`) becomes `uv1: generate`, each animation's loop mode loops its
//! clip (M21 21.25), each external material (`use_external`) replaces its glTF material on the
//! surfaces drawing it (M21 21.64), and other changes from Godot's defaults are reported.

use std::collections::BTreeMap;
use std::path::Path;

use concordia_interchange::{ReportCategory, ReportEntry, Severity, SourceRef};

use super::import_overrides::{ModelContext, Sorted, material_key, mesh_key, node_key};
use super::scene::entry;
use super::value::number;
use crate::import_file::ImportFile;
use crate::res_path::ResPath;
use crate::text::{GodotVariant, parse_variant};
use crate::uid::UidIndex;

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
}

impl Default for ModelSettings {
    fn default() -> Self {
        Self {
            root_scale: 1.0,
            generate_lods: None,
            generate_uv1: false,
            loop_modes: BTreeMap::new(),
            external_materials: BTreeMap::new(),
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
            ("meshes/light_baking", v) => out.generate_uv1 = light_baking(v, &mut report),
            (key @ "meshes/lightmap_texel_size", v) => texel_size_set = !is_default(key, v),
            ("_subresources", GodotVariant::Dictionary(d)) => overrides = Some(d),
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
                    animation_overrides(name, settings, report);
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
        let message = format!(
            "animation {name:?} is saved to a file on import keeping custom tracks; the engine \
             plays the model's own clip, without them"
        );
        report(Severity::Approximated, &property, message);
    }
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

fn is_default(key: &str, value: &GodotVariant) -> bool {
    DEFAULTS
        .iter()
        .find(|(k, _)| *k == key)
        .and_then(|(_, text)| parse_variant(text).ok())
        .is_some_and(|d| d == *value || number(&d).zip(number(value)).is_some_and(|(a, b)| a == b))
}
