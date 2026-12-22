//! Lowering (pure): a document to an [`ImportPlan`], the project files an import writes.
//! Instances are flattened with overrides applied in document order (ADR-0122), materials
//! become Substrate slabs (ADR-0068), and what doesn't map goes to the report and provenance.

mod anim;
mod anim_props;
mod assets;
mod attach;
mod baked;
mod billboard;
mod ctx;
mod decal;
mod document;
mod domains;
mod entity;
mod flatten;
mod hoist;
mod input;
mod instance_params;
mod instances;
mod light;
pub(crate) mod manifest;
mod material;
mod meshes;
mod names;
mod registry;
mod script;
mod skins;
mod terrain;
mod ui;
mod wiring;
mod world;

use std::collections::BTreeMap;
use std::path::PathBuf;

use concordia_core::id::AssetId;
use concordia_reflect::{JsonBuilder, Reflect};
use serde::{Deserialize, Serialize};

use crate::error::IxError;
use crate::id::ImportNamespace;
use crate::model::IxDocument;
use crate::provenance::ImportProvenance;
use crate::report::{ImportReport, SourceRef};

pub(crate) use document::source_label;
pub use light::{UNITLESS_CANDELA, UNITLESS_LUMENS, UNITLESS_LUX, UNITLESS_NITS, unitless_ev100};
pub use manifest::{MANIFEST, set_keys};
pub use material::BASE_SLAB;
pub use ui::ui_root;

/// Where and how to lower.
#[derive(Debug, Clone, PartialEq)]
pub struct LowerOptions {
    /// The id namespace (ADR-0121).
    pub namespace: ImportNamespace,
    /// The project-relative folder everything goes under, `/`-separated.
    pub dest: String,
    /// The folder asset paths are relative to.
    pub source_root: PathBuf,
    /// The format importer's name, for the report.
    pub importer: String,
    /// Translated scripts to attach, by unit id (M5 5.8).
    pub scripts: BTreeMap<String, ScriptAttachment>,
    /// Each script's recorded translation progress, by unit id (M21 21.63); a script without
    /// one is reported as translation work.
    pub progress: BTreeMap<String, crate::units::UnitProgress>,
}

/// A translated script's binding and the builder of its component (`None`: not registered).
#[derive(Debug, Clone)]
pub struct ScriptAttachment {
    /// What the unit records.
    pub binding: crate::units::ScriptBinding,
    /// Builds the component from JSON, if the registry has it.
    pub builder: Option<JsonBuilder>,
    /// Builds each of the binding's `with` components, if the registry has it.
    pub with: BTreeMap<String, Option<JsonBuilder>>,
}

impl PartialEq for ScriptAttachment {
    fn eq(&self, other: &Self) -> bool {
        let name = |b: &Option<JsonBuilder>| b.map(|b| b.info().name);
        let names = |m: &BTreeMap<String, Option<JsonBuilder>>| -> Vec<Option<&str>> {
            m.values().map(name).collect()
        };
        self.binding == other.binding
            && name(&self.builder) == name(&other.builder)
            && self.with.keys().eq(other.with.keys())
            && names(&self.with) == names(&other.with)
    }
}

impl LowerOptions {
    /// Options for `dest` with its default namespace; `dest` must be a relative project path.
    pub fn new(
        dest: &str,
        source_root: impl Into<PathBuf>,
        importer: &str,
    ) -> Result<Self, IxError> {
        let dest = dest.trim_end_matches('/');
        concordia_command::check_document_path(&format!("{dest}/x")).map_err(|e| {
            IxError::Option {
                option: "dest",
                problem: format!("{dest:?} is not a project-relative folder: {e}"),
            }
        })?;
        if importer.is_empty() {
            return Err(IxError::Option {
                option: "importer",
                problem: "the importer needs a name".into(),
            });
        }
        Ok(Self {
            namespace: ImportNamespace::for_destination(dest),
            dest: dest.to_owned(),
            source_root: source_root.into(),
            importer: importer.to_owned(),
            scripts: BTreeMap::new(),
            progress: BTreeMap::new(),
        })
    }
}

/// What lowering produced: the files to write, the report and the provenance.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportPlan {
    /// The destination folder.
    pub dest: String,
    /// Files by project-relative path, sorted.
    pub files: Vec<PlannedFile>,
    /// The import report (also in `files` as `import-report.ron`).
    pub report: ImportReport,
    /// The provenance (also in `files` as `import-provenance.ron`).
    pub provenance: ImportProvenance,
    /// What happened to each source component and material.
    pub coverage: Vec<Coverage>,
    /// Counts.
    pub summary: PlanSummary,
    /// What the source holds by type, as the format counted it (sorted).
    pub inventory: Vec<crate::model::IxInventoryItem>,
}

/// One file an import writes.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedFile {
    /// Project-relative path.
    pub path: String,
    /// Its content.
    pub content: PlannedContent,
    /// Set for files that are assets: they get an `.import.ron` sidecar with this id.
    pub asset: Option<PlannedAsset>,
    /// What it was made from (an interchange id or a source file), naming it in reports.
    pub origin: Option<String>,
}

/// A planned file's content.
#[derive(Debug, Clone, PartialEq)]
pub enum PlannedContent {
    /// Text written as is.
    Text(String),
    /// A source file copied byte for byte.
    Copy(PathBuf),
    /// Text written only if the file doesn't exist yet (translation units: agents own them).
    TextIfAbsent(String),
    /// Bytes lowering generated (terrain chunk meshes and mix maps; since 1.5).
    Bytes(Vec<u8>),
    /// Keys set in the project's TOML file as it stands when applied, keeping its comments and
    /// other keys (`concordia.toml`; M21 21.25).
    TomlKeys(Vec<TomlKey>),
}

