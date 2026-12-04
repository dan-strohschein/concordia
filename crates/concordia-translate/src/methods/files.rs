//! Project files the methods read and write, and shared lookups.

use std::path::{Path, PathBuf};

use concordia_api::{ApiError, ApiErrorKind, Engine};

use crate::maps::Maps;
use crate::oracle::Baseline;
use crate::unit::TranslationUnit;

/// The units folder.
pub(super) const UNITS: &str = concordia_interchange::units::UNITS_DIR;
/// The baseline file.
pub(super) const BASELINE: &str = "port/oracle/baseline.ron";
/// Where the harness writes results (`CONCORDIA_ORACLE_RESULTS` points here).
pub(super) const RESULTS: &str = "port/oracle/results";

/// An invalid-params error.
pub(super) fn invalid(e: impl std::fmt::Display) -> ApiError {
    ApiError::new(ApiErrorKind::InvalidParams, e.to_string())
}

/// The built-in maps.
pub(super) fn maps() -> Result<Maps, ApiError> {
    Maps::builtin().map_err(|e| ApiError::new(ApiErrorKind::Internal, e.to_string()))
}

/// A folder outside or inside the project: absolute, or project-relative.
pub(super) fn folder(engine: &Engine, path: &str) -> Result<PathBuf, ApiError> {
    let p = Path::new(path);
    let full = match p.is_absolute() {
        true => p.to_path_buf(),
        false => engine.project().join(p),
    };
    match full.is_dir() {
        true => Ok(full),
        false => Err(invalid(format!("{path}: no such folder")).at("/source")),
    }
}

/// A project-relative file's text (absolute paths too), checked against `..`.
pub(super) fn read(engine: &Engine, path: &str, at: &str) -> Result<String, ApiError> {
    let p = Path::new(path);
    let full = if p.is_absolute() {
        p.to_path_buf()
    } else {
        concordia_command::check_document_path(path).map_err(|e| invalid(e).at(at))?;
        engine.project().join(p)
    };
    std::fs::read_to_string(&full).map_err(|e| invalid(format!("{path}: {e}")).at(at))
}

/// The unit file path for `id`.
pub(super) fn unit_path(id: &str) -> Result<String, ApiError> {
    concordia_interchange::unit_path(id).map_err(|e| invalid(e).at("/unit"))
}

/// Reads unit `id`.
pub(super) fn read_unit(engine: &Engine, id: &str) -> Result<TranslationUnit, ApiError> {
    let path = unit_path(id)?;
    let text = engine.read_text(&path, ".unit.ron")?.ok_or_else(|| {
        invalid(format!("no unit {id} ({path}); import the project first")).at("/unit")
    })?;
    TranslationUnit::read(&text).map_err(|e| invalid(format!("{path}: {e}")))
}

/// Every unit in the project, by id.
pub(super) fn all_units(engine: &Engine) -> Result<Vec<TranslationUnit>, ApiError> {
    let dir = engine.project().join(UNITS);
    let mut out = Vec::new();
    if !dir.is_dir() {
        return Ok(out);
    }
    for entry in ignore::WalkBuilder::new(&dir)
        .standard_filters(false)
        .build()
    {
        let entry = entry.map_err(invalid)?;
        let path = entry.path();
        if path.to_string_lossy().ends_with(".unit.ron") {
            let text = std::fs::read_to_string(path)
                .map_err(|e| invalid(format!("{}: {e}", path.display())))?;
            out.push(
                TranslationUnit::read(&text)
                    .map_err(|e| invalid(format!("{}: {e}", path.display())))?,
            );
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(out)
}

/// The baseline, if one was written.
pub(super) fn baseline(engine: &Engine) -> Result<Option<Baseline>, ApiError> {
    engine
        .read_text(BASELINE, ".ron")?
        .map(|t| Baseline::from_ron(&t).map_err(|e| invalid(format!("{BASELINE}: {e}"))))
        .transpose()
}

/// `scripts/x.gd` or `res://scripts/x.gd` → `res://scripts/x.gd`.
pub(super) fn res_path(script: &str) -> String {
    match script.starts_with("res://") {
        true => script.to_owned(),
        false => format!("res://{script}"),
    }
}

/// Writes project files (path, text) as one undoable edit by `ctx`'s actor; unchanged files are
/// skipped. Returns how many changed.
pub(super) fn write_files(
    engine: &mut Engine,
    ctx: &concordia_api::CallCtx,
    label: &str,
    files: &[(String, String)],
) -> Result<u32, ApiError> {
    let mut ops = Vec::new();
    for (path, text) in files {
        let before = engine.read_text(path, ".ron")?;
        if before.as_deref() != Some(text.as_str()) {
            ops.push(concordia_command::EditOp::Document {
                path: path.clone(),
                before,
                after: Some(text.clone()),
            });
        }
    }
    let changed = u32::try_from(ops.len()).unwrap_or(u32::MAX);
    if !ops.is_empty() {
        engine.commit_edits(ctx, label, ops)?;
    }
    Ok(changed)
}
