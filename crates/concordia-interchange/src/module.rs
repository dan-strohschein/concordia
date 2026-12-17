//! The import engine module: `import.scan` (dry run), `import.run`, `import.report` and
//! `import.licenses`.

use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, EngineModule, Method, MethodInfo};
use concordia_command::Actor;
use concordia_reflect::Reflect;
use concordia_scene::read_document;
use serde::{Deserialize, Serialize};

use crate::apply::apply;
use crate::format::{InterchangeFormat, IxFormat};
use crate::license::{
    Implications, LicenseDeclarations, LicenseReport, LicenseScan, LicenseSubject, LicenseSummary,
    build_report,
};
use crate::lower::{ImportPlan, LowerOptions, PlanSummary, ScriptAttachment, lower, source_label};
use crate::model::IxDocument;
use crate::report::ImportReport;
use crate::units::{StubUnits, UnitWriter};

/// The registered source formats and unit writer (engine state).
#[derive(Clone)]
pub struct Formats {
    /// The source formats.
    pub formats: Vec<Arc<dyn IxFormat>>,
    /// Writes scripts' translation units.
    pub units: Arc<dyn UnitWriter>,
    /// Each format's `[import.<name>]` table from `concordia.toml`, by format name (M21 21.42).
    pub settings: BTreeMap<String, serde_json::Value>,
}

/// Adds the `import.*` methods with the given formats (the interchange format is built in).
#[derive(Clone)]
pub struct ImportModule {
    formats: Vec<Arc<dyn IxFormat>>,
    units: Arc<dyn UnitWriter>,
    settings: BTreeMap<String, serde_json::Value>,
}

impl std::fmt::Debug for ImportModule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.formats.iter().map(|x| x.name()).collect();
        f.debug_struct("ImportModule")
            .field("formats", &names)
            .field("units", &self.units)
            .field("settings", &self.settings.keys().collect::<Vec<_>>())
            .finish()
    }
}

impl Default for ImportModule {
    fn default() -> Self {
        Self::new()
    }
}

impl ImportModule {
    /// A module with the built-in interchange format.
    pub fn new() -> Self {
        Self {
            formats: vec![Arc::new(InterchangeFormat)],
            units: Arc::new(StubUnits),
            settings: BTreeMap::new(),
        }
    }

    /// The project's `[import]` tables, each passed to the format of its name when it reads.
    pub fn with_settings(mut self, settings: BTreeMap<String, serde_json::Value>) -> Self {
        self.settings = settings;
        self
    }

    /// Writes translation units with `units` instead of the stub (`concordia-translate`).
    pub fn with_units(mut self, units: Arc<dyn UnitWriter>) -> Self {
        self.units = units;
        self
    }

    /// Adds a source format (a later one with the same name replaces it).
    pub fn with_format(mut self, format: Arc<dyn IxFormat>) -> Self {
        self.formats.retain(|f| f.name() != format.name());
        self.formats.push(format);
        self
    }
}

impl EngineModule for ImportModule {
    fn name(&self) -> &'static str {
        "import"
    }

    fn methods(&self) -> Vec<MethodInfo> {
        vec![
            MethodInfo::of::<ImportScan>(),
            MethodInfo::of::<ImportRun>(),
            MethodInfo::of::<ImportReportMethod>(),
            MethodInfo::of::<ImportLicenses>(),
        ]
    }

    fn engine_state(&self) -> Option<Box<dyn std::any::Any + Send>> {
        Some(Box::new(Formats {
            formats: self.formats.clone(),
            units: self.units.clone(),
            settings: self.settings.clone(),
        }))
    }
}

/// Dry run of an import: reads the source, lowers it and returns the plan's counts, files and report without writing anything.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ImportScan;

/// `import.scan` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ImportScanParams {
    /// The source format, e.g. "godot", "unreal" or "interchange".
    pub format: String,
    /// The source project folder (absolute, or relative to the project).
    pub source: String,
    /// The project-relative folder the import writes under, e.g. "imported/level1".
    pub dest: String,
}

/// `import.scan` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ImportScanResult {
    /// What the import would write.
    pub summary: PlanSummary,
    /// The files it would write, project-relative.
    pub files: Vec<String>,
    /// The import report it would write.
    pub report: ImportReport,
    /// What the source holds, counted by category and type with how each maps.
    pub counts: Vec<crate::model::IxInventoryItem>,
}

