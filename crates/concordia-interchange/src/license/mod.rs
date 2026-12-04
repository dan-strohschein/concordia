//! The licence report (M5 5.13, ADR-0125): where imported content probably came from, the
//! evidence with its confidence, and neutral questions. It informs and never decides; the data
//! stays local (written only to the report, never logged or sent).

mod build;
mod declarations;
mod implications;
mod markdown;
mod model;

pub use build::{LicenseSubject, build_report};
pub use declarations::{DECLARATIONS_PATH, LicenseDeclaration, LicenseDeclarations};
pub use implications::{IMPLICATIONS_RON, Implication, ImplicationLink, Implications};
pub use markdown::to_markdown;
pub use model::{
    Confidence, Evidence, EvidenceKind, LICENSE_REPORT_VERSION, LicenseEntry, LicenseFinding,
    LicenseOrigin, LicenseReport, LicenseScan, LicenseSummary, OriginCount,
};

use concordia_reflect::{Reflect, schema_for};

/// The JSON Schema of `license-report.ron` and of the implications table, generated from reflection.
#[must_use]
pub fn license_schemas() -> [serde_json::Value; 2] {
    [
        schema_for(LicenseReport::type_info()),
        schema_for(Implications::type_info()),
    ]
}
