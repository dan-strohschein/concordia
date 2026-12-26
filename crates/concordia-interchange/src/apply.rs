//! Applying a plan: every file as one transaction through `concordia-command`, by the caller's
//! actor, so `txn.undo` removes everything the import wrote.
//!
//! Sidecars must be final before the commit (the asset database rewriting one afterwards
//! would break undo), so each asset is first imported from a staging copy under
//! `.concordia/import-staging/<run>/` (one folder per run, so concurrent imports into one
//! project never share a staged file; each file lands whole by a rename): that fills the derived data cache and yields the sidecar text
//! (sub-assets included) the transaction writes. Importing the committed file is then a cache
//! hit that rewrites the same text.
//!
//! A file that can't be read or staged doesn't abort the import: it is left out with a
//! `Blocked` entry, the rest is still written in the one transaction, and `import-report.ron`
//! is always written. An asset whose committed copy then fails to import is reported the same
//! way, and the report is rewritten in a second, report-only edit.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine};
use concordia_assets::{AssetDb, Sidecar, companion_path};
use concordia_command::{Documents, EditOp, ProjectDocuments, bytes_hash};
use concordia_core::id::AssetId;

use crate::lower::manifest::set_keys;
use crate::lower::{ImportPlan, PlannedAsset, PlannedContent, PlannedFile, TomlKey};
use crate::report::{ReportCategory, ReportEntry, Severity, SourceRef};

/// Where staging copies go, under the project root.
const STAGING: &str = ".concordia/import-staging";

/// One run's staging folder (project-relative): a run never reads another's half-written file.
struct Staging(PathBuf);

impl Staging {
    /// A folder no other run in any process uses.
    fn new() -> Self {
        static RUNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let run = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self(Path::new(STAGING).join(format!("{}-{run}", std::process::id())))
    }

    /// The staged copy of project-relative `path`.
    fn path(&self, path: &Path) -> PathBuf {
        self.0.join(path)
    }

    /// Writes `bytes` to `abs` whole (a temporary file renamed over it); unchanged bytes are kept.
    fn write(abs: &Path, bytes: &[u8]) -> Result<(), ApiError> {
        if std::fs::read(abs).is_ok_and(|b| b == bytes) {
            return Ok(());
        }
        let io = |e: std::io::Error| io_error(abs, e);
        std::fs::create_dir_all(abs.parent().ok_or_else(|| invalid("no folder".into()))?)
            .map_err(io)?;
        let mut tmp = abs.as_os_str().to_owned();
        tmp.push(".staging-tmp");
        let tmp = PathBuf::from(tmp);
        std::fs::write(&tmp, bytes).map_err(io)?;
        std::fs::rename(&tmp, abs).map_err(io)
    }

    /// Removes this run's folder, and the staging root once no run is using it.
    fn remove(&self, root: &Path) {
        let _ = std::fs::remove_dir_all(root.join(&self.0));
        let _ = std::fs::remove_dir(root.join(STAGING));
    }
}

/// What applying wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedImport {
    /// Files written or changed (sidecars included).
    pub files_written: u32,
}

/// The edit ops that write `plan` into the engine's project (copied bytes go to the blob store,
/// sidecars come from the asset database); unchanged files have none. A file that can't be read
/// or staged is removed from `plan` with a `Blocked` entry; the report's op comes last.
pub fn plan_ops(engine: &mut Engine, plan: &mut ImportPlan) -> Result<Vec<EditOp>, ApiError> {
    require_asset_db(engine, plan)?;
    let root = engine.project().to_path_buf();
    let docs = ProjectDocuments::new(&root);
    let staging = Staging::new();
    let result = (|| {
        let mut ops = Vec::new();
        let mut failed = Vec::new();
        let report = report_path(plan);
        for file in plan.files.iter().filter(|f| f.path != report) {
            match file_ops(engine, &root, &staging, &docs, plan, file) {
                Ok(file_ops) => ops.extend(file_ops),
                Err(Failure::Project(e)) => return Err(e),
                Err(Failure::File(e)) => failed.push((file.path.clone(), blocked(file, &e))),
            }
        }
        leave_out(plan, failed)?;
        ops.extend(moved_ops(&root, &docs, plan)?);
        ops.extend(report_op(&docs, plan)?);
        Ok(ops)
    })();
    staging.remove(&root);
    result
}