impl Method for ImportScan {
    const NAME: &'static str = "import.scan";
    const MUTATES: bool = false;
    type Params = ImportScanParams;
    type Result = ImportScanResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: ImportScanParams,
    ) -> Result<ImportScanResult, ApiError> {
        let plan = plan_for(
            engine,
            &p.format,
            &p.source,
            &p.dest,
            &CacheOptIn::default(),
        )?;
        Ok(ImportScanResult {
            summary: plan.summary.clone(),
            files: plan.files.iter().map(|f| f.path.clone()).collect(),
            report: plan.report,
            counts: plan.inventory,
        })
    }
}

/// Import a source project into this project as one undoable transaction (scenes, prefabs, materials, copied assets with sidecars, import-report.ron and import-provenance.ron under dest). Re-import overwrites deterministically.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ImportRun;

/// `import.run` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ImportRunParams {
    /// The source format, e.g. "godot", "unreal" or "interchange".
    pub format: String,
    /// The source project folder (absolute, or relative to the project).
    pub source: String,
    /// The project-relative folder the import writes under, e.g. "imported/level1".
    pub dest: String,
    /// Who is importing (attribution in the command log).
    pub actor: Option<Actor>,
    /// Compare against the local Fab cache for the licence report (read-only; off by default).
    #[serde(default)]
    pub scan_fab_cache: bool,
    /// The Fab cache folder (else `fab_cache` in `import/licenses.toml`); needs `scan_fab_cache`.
    #[serde(default)]
    pub fab_cache: Option<String>,
}

/// `import.run` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ImportRunResult {
    /// What the import wrote.
    pub summary: PlanSummary,
    /// Files written or changed, sidecars included (0: already up to date).
    pub files_written: u32,
    /// The report's path.
    pub report: String,
    /// The provenance's path.
    pub provenance: String,
    /// Entry counts by severity.
    pub entries: crate::report::ReportSummary,
    /// The licence report's path (`license-report.md` is beside it).
    pub license_report: String,
    /// The licence report's counts by origin (it informs; import never waits on it).
    pub licenses: LicenseSummary,
}

impl Method for ImportRun {
    const NAME: &'static str = "import.run";
    const MUTATES: bool = true;
    type Params = ImportRunParams;
    type Result = ImportRunResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: ImportRunParams,
    ) -> Result<ImportRunResult, ApiError> {
        let opt_in = CacheOptIn {
            scan_fab_cache: p.scan_fab_cache,
            fab_cache: p.fab_cache,
        };
        let (plan, licenses) = plan_with_licenses(engine, &p.format, &p.source, &p.dest, &opt_in)?;
        let mut plan = plan;
        let applied = apply(engine, ctx, &mut plan)?;
        Ok(ImportRunResult {
            summary: plan.summary.clone(),
            files_written: applied.files_written,
            report: report_path(&plan.dest),
            provenance: format!("{}/import-provenance.ron", plan.dest),
            entries: plan.report.summary,
            license_report: format!("{}/license-report.ron", plan.dest),
            licenses: licenses.summary,
        })
    }
}

/// Read the import report an import wrote under dest: every feature that did not map exactly, with stable keys (a work list).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ImportReportMethod;

/// `import.report` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ImportReportParams {
    /// The import's project-relative folder.
    pub dest: String,
}

/// `import.report` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ImportReportResult {
    /// The report.
    pub report: ImportReport,
}

impl Method for ImportReportMethod {
    const NAME: &'static str = "import.report";
    const MUTATES: bool = false;
    type Params = ImportReportParams;
    type Result = ImportReportResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: ImportReportParams,
    ) -> Result<ImportReportResult, ApiError> {
        let opts = LowerOptions::new(&p.dest, "", "report").map_err(invalid)?;
        let path = report_path(&opts.dest);
        let text = engine
            .read_text(&path, ".ron")?
            .ok_or_else(|| invalid(format!("no import report at {path}; run import.run first")))?;
        let report = read_document(&text).map_err(|e| invalid(format!("{path}: {e}")))?;
        Ok(ImportReportResult { report })
    }
}

