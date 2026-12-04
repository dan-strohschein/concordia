//! Blueprint scripts in the `translate.*` methods (M5 5.12): a script ending in `.json` is a
//! Blueprint dump in an Unreal bundle; its skeleton is a `.graph.ron` per graph.

use concordia_api::{ApiError, ApiErrorKind, Engine};
use concordia_graph::{GraphKind, write_graph};

use super::files::{folder, invalid};
use super::inspect::{ScaffoldFile, TranslateScaffoldResult};
use crate::blueprint::BlueprintDump;
use crate::maps::{K2Entry, K2Map};
use crate::scaffold::blueprint_skeletons;

/// Whether `script` names a Blueprint dump (`blueprints/BP_Door.json`).
pub(super) fn is_blueprint(script: &str) -> bool {
    script.ends_with(".json")
}

/// The dump `script` in the bundle folder `source`.
pub(super) fn load(engine: &Engine, source: &str, script: &str) -> Result<BlueprintDump, ApiError> {
    let root = folder(engine, source)?;
    let rel = std::path::Path::new(script);
    if rel.is_absolute() || rel.components().any(|c| c.as_os_str() == "..") {
        return Err(invalid(format!("{script}: give a path inside the bundle")).at("/script"));
    }
    let text = std::fs::read_to_string(root.join(rel))
        .map_err(|e| invalid(format!("{script}: {e}")).at("/script"))?;
    BlueprintDump::from_json(&stem(script), &text).map_err(|e| invalid(e).at("/script"))
}

/// The built-in K2 map.
pub(super) fn k2_map() -> Result<K2Map, ApiError> {
    K2Map::builtin().map_err(|e| ApiError::new(ApiErrorKind::Internal, e.to_string()))
}

/// The entry for `key`, or an error naming entries like it.
pub(super) fn k2_entry(map: &K2Map, key: &str) -> Result<K2Entry, ApiError> {
    if let Some(e) = map.entry(key) {
        return Ok(e.clone());
    }
    let (class, member) = key.split_once("::").unwrap_or(("", key));
    let near: Vec<&str> = map
        .entries
        .iter()
        .map(|e| e.source.as_str())
        .filter(|s| {
            let (c, m) = s.split_once("::").unwrap_or(("", s));
            !member.is_empty()
                && (c == class || class.is_empty())
                && (m.contains(member) || member.contains(m))
        })
        .collect();
    Err(invalid(format!(
        "no K2 map entry for {key}; similar: {near:?} (unlisted nodes become placeholders)"
    ))
    .at("/k2"))
}

/// The skeleton files of `dump`, and what is left to translate or review.
pub(super) fn skeleton_files(dump: &BlueprintDump) -> Result<TranslateScaffoldResult, ApiError> {
    let skeletons = blueprint_skeletons(dump, &k2_map()?).map_err(invalid)?;
    let mut files = Vec::new();
    let (mut placeholders, mut review) = (Vec::new(), Vec::new());
    let mut first_event = true;
    let bp = file_part("Blueprint", &dump.name)?;
    for s in skeletons {
        let name = file_part("graph", &s.name)?;
        let main = s.graph.kind == GraphKind::Event && std::mem::take(&mut first_event);
        let path = match main {
            true => format!("graphs/{bp}.graph.ron"),
            false => format!("graphs/{bp}_{name}.graph.ron"),
        };
        let text = write_graph(&s.graph).map_err(invalid)?;
        files.push(ScaffoldFile { path, text });
        placeholders.extend(s.placeholders);
        review.extend(s.review);
    }
    Ok(TranslateScaffoldResult {
        files,
        placeholders,
        review,
    })
}

/// `name` if it can be part of a file name: not empty, no `/`, `\`, `..` or control characters.
fn file_part<'n>(what: &str, name: &'n str) -> Result<&'n str, ApiError> {
    let bad = name.trim().is_empty()
        || name.contains(['/', '\\'])
        || name.contains("..")
        || name.chars().any(char::is_control);
    match bad {
        true => Err(invalid(format!(
            "{what} name {name:?} can't be part of a file name (no `/`, `\\`, `..` or control \
             characters): rename it in Unreal and export again"
        ))
        .at("/script")),
        false => Ok(name),
    }
}

/// `blueprints/BP_Door.json` → `BP_Door`.
fn stem(path: &str) -> String {
    std::path::Path::new(path)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}
