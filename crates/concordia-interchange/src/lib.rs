//! Interchange v1 (M5 5.1, ADR-0120): the engine-neutral model every importer targets, the
//! import report, coordinate normalization, pure lowering to an [`ImportPlan`] and applying it
//! as one attributed transaction, plus the `import.*` engine methods.

pub mod apply;
pub mod companions;
pub mod error;
pub mod format;
pub mod id;
pub mod license;
pub mod load;
pub mod lower;
pub mod model;
pub mod module;
pub mod normalize;
pub mod provenance;
pub mod report;
pub mod schema;
pub mod testing;
pub mod units;
pub mod version;

pub use apply::{AppliedImport, apply, plan_ops};
pub use companions::CompanionNames;
pub use error::IxError;
pub use format::{InterchangeFormat, IxFormat};
pub use id::{ImportNamespace, IxId};
pub use license::{
    Confidence, Evidence, EvidenceKind, LicenseEntry, LicenseFinding, LicenseOrigin, LicenseReport,
    LicenseScan, LicenseSummary,
};
pub use load::{Loaded, from_json, from_ron, to_json, to_ron};
pub use lower::{
    BASE_SLAB, Coverage, CoverageOutcome, ImportPlan, LowerOptions, PlanSummary, PlannedFile,
    ScriptAttachment, UNITLESS_CANDELA, UNITLESS_LUMENS, UNITLESS_LUX, UNITLESS_NITS, lower,
    ui_root, unitless_ev100,
};
pub use model::*;
pub use module::{ImportLicenses, ImportModule, ImportReportMethod, ImportRun, ImportScan};
pub use normalize::{Basis, default_terrain_axes, normalize};
pub use provenance::{ImportProvenance, ProvenanceRecord};
pub use report::{
    AgentHint, ImportReport, ReportCategory, ReportEntry, ReportSummary, Severity, SourceRef,
    entry_key,
};
pub use schema::interchange_schema;
pub use units::{
    ScriptBinding, StubUnits, UnitFile, UnitProgress, UnitStatus, UnitStub, UnitWriter, unit_path,
};
pub use version::{CURRENT_VERSION, SchemaVersion};