fn report_path(dest: &str) -> String {
    format!("{dest}/import-report.ron")
}

fn invalid(e: impl std::fmt::Display) -> ApiError {
    ApiError::new(ApiErrorKind::InvalidParams, e.to_string())
}

/// Units read from the existing unit files.
type ReadUnits = (
    BTreeMap<String, ScriptAttachment>,
    BTreeMap<String, crate::units::UnitProgress>,
);

/// The existing units: each bound script's binding, with its component's builder from the
/// registry (`None` when no loaded module registers it), and each readable unit's progress.
fn read_units(
    engine: &Engine,
    scripts: &[crate::model::IxScriptRef],
    units: &dyn UnitWriter,
) -> Result<ReadUnits, ApiError> {
    let mut out = BTreeMap::new();
    let mut progress = BTreeMap::new();
    for script in scripts {
        let path = units.unit(script).map_err(invalid)?.path;
        let Some(text) = engine.read_text(&path, "")? else {
            continue;
        };
        if let Some(p) = units.progress(&text) {
            progress.insert(script.unit_id.clone(), p);
        }
        if let Some(binding) = units.binding(&text).map_err(invalid)? {
            let builder = |name: &str| {
                engine
                    .registry()
                    .get_by_name(name)
                    .map(|r| r.json_builder())
            };
            let attachment = ScriptAttachment {
                builder: builder(&binding.component),
                with: binding
                    .with
                    .keys()
                    .map(|k| (k.clone(), builder(k)))
                    .collect(),
                binding,
            };
            out.insert(script.unit_id.clone(), attachment);
        }
    }
    Ok((out, progress))
}

/// Where the user allowed a local cache scan.
#[derive(Debug, Clone, Default)]
struct CacheOptIn {
    scan_fab_cache: bool,
    fab_cache: Option<String>,
}

/// The format named `format`.
fn format_named(engine: &Engine, format: &str) -> Result<Arc<dyn IxFormat>, ApiError> {
    let formats = engine
        .state::<Formats>()
        .ok_or_else(|| invalid("the import module is not loaded"))?;
    formats
        .formats
        .iter()
        .find(|f| f.name() == format)
        .cloned()
        .ok_or_else(|| {
            let names: Vec<&str> = formats.formats.iter().map(|f| f.name()).collect();
            invalid(format!(
                "unknown import format {format:?}; known: {}",
                names.join(", ")
            ))
        })
}

/// The format, the source folder and its document.
fn read_source(
    engine: &Engine,
    format: &str,
    source: &str,
) -> Result<(Arc<dyn IxFormat>, std::path::PathBuf, IxDocument), ApiError> {
    let reader = format_named(engine, format)?;
    if source.is_empty() {
        return Err(invalid("source must name a folder"));
    }
    let source = engine.project().join(source);
    let settings = engine
        .state::<Formats>()
        .and_then(|f| f.settings.get(reader.name()));
    let doc = reader.read_with(&source, settings).map_err(invalid)?;
    Ok((reader, source, doc))
}

/// Reads the source with `format` and lowers it for `dest`.
fn plan_for(
    engine: &Engine,
    format: &str,
    source: &str,
    dest: &str,
    opt_in: &CacheOptIn,
) -> Result<ImportPlan, ApiError> {
    Ok(plan_with_licenses(engine, format, source, dest, opt_in)?.0)
}

