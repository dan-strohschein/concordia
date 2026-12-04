//! M5 gate item 6 (`just gate-tests M5`, the plan's "Milestone gate (amended)"): the licence
//! report (5.13, ADR-0125).
//!
//! 1. Both samples' reports, as `import.run` writes them (`license-report.ron`, in the import's
//!    transaction), match their snapshots; the Godot sample's entries are the ones 5.13's
//!    `license_report_matches_snapshot` (crate `concordia-import-godot`) recorded.
//! 2. No verdict fields in the schema: 5.13's `license_report_schema_has_no_verdict_fields` (crate
//!    `concordia-interchange`), with both crates' report snapshots, which `just gate-tests M5` runs
//!    by name.

use concordia_interchange::license::LicenseReport;
use concordia_tests::read_repo_file;

use crate::import_gate::{GODOT, ImportGate, Sample, UNREAL};

/// 5.13's snapshot of the Godot sample's report.
const GODOT_SNAPSHOT: &str = "crates/concordia-import-godot/tests/godot_map/snapshots/godot_map__license__license_report_matches_snapshot.snap";

/// The report `import.run` wrote for `sample`, its text and the result's summary checked.
fn imported_report(sample: Sample) -> (String, LicenseReport) {
    let mut gate = ImportGate::new(sample);
    let run = gate.import();
    assert_eq!(
        run["license_report"],
        format!("{}/license-report.ron", sample.dest),
        "{run:#}"
    );
    let text = gate.read_written("license-report.ron");
    let report: LicenseReport =
        concordia_scene::read_document(&text).unwrap_or_else(|e| panic!("{}: {e}", sample.format));
    assert_eq!(
        run["licenses"],
        serde_json::to_value(&report.summary).unwrap(),
        "the result's summary is the written report's"
    );
    let markdown = format!("{}/license-report.md", sample.dest);
    assert!(gate.root().join(&markdown).is_file(), "{markdown}");
    (text, report)
}

/// An insta snapshot's body (after its `---` header).
fn snapshot_body(text: &str) -> &str {
    text.splitn(3, "---\n").nth(2).expect("an insta snapshot")
}

#[test]
fn m5_licenses_godot_report_matches_snapshots() {
    let (text, report) = imported_report(GODOT);
    insta::assert_snapshot!("m5_licenses_godot_report", text);
    let recorded: LicenseReport =
        concordia_scene::read_document(snapshot_body(&read_repo_file(GODOT_SNAPSHOT))).unwrap();
    assert_eq!(report.entries, recorded.entries, "5.13's recorded entries");
}

#[test]
fn m5_licenses_unreal_report_matches_snapshot() {
    let (text, report) = imported_report(UNREAL);
    assert!(
        report
            .entries
            .iter()
            .any(|e| e.asset.starts_with("unreal:/Engine/")),
        "the bundle's /Engine references are listed"
    );
    insta::assert_snapshot!("m5_licenses_unreal_report", text);
}