/// Writes `plan` as one transaction by `ctx`'s actor, then imports its assets; `plan` ends up
/// with what was written and every entry, as `import-report.ron` holds them.
pub fn apply(
    engine: &mut Engine,
    ctx: &CallCtx,
    plan: &mut ImportPlan,
) -> Result<AppliedImport, ApiError> {
    let ops = plan_ops(engine, plan)?;
    let mut files_written = ops.len() as u32;
    if !ops.is_empty() {
        engine.commit_edits(ctx, "import.run", ops)?;
    }
    let failed = import_assets(engine, plan);
    if !failed.is_empty() {
        leave_out(plan, failed)?;
        let docs = ProjectDocuments::new(engine.project());
        let ops: Vec<EditOp> = report_op(&docs, plan)?.into_iter().collect();
        files_written += ops.len() as u32;
        if !ops.is_empty() {
            engine.commit_edits(ctx, "import.report", ops)?;
        }
    }
    Ok(AppliedImport { files_written })
}

/// Why a planned file's ops couldn't be made.
enum Failure {
    /// The project itself can't be written: the import stops.
    Project(ApiError),
    /// This file can't be read or staged: it is left out and reported.
    File(ApiError),
}

/// The ops writing one planned file (and its sidecar, from a staged import).
fn file_ops(
    engine: &mut Engine,
    root: &Path,
    staging: &Staging,
    docs: &ProjectDocuments,
    plan: &ImportPlan,
    file: &PlannedFile,
) -> Result<Vec<EditOp>, Failure> {
    let bytes = match &file.content {
        PlannedContent::TomlKeys(keys) => toml_content(docs, file, keys),
        _ => content(file),
    }
    .map_err(Failure::File)?;
    let mut ops = Vec::new();
    if let Some(asset) = &file.asset {
        let sidecar = staged_sidecar(engine, root, staging, plan, file, asset, &bytes)
            .map_err(Failure::File)?;
        let path = format!("{}{}", file.path, Sidecar::SUFFIX);
        ops.extend(text_op(docs, &path, sidecar).map_err(Failure::Project)?);
    }
    ops.extend(file_op(docs, file, bytes).map_err(Failure::Project)?);
    Ok(ops)
}

/// The ops deleting earlier files of assets `plan` now writes under another name, with their
/// sidecars (M21 21.126): a re-import that renames an asset's file (same-named neighbours
/// renumbered) leaves no second file holding its id. Only the folders the plan writes assets
/// into are looked at.
fn moved_ops(
    root: &Path,
    docs: &ProjectDocuments,
    plan: &ImportPlan,
) -> Result<Vec<EditOp>, ApiError> {
    let planned: BTreeMap<&Path, AssetId> = plan
        .files
        .iter()
        .filter_map(|f| f.asset.as_ref().map(|a| (Path::new(f.path.as_str()), a.id)))
        .collect();
    let ids: BTreeSet<AssetId> = planned.values().copied().collect();
    let folders: BTreeSet<&Path> = planned.keys().filter_map(|p| p.parent()).collect();
    let mut ops = Vec::new();
    for folder in folders {
        for source in sidecar_sources(&root.join(folder)) {
            let path = folder.join(&source);
            let sidecar = Sidecar::path_for(&path);
            if planned.contains_key(path.as_path()) {
                continue;
            }
            let Ok(found) = Sidecar::read(&root.join(&sidecar)) else {
                continue;
            };
            if ids.contains(&found.id) {
                ops.extend(delete_op(docs, &path)?);
                ops.extend(delete_op(docs, &sidecar)?);
            }
        }
    }
    Ok(ops)
}

/// The file names in `dir` that have a sidecar beside them (none when it can't be read).
fn sidecar_sources(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter_map(|n| n.strip_suffix(Sidecar::SUFFIX).map(str::to_owned))
        .collect();
    names.sort();
    names
}

/// The op deleting project file `path` (text as a document, else through the blob store, so
/// undo restores it); none when it is absent.
fn delete_op(docs: &ProjectDocuments, path: &Path) -> Result<Option<EditOp>, ApiError> {
    let path = path
        .to_str()
        .ok_or_else(|| invalid(format!("{} is not UTF-8", path.display())))?
        .replace('\\', "/");
    let Some(bytes) = docs.read_bytes(&path).map_err(invalid)? else {
        return Ok(None);
    };
    Ok(Some(match String::from_utf8(bytes) {
        Ok(text) => EditOp::Document {
            path,
            before: Some(text),
            after: None,
        },
        Err(e) => EditOp::File {
            path,
            before: Some(docs.put_blob(e.as_bytes()).map_err(invalid)?),
            after: None,
        },
    }))
}

/// Asset files need the asset database; without it nothing is imported.
fn require_asset_db(engine: &Engine, plan: &ImportPlan) -> Result<(), ApiError> {
    match plan.files.iter().any(|f| f.asset.is_some()) && engine.state::<AssetDb>().is_none() {
        true => Err(invalid(
            "import.run needs the asset database (an [assets] section in concordia.toml)".into(),
        )),
        false => Ok(()),
    }
}