/// The plan with its licence report files, and the report.
fn plan_with_licenses(
    engine: &Engine,
    format: &str,
    source: &str,
    dest: &str,
    opt_in: &CacheOptIn,
) -> Result<(ImportPlan, LicenseReport), ApiError> {
    let (reader, source, mut doc) = read_source(engine, format, source)?;
    let formats = engine
        .state::<Formats>()
        .ok_or_else(|| invalid("the import module is not loaded"))?;
    doc.scripts = formats
        .units
        .slice(&source, std::mem::take(&mut doc.scripts), &mut doc.report)
        .map_err(invalid)?;
    let mut opts = LowerOptions::new(dest, &source, reader.name()).map_err(invalid)?;
    (opts.scripts, opts.progress) = read_units(engine, &doc.scripts, formats.units.as_ref())?;
    let mut plan = lower(&doc, &opts).map_err(invalid)?;
    plan.add_units(&doc.scripts, formats.units.as_ref())
        .map_err(invalid)?;
    if let Some(db) = engine.state::<concordia_assets::AssetDb>() {
        let read = |rel: &std::path::Path, name: &str| {
            let file = concordia_assets::companion_path(rel, name).ok()?;
            std::fs::read(source.join(file)).ok()
        };
        plan.add_companions(&source, &|rel, bytes| {
            db.companions_with(rel, bytes, &|name| read(rel, name))
        })
        .map_err(invalid)?;
    }
    let licenses = license_report(engine, reader.as_ref(), &source, &doc, opt_in)?;
    let table = Implications::standard().map_err(invalid)?;
    plan.add_license_report(&licenses, table).map_err(invalid)?;
    Ok((plan, licenses))
}

/// The licence report of a read source: the format's evidence plus the user's declarations.
fn license_report(
    engine: &Engine,
    reader: &dyn IxFormat,
    source: &std::path::Path,
    doc: &IxDocument,
    opt_in: &CacheOptIn,
) -> Result<LicenseReport, ApiError> {
    let declarations = LicenseDeclarations::load(engine.project()).map_err(invalid)?;
    let scan = license_scan(engine, &declarations, opt_in)?;
    let findings = reader.license_evidence(source, &scan).map_err(invalid)?;
    let label = source_label(&doc.source);
    let subject = LicenseSubject {
        importer: reader.name(),
        source: &label,
        assets: &doc.assets,
    };
    build_report(subject, findings, &declarations).map_err(invalid)
}

/// The caches a format may read: none unless the user opted in.
fn license_scan(
    engine: &Engine,
    declarations: &LicenseDeclarations,
    opt_in: &CacheOptIn,
) -> Result<LicenseScan, ApiError> {
    if !opt_in.scan_fab_cache {
        if opt_in.fab_cache.is_some() {
            return Err(invalid(
                "fab_cache is read only with scan_fab_cache: true (the cache scan is opt-in)",
            ));
        }
        return Ok(LicenseScan::default());
    }
    let folder = opt_in
        .fab_cache
        .as_deref()
        .or(declarations.fab_cache.as_deref())
        .ok_or_else(|| {
            invalid(format!(
                "scan_fab_cache needs fab_cache, or fab_cache in {}",
                crate::license::DECLARATIONS_PATH
            ))
        })?;
    let folder = engine.project().join(folder);
    if !folder.is_dir() {
        return Err(invalid(format!(
            "the Fab cache {} is not a folder",
            folder.display()
        )));
    }
    Ok(LicenseScan {
        fab_cache: Some(folder),
    })
}

/// Where imported content probably came from (dry run, writes nothing): the evidence per asset with its confidence, and neutral questions to check. It informs only; it is not legal advice and decides nothing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ImportLicenses;

/// `import.licenses` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ImportLicensesParams {
    /// The source format, e.g. "godot" or "unreal".
    pub format: String,
    /// The source project folder (absolute, or relative to the project).
    pub source: String,
    /// Compare against the local Fab cache (read-only; off by default).
    #[serde(default)]
    pub scan_fab_cache: bool,
    /// The Fab cache folder (else `fab_cache` in `import/licenses.toml`); needs `scan_fab_cache`.
    #[serde(default)]
    pub fab_cache: Option<String>,
}

/// `import.licenses` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ImportLicensesResult {
    /// The report `import.run` would write as `license-report.ron`.
    pub report: LicenseReport,
}

impl Method for ImportLicenses {
    const NAME: &'static str = "import.licenses";
    const MUTATES: bool = false;
    type Params = ImportLicensesParams;
    type Result = ImportLicensesResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: ImportLicensesParams,
    ) -> Result<ImportLicensesResult, ApiError> {
        let (reader, source, doc) = read_source(engine, &p.format, &p.source)?;
        let opt_in = CacheOptIn {
            scan_fab_cache: p.scan_fab_cache,
            fab_cache: p.fab_cache,
        };
        let report = license_report(engine, reader.as_ref(), &source, &doc, &opt_in)?;
        Ok(ImportLicensesResult { report })
    }
}
