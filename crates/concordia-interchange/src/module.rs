//! The import engine module: `import.scan` (dry run), `import.run` and `import.report`.

use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, EngineModule, Method, MethodInfo};
use concordia_command::Actor;
use concordia_reflect::Reflect;
use concordia_scene::read_document;
use serde::{Deserialize, Serialize};

use crate::apply::apply;
use crate::format::{InterchangeFormat, IxFormat};
use crate::lower::{ImportPlan, LowerOptions, PlanSummary, ScriptAttachment, lower};
use crate::report::ImportReport;
use crate::units::{StubUnits, UnitWriter};

/// The registered source formats and unit writer (engine state).
#[derive(Clone)]
pub struct Formats {
    /// The source formats.
    pub formats: Vec<Arc<dyn IxFormat>>,
    /// Writes scripts' translation units.
    pub units: Arc<dyn UnitWriter>,
}

/// Adds the `import.*` methods with the given formats (the interchange format is built in).
#[derive(Clone)]
pub struct ImportModule {
    formats: Vec<Arc<dyn IxFormat>>,
    units: Arc<dyn UnitWriter>,
}

impl std::fmt::Debug for ImportModule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.formats.iter().map(|x| x.name()).collect();
        f.debug_struct("ImportModule")
            .field("formats", &names)
            .field("units", &self.units)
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
        }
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
        ]
    }

    fn engine_state(&self) -> Option<Box<dyn std::any::Any + Send>> {
        Some(Box::new(Formats {
            formats: self.formats.clone(),
            units: self.units.clone(),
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
        let plan = plan_for(engine, &p.format, &p.source, &p.dest)?;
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
        let plan = plan_for(engine, &p.format, &p.source, &p.dest)?;
        let applied = apply(engine, ctx, &plan)?;
        Ok(ImportRunResult {
            summary: plan.summary.clone(),
            files_written: applied.files_written,
            report: report_path(&plan.dest),
            provenance: format!("{}/import-provenance.ron", plan.dest),
            entries: plan.report.summary,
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

/// The bound scripts: each existing unit's binding, with its component's builder from the
/// registry (`None` when no loaded module registers it).
fn attachments(
    engine: &Engine,
    scripts: &[crate::model::IxScriptRef],
    units: &dyn UnitWriter,
) -> Result<BTreeMap<String, ScriptAttachment>, ApiError> {
    let mut out = BTreeMap::new();
    for script in scripts {
        let path = units.unit(script).map_err(invalid)?.path;
        let Some(text) = engine.read_text(&path, "")? else {
            continue;
        };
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
    Ok(out)
}

/// Reads the source with `format` and lowers it for `dest`.
fn plan_for(
    engine: &Engine,
    format: &str,
    source: &str,
    dest: &str,
) -> Result<ImportPlan, ApiError> {
    let formats = engine
        .state::<Formats>()
        .ok_or_else(|| invalid("the import module is not loaded"))?;
    let reader = formats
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
        })?;
    if source.is_empty() {
        return Err(invalid("source must name a folder"));
    }
    let source = engine.project().join(source);
    let mut opts = LowerOptions::new(dest, &source, reader.name()).map_err(invalid)?;
    let doc = reader.read(&source).map_err(invalid)?;
    opts.scripts = attachments(engine, &doc.scripts, formats.units.as_ref())?;
    let mut plan = lower(&doc, &opts).map_err(invalid)?;
    plan.add_units(&doc.scripts, formats.units.as_ref())
        .map_err(invalid)?;
    Ok(plan)
}