/// Removes the `failed` files (by path) from `plan` and adds their entries to its report.
fn leave_out(plan: &mut ImportPlan, failed: Vec<(String, ReportEntry)>) -> Result<(), ApiError> {
    if failed.is_empty() {
        return Ok(());
    }
    let paths: std::collections::BTreeSet<&str> = failed.iter().map(|(p, _)| p.as_str()).collect();
    plan.files.retain(|f| !paths.contains(f.path.as_str()));
    plan.summary.forget_missing(&plan.files);
    plan.add_report_entries(failed.into_iter().map(|(_, e)| e))
        .map_err(|e| invalid(e.to_string()))
}

/// The `Blocked` entry for a planned file that couldn't be read, staged or imported.
fn blocked(file: &PlannedFile, error: &ApiError) -> ReportEntry {
    ReportEntry::new(
        Severity::Blocked,
        ReportCategory::Asset,
        SourceRef {
            file: file.origin.clone().unwrap_or_else(|| file.path.clone()),
            object: String::new(),
            property_path: String::new(),
        },
        "import",
        format!("{} is not imported: {}", file.path, error.message),
    )
}

/// `<dest>/import-report.ron`.
fn report_path(plan: &ImportPlan) -> String {
    format!("{}/import-report.ron", plan.dest)
}

/// The op writing the plan's report as it stands, if it changed.
fn report_op(docs: &ProjectDocuments, plan: &ImportPlan) -> Result<Option<EditOp>, ApiError> {
    let report = report_path(plan);
    match plan.files.iter().find(|f| f.path == report) {
        Some(file) => file_op(docs, file, content(file)?),
        None => Ok(None),
    }
}

/// The bytes a planned file holds.
fn content(file: &PlannedFile) -> Result<Vec<u8>, ApiError> {
    match &file.content {
        PlannedContent::Text(text) | PlannedContent::TextIfAbsent(text) => {
            Ok(text.clone().into_bytes())
        }
        PlannedContent::Bytes(bytes) => Ok(bytes.clone()),
        PlannedContent::TomlKeys(_) => Err(invalid(format!(
            "{} sets keys in the project's file; only applying writes it",
            file.path
        ))),
        PlannedContent::Copy(from) => std::fs::read(from).map_err(|e| {
            invalid(format!(
                "can't read source file {} for {}: {e}",
                from.display(),
                file.path
            ))
        }),
    }
}

/// The project's TOML file `file` names (empty when missing) with `keys` set.
fn toml_content(
    docs: &ProjectDocuments,
    file: &PlannedFile,
    keys: &[TomlKey],
) -> Result<Vec<u8>, ApiError> {
    let before = docs.read(&file.path).map_err(invalid)?.unwrap_or_default();
    set_keys(&before, keys)
        .map(String::into_bytes)
        .map_err(invalid)
}

/// The sidecar text for `file`, from importing a staged copy (its planned companions beside it).
fn staged_sidecar(
    engine: &mut Engine,
    root: &Path,
    staging: &Staging,
    plan: &ImportPlan,
    file: &PlannedFile,
    asset: &PlannedAsset,
    bytes: &[u8],
) -> Result<String, ApiError> {
    let db = engine
        .state_mut::<AssetDb>()
        .ok_or_else(|| invalid("import.run needs the asset database".into()))?;
    let staged = staging.path(Path::new(&file.path));
    let mut sidecar = db
        .sidecar_for(&staged, asset.id)
        .map_err(|e| invalid(format!("{}: {e}", file.path)))?;
    if let Some(settings) = &asset.settings {
        overlay(&mut sidecar.settings, settings);
    }
    let abs = root.join(&staged);
    Staging::write(&abs, bytes)?;
    stage_companions(db, &root.join(&staging.0), plan, file, bytes)?;
    sidecar
        .write(&Sidecar::path_for(&abs))
        .map_err(|e| invalid(e.to_string()))?;
    db.import(&staged)
        .map_err(|e| invalid(format!("importing {} failed: {e}", file.path)))?;
    std::fs::read_to_string(Sidecar::path_for(&abs)).map_err(|e| io_error(&abs, e))
}

/// Stages the planned companions `file`'s importer names in its `bytes` beside its staged copy
/// (one that isn't planned is left for the import to report).
fn stage_companions(
    db: &AssetDb,
    staged_root: &Path,
    plan: &ImportPlan,
    file: &PlannedFile,
    bytes: &[u8],
) -> Result<(), ApiError> {
    let path = Path::new(&file.path);
    let planned = |name: &str| {
        let target = companion_path(path, name).ok()?;
        plan.files.iter().find(|f| Path::new(&f.path) == target)
    };
    let read = |name: &str| planned(name).and_then(|f| content(f).ok());
    for name in db.companions_with(path, bytes, &read) {
        let target = companion_path(path, &name).map_err(|e| invalid(e.to_string()))?;
        let Some(companion) = planned(&name) else {
            continue;
        };
        Staging::write(&staged_root.join(&target), &content(companion)?)?;
    }
    Ok(())
}