/// One key a [`PlannedContent::TomlKeys`] file sets: `[table] key = value`.
#[derive(Debug, Clone, PartialEq)]
pub struct TomlKey {
    /// The table, made when missing.
    pub table: String,
    /// The key, replaced when present.
    pub key: String,
    /// Its value.
    pub value: toml::Value,
}

/// A planned asset's sidecar values.
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedAsset {
    /// The deterministic asset id.
    pub id: AssetId,
    /// Importer settings over the importer's defaults (none: the defaults).
    pub settings: Option<serde_json::Value>,
}

/// What happened to one source item.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Coverage {
    /// The item.
    pub source: SourceRef,
    /// Mapped, or reported.
    pub outcome: CoverageOutcome,
}

/// How a source item was handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CoverageOutcome {
    /// Became engine data.
    Mapped,
    /// Has a report entry (and provenance, if dropped).
    Reported,
}

/// Counts of what an import writes.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct PlanSummary {
    /// Scene files.
    pub scenes: u32,
    /// Prefab files.
    pub prefabs: u32,
    /// Material files.
    pub materials: u32,
    /// Copied asset files.
    pub assets: u32,
    /// Entities across scenes and prefabs.
    pub entities: u32,
    /// Every file, sidecars not counted.
    pub files: u32,
}

/// Entities per planned scene or prefab file, by output path.
pub(crate) type EntityCounts = BTreeMap<String, u32>;

impl PlanSummary {
    /// Counts the entities of the scene and prefab files still planned.
    pub(crate) fn count_entities(&mut self, files: &[PlannedFile], counts: &EntityCounts) {
        self.entities = files.iter().filter_map(|f| counts.get(&f.path)).sum();
    }

    /// Recounts scene, prefab, material and copied-asset files from what is still planned
    /// (entities: [`PlanSummary::count_entities`]).
    pub(crate) fn forget_missing(&mut self, files: &[PlannedFile]) {
        let count =
            |pred: &dyn Fn(&PlannedFile) -> bool| files.iter().filter(|f| pred(f)).count() as u32;
        self.scenes = self.scenes.min(count(&|f| f.path.ends_with(".scene.ron")));
        self.prefabs = self
            .prefabs
            .min(count(&|f| f.path.ends_with(".prefab.ron")));
        self.materials = self
            .materials
            .min(count(&|f| f.path.ends_with(".material.ron")));
        self.assets = self
            .assets
            .min(count(&|f| matches!(f.content, PlannedContent::Copy(_))));
    }
}

impl ImportPlan {
    /// Adds a translation unit for each of `scripts`, written only where none exists yet.
    pub fn add_units(
        &mut self,
        scripts: &[crate::model::IxScriptRef],
        writer: &dyn crate::units::UnitWriter,
    ) -> Result<(), IxError> {
        for script in scripts {
            let unit = writer.unit(script)?;
            concordia_command::check_document_path(&unit.path).map_err(|e| IxError::Invalid {
                at: format!("unit {}", script.unit_id),
                problem: e,
            })?;
            if self.files.iter().any(|f| f.path == unit.path) {
                return Err(IxError::Invalid {
                    at: format!("unit {}", script.unit_id),
                    problem: format!("{} is planned twice", unit.path),
                });
            }
            self.files.push(PlannedFile {
                path: unit.path,
                content: PlannedContent::TextIfAbsent(unit.text),
                asset: None,
                origin: Some(script.unit_id.clone()),
            });
        }
        self.files.sort_by(|a, b| a.path.cmp(&b.path));
        self.summary.files = self.files.len() as u32;
        Ok(())
    }

    /// Adds entries found after lowering to the report and rewrites `import-report.ron`.
    pub fn add_report_entries(
        &mut self,
        entries: impl IntoIterator<Item = crate::report::ReportEntry>,
    ) -> Result<(), IxError> {
        let before = self.report.entries.len();
        self.report.entries.extend(entries);
        if self.report.entries.len() == before {
            return Ok(());
        }
        self.report.finish();
        let path = format!("{}/import-report.ron", self.dest);
        let text = self.report.to_ron()?;
        match self.files.iter_mut().find(|f| f.path == path) {
            Some(file) => file.content = PlannedContent::Text(text),
            None => {
                self.files.push(PlannedFile {
                    path,
                    content: PlannedContent::Text(text),
                    asset: None,
                    origin: None,
                });
                self.files.sort_by(|a, b| a.path.cmp(&b.path));
                self.summary.files = self.files.len() as u32;
            }
        }
        Ok(())
    }

    /// Adds `license-report.ron` and `license-report.md` under the destination (M5 5.13).
    pub fn add_license_report(
        &mut self,
        report: &crate::license::LicenseReport,
        table: &crate::license::Implications,
    ) -> Result<(), IxError> {
        let ron = report.to_ron()?;
        let md = crate::license::to_markdown(report, table);
        for (name, text) in [("license-report.ron", ron), ("license-report.md", md)] {
            let path = format!("{}/{name}", self.dest);
            self.files.retain(|f| f.path != path);
            self.files.push(PlannedFile {
                path,
                content: PlannedContent::Text(text),
                asset: None,
                origin: None,
            });
        }
        self.files.sort_by(|a, b| a.path.cmp(&b.path));
        self.summary.files = self.files.len() as u32;
        Ok(())
    }
}

/// Lowers `doc` (normalized first) into the files an import writes.
pub fn lower(doc: &IxDocument, opts: &LowerOptions) -> Result<ImportPlan, IxError> {
    let doc = crate::normalize::normalize(doc.clone())?;
    document::lower_document(doc, opts)
}
