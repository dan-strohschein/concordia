//! A model's `_subresources` mesh, material and node overrides (the import dock's Advanced
//! Import Settings), each key sorted by what it does to the engine's import (M21 21.72).

use std::path::Path;

use crate::res_path::ResPath;
use crate::text::GodotVariant;
use crate::uid::{Uid, UidIndex};

/// Godot's default `lods/normal_split_angle` (degrees).
const SPLIT_ANGLE: f64 = 25.0;
/// Godot's default `lods/normal_merge_angle` (degrees).
const MERGE_ANGLE: f64 = 60.0;
/// The extensions of mesh resources the import reads (text `.tres`, binary `.res`, M21 21.54).
const READ_MESHES: &[&str] = &["res", "tres"];

/// What an override key does to the engine's import.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// The import already does what it asks, or it changes nothing for the engine.
    Followed,
    /// Close: it tunes something the engine does its own way.
    Approximated,
    /// It changes the imported result and the import doesn't follow it.
    Unfollowed,
}

/// The model-wide settings and project the overrides are judged against.
pub(crate) struct ModelContext<'a> {
    /// The project root.
    pub root: &'a Path,
    /// The project's uids.
    pub uids: &'a UidIndex,
    /// `meshes/generate_lods` (Godot generates LODs by default).
    pub generate_lods: bool,
    /// `meshes/light_baking` is Static Lightmaps (lightmap UVs are generated).
    pub generate_uv1: bool,
}

/// The override keys, as `<kind>/<item>: <key>`, by verdict.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Sorted {
    /// [`Verdict::Followed`] keys.
    pub followed: Vec<String>,
    /// [`Verdict::Approximated`] keys.
    pub approximated: Vec<String>,
    /// [`Verdict::Unfollowed`] keys.
    pub unfollowed: Vec<String>,
}

impl Sorted {
    /// Files each key of `settings` (item `name` of `kind`) under `judge`'s verdict.
    pub fn add(
        &mut self,
        kind: &str,
        name: &str,
        settings: &GodotVariant,
        judge: impl Fn(&str, &GodotVariant) -> Verdict,
    ) {
        let Some(keys) = settings.as_dictionary() else {
            self.unfollowed.push(format!("{kind}/{name}"));
            return;
        };
        for (key, value) in keys {
            let key = key.as_str().unwrap_or_default();
            let at = format!("{kind}/{name}: {key}");
            match judge(key, value) {
                Verdict::Followed => self.followed.push(at),
                Verdict::Approximated => self.approximated.push(at),
                Verdict::Unfollowed => self.unfollowed.push(at),
            }
        }
    }
}

/// A mesh override key: `generate/*` set to the file's own setting (0, "Default", included),
/// shadow meshes (a draw-time saving the engine doesn't make), LOD angles at Godot's defaults or
/// with no LODs generated, and `save_to_file/*` when the saved mesh is a file the import reads.
pub(crate) fn mesh_key(
    key: &str,
    value: &GodotVariant,
    mesh: &GodotVariant,
    ctx: &ModelContext<'_>,
) -> Verdict {
    match key {
        "generate/shadow_meshes" => Verdict::Followed,
        "generate/lods" => verdict(tri_state(value).is_none_or(|on| on == ctx.generate_lods)),
        "generate/lightmap_uv" => verdict(tri_state(value).is_none_or(|on| on == ctx.generate_uv1)),
        "lods/normal_split_angle" | "lods/normal_merge_angle" => {
            let default = match key {
                "lods/normal_split_angle" => SPLIT_ANGLE,
                _ => MERGE_ANGLE,
            };
            let lods = mesh
                .get("generate/lods")
                .and_then(tri_state)
                .unwrap_or(ctx.generate_lods);
            match !lods || value.as_float() == Some(default) {
                true => Verdict::Followed,
                false => Verdict::Approximated,
            }
        }
        k if k.starts_with("save_to_file/") => verdict(saved(mesh, ctx)),
        _ => Verdict::Unfollowed,
    }
}

/// A material override key that isn't an external material: `use_external/*` turned off.
pub(crate) fn material_key(key: &str, material: &GodotVariant) -> Verdict {
    let external = material.get("use_external/enabled") == Some(&GodotVariant::Bool(true));
    match key.starts_with("use_external/") && !external {
        true => Verdict::Followed,
        false => Verdict::Unfollowed,
    }
}

/// A node override key: `import/skip_import` off, and each generator (`generate/physics`,
/// `generate/navmesh`, `generate/occluder`) off with the settings that only it reads.
pub(crate) fn node_key(key: &str, value: &GodotVariant, node: &GodotVariant) -> Verdict {
    let off = |v: Option<&GodotVariant>| {
        v.is_none_or(|v| v.as_bool() == Some(false) || v.as_int() == Some(0))
    };
    let generator = match key.split_once('/').map(|(group, _)| group) {
        _ if key == "import/skip_import" => return verdict(off(Some(value))),
        Some("generate") => key,
        Some("physics" | "collision" | "decomposition" | "primitive") => "generate/physics",
        Some("navmesh") => "generate/navmesh",
        Some("occluder") => "generate/occluder",
        _ => return Verdict::Unfollowed,
    };
    verdict(off(node.get(generator)))
}

fn verdict(followed: bool) -> Verdict {
    match followed {
        true => Verdict::Followed,
        false => Verdict::Unfollowed,
    }
}

/// A `generate/*` value: 0 follows the file (`None`), 1 is on, 2 off.
fn tri_state(value: &GodotVariant) -> Option<bool> {
    match value.as_int() {
        Some(1) => Some(true),
        Some(2) => Some(false),
        _ => None,
    }
}

/// Whether the mesh isn't saved to a file, or is saved to one the import reads: its
/// `save_to_file/path` (a `uid://` or `res://` path) or `save_to_file/fallback_path` names an
/// existing `.res` or `.tres`.
fn saved(mesh: &GodotVariant, ctx: &ModelContext<'_>) -> bool {
    if mesh.get("save_to_file/enabled") != Some(&GodotVariant::Bool(true)) {
        return true;
    }
    ["save_to_file/path", "save_to_file/fallback_path"]
        .iter()
        .filter_map(|k| mesh.get(k)?.as_str())
        .filter_map(|p| resolve_saved(p, ctx.uids))
        .any(|p| readable(&p, ctx.root))
}

/// A `uid://` (through the project's uids) or `res://` path as the file it names.
pub(crate) fn resolve_saved(path: &str, uids: &UidIndex) -> Option<ResPath> {
    match path.starts_with("uid://") {
        true => uids.get(&Uid::parse(path).ok()??).cloned(),
        false => ResPath::new(path).ok(),
    }
}

/// Whether `path` is a mesh resource the import reads and exists under `root`.
fn readable(path: &ResPath, root: &Path) -> bool {
    let ext = path.relative().rsplit_once('.').map(|(_, e)| e);
    ext.is_some_and(|e| READ_MESHES.contains(&e)) && path.to_fs(root).is_file()
}
