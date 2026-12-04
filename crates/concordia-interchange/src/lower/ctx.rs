//! The lowering context: what every step reads (options) and writes (report, provenance,
//! coverage).

use concordia_core::id::{IdError, TypedId};

use super::{Coverage, CoverageOutcome, LowerOptions};
use crate::provenance::{ProvenanceRecord, UnmappedItem};
use crate::report::{ImportReport, ReportCategory, ReportEntry, Severity, SourceRef};

/// Shared lowering state.
pub(crate) struct Ctx<'o> {
    pub opts: &'o LowerOptions,
    pub report: ImportReport,
    pub records: Vec<ProvenanceRecord>,
    pub coverage: Vec<Coverage>,
}

impl<'o> Ctx<'o> {
    pub fn new(opts: &'o LowerOptions) -> Self {
        Self {
            opts,
            report: ImportReport::default(),
            records: Vec::new(),
            coverage: Vec::new(),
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
