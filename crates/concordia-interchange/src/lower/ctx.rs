//! The lowering context: what every step reads (options) and writes (report, provenance,
//! coverage).

use concordia_core::id::{AssetId, IdError, TypedId};

use super::names::slug;
use super::{Coverage, CoverageOutcome, LowerOptions, PlannedAsset, PlannedContent, PlannedFile};
use crate::provenance::{ProvenanceRecord, UnmappedItem};
use crate::report::{ImportReport, ReportCategory, ReportEntry, Severity, SourceRef};

/// Shared lowering state.
pub(crate) struct Ctx<'o> {
    pub opts: &'o LowerOptions,
    pub report: ImportReport,
    pub records: Vec<ProvenanceRecord>,
    pub coverage: Vec<Coverage>,
    /// Files lowering generates (cues, effects, meshes), each an asset.
    pub generated: Vec<PlannedFile>,
}

impl<'o> Ctx<'o> {
    pub fn new(opts: &'o LowerOptions) -> Self {
        Self {
            opts,
            report: ImportReport::default(),
            records: Vec::new(),
            coverage: Vec::new(),
            generated: Vec::new(),
        }
    }

    /// The deterministic id of source object `id` of `kind` (ADR-0121).
    pub fn id<I: TypedId>(&self, kind: &str, id: &str) -> Result<I, IdError> {
        self.opts.namespace.derive(kind, id)
    }

    /// Records an entry and returns its key.
    pub fn report(&mut self, entry: ReportEntry) -> String {
        let key = entry.key.clone();
        self.report.push(entry);
        key
    }

    /// Records an entry about a feature and its unmapped data for provenance.
    pub fn drop_item(&mut self, entry: ReportEntry, value: serde_json::Value) -> UnmappedItem {
        let feature = entry.feature.clone();
        let report_key = self.report(entry);
        UnmappedItem {
            feature,
            report_key,
            value,
        }
    }

    /// `v` clamped into an engine range; a change (or a non-finite value) is reported at
    /// `at` with `.field` appended to its property path.
    pub fn clamp(
        &mut self,
        category: ReportCategory,
        at: &SourceRef,
        field: &str,
        v: f64,
        (min, max): (f64, f64),
    ) -> f32 {
        let out = match v.is_finite() {
            true => v.clamp(min, max),
            false => min,
        };
        if out != v {
            let mut at = at.clone();
            at.property_path = match at.property_path.is_empty() {
                true => field.to_owned(),
                false => format!("{}.{field}", at.property_path),
            };
            self.report(
                entry(
                    Severity::Approximated,
                    category,
                    at,
                    "clamped",
                    format!("{field} {v} is outside the engine's {min}..={max}; {out} is used"),
                )
                .with_fallback(out.to_string()),
            );
        }
        out as f32
    }

    /// The asset id of generated document `text` at `<dest>/<folder>/<name>.<ext>`: the same
    /// text in the same folder is written once; a different one under a taken name gets a
    /// numbered name.
    pub fn generate(
        &mut self,
        folder: &str,
        name: &str,
        ext: &str,
        text: String,
    ) -> Option<AssetId> {
        self.generate_content(folder, name, ext, PlannedContent::Text(text))
            .map(|(id, _)| id)
    }

    /// Notes that the generated file `key` (`generated:<path>`) holds source `origin` whole, so
    /// the asset registry lists it (M21 21.58); a file already noted keeps its first origin.
    pub fn note_origin(&mut self, key: &str, origin: &str) {
        let path = key.strip_prefix("generated:").unwrap_or(key);
        if let Some(f) = self.generated.iter_mut().find(|f| f.path == path)
            && f.origin.is_none()
        {
            f.origin = Some(origin.to_owned());
        }
    }

    /// [`Ctx::generate`] for any content (generated meshes are bytes); also gives the source
    /// key (`generated:<path>`) the asset id derives from.
    pub fn generate_content(
        &mut self,
        folder: &str,
        name: &str,
        ext: &str,
        content: PlannedContent,
    ) -> Option<(AssetId, String)> {
        let dir = format!("{}/{folder}/", self.opts.dest);
        let same = self
            .generated
            .iter()
            .find(|f| f.path.starts_with(&dir) && f.path.ends_with(ext) && f.content == content);
        if let Some(f) = same {
            let key = format!("generated:{}", f.path);
            return f.asset.as_ref().map(|a| (a.id, key));
        }
        let stem = slug(name);
        let path = (1..)
            .map(|n| match n {
                1 => format!("{dir}{stem}.{ext}"),
                n => format!("{dir}{stem}-{n}.{ext}"),
            })
            .find(|p| self.generated.iter().all(|f| f.path != *p))?;
        let key = format!("generated:{path}");
        let id = self.id::<AssetId>("asset", &key).ok()?;
        self.generated.push(PlannedFile {
            path,
            content,
            asset: Some(PlannedAsset { id, settings: None }),
            origin: None,
        });
        Some((id, key))
    }

    /// Gives the generated file `key` (`generated:<path>`) import settings over its importer's
    /// defaults.
    pub fn generated_settings(&mut self, key: &str, settings: serde_json::Value) {
        let path = key.strip_prefix("generated:").unwrap_or(key);
        if let Some(asset) = self
            .generated
            .iter_mut()
            .find(|f| f.path == path)
            .and_then(|f| f.asset.as_mut())
        {
            asset.settings = Some(settings);
        }
    }

    /// Notes what happened to a source item.
    pub fn cover(&mut self, source: SourceRef, outcome: CoverageOutcome) {
        self.coverage.push(Coverage { source, outcome });
    }
}

/// A source reference.
pub(crate) fn source(file: &str, object: &str, property_path: &str) -> SourceRef {
    SourceRef {
        file: file.to_owned(),
        object: object.to_owned(),
        property_path: property_path.to_owned(),
    }
}

/// A report entry.
pub(crate) fn entry(
    severity: Severity,
    category: ReportCategory,
    at: SourceRef,
    feature: &str,
    message: impl Into<String>,
) -> ReportEntry {
    ReportEntry::new(severity, category, at, feature, message)
}