/// `planned` over the importer's `defaults`: each planned key replaces its default; a planned
/// value that isn't an object replaces them all.
fn overlay(defaults: &mut serde_json::Value, planned: &serde_json::Value) {
    match (defaults.as_object_mut(), planned.as_object()) {
        (Some(defaults), Some(planned)) => {
            for (key, value) in planned {
                defaults.insert(key.clone(), value.clone());
            }
        }
        _ => *defaults = planned.clone(),
    }
}

/// A text document op, or none if the file already holds `text`.
fn text_op(docs: &ProjectDocuments, path: &str, text: String) -> Result<Option<EditOp>, ApiError> {
    let before = docs.read(path).map_err(invalid)?;
    Ok(
        (before.as_deref() != Some(text.as_str())).then(|| EditOp::Document {
            path: path.to_owned(),
            before,
            after: Some(text),
        }),
    )
}

/// The op that writes a planned file: text as a document, copies through the blob store.
fn file_op(
    docs: &ProjectDocuments,
    file: &PlannedFile,
    bytes: Vec<u8>,
) -> Result<Option<EditOp>, ApiError> {
    match String::from_utf8(bytes) {
        Ok(_)
            if matches!(file.content, PlannedContent::TextIfAbsent(_))
                && docs.read(&file.path).map_err(invalid)?.is_some() =>
        {
            Ok(None)
        }
        Ok(text)
            if matches!(
                file.content,
                PlannedContent::Text(_)
                    | PlannedContent::TextIfAbsent(_)
                    | PlannedContent::TomlKeys(_)
            ) =>
        {
            text_op(docs, &file.path, text)
        }
        result => {
            let bytes = result.map_or_else(|e| e.into_bytes(), String::into_bytes);
            let before = docs
                .read_bytes(&file.path)
                .map_err(invalid)?
                .map(|b| bytes_hash(&b));
            let after = docs.put_blob(&bytes).map_err(invalid)?;
            Ok(
                (before.as_deref() != Some(after.as_str())).then(|| EditOp::File {
                    path: file.path.clone(),
                    before,
                    after: Some(after),
                }),
            )
        }
    }
}

/// Imports the committed assets (cache hits after staging), so the database knows their paths;
/// returns each that failed with its entry.
fn import_assets(engine: &mut Engine, plan: &ImportPlan) -> Vec<(String, ReportEntry)> {
    let Some(db) = engine.state_mut::<AssetDb>() else {
        return Vec::new();
    };
    plan.files
        .iter()
        .filter(|f| f.asset.is_some())
        .filter_map(|file| {
            let error = db.import(Path::new(&file.path)).err()?;
            let error = invalid(format!("importing the committed copy failed: {error}"));
            Some((file.path.clone(), blocked(file, &error)))
        })
        .collect()
}

fn invalid(message: String) -> ApiError {
    ApiError::new(ApiErrorKind::InvalidParams, message)
}

fn io_error(path: &Path, e: std::io::Error) -> ApiError {
    ApiError::new(ApiErrorKind::SceneIo, format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn planned_bytes_are_written_as_they_are() {
        let file = PlannedFile {
            path: "imported/terrain/chunk_0_0.glb".into(),
            content: PlannedContent::Bytes(vec![b'g', b'l', b'T', b'F', 0, 1]),
            asset: None,
            origin: None,
        };
        assert_eq!(content(&file).unwrap(), b"glTF\0\x01");
    }

    #[test]
    fn planned_settings_overlay_object_defaults_key_by_key() {
        let mut defaults = serde_json::json!({"meshlets": "auto", "uv1": "keep"});
        overlay(&mut defaults, &serde_json::json!({"uv1": "generate"}));
        assert_eq!(
            defaults,
            serde_json::json!({"meshlets": "auto", "uv1": "generate"})
        );
    }

    /// Not refused: lowering's settings are its whole intent, replacing was the behaviour before
    /// the overlay, and the importer validates what it reads (errors name the field).
    #[test]
    fn settings_that_are_not_both_objects_are_replaced_whole() {
        let planned = serde_json::json!({"uv1": "generate"});
        let mut defaults = serde_json::Value::Null;
        overlay(&mut defaults, &planned);
        assert_eq!(defaults, planned, "defaults without keys keep nothing");
        let mut defaults = serde_json::json!({"meshlets": "auto"});
        overlay(&mut defaults, &serde_json::json!("custom"));
        assert_eq!(
            defaults,
            serde_json::json!("custom"),
            "a non-object plan wins"
        );
    }
}
