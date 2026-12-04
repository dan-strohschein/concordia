//! The import report: stable keys and canonical order (M5 5.1).

mod common;

use common::*;
use concordia_interchange::*;

fn entry(object: &str, feature: &str, severity: Severity) -> ReportEntry {
    ReportEntry::new(
        severity,
        ReportCategory::Component,
        SourceRef {
            file: "level.tscn".into(),
            object: object.into(),
            property_path: "components[0]".into(),
        },
        feature,
        format!("{feature} on {object}"),
    )
}

/// A plan whose report holds entries from both the document and lowering.
fn plan_with_entries(entries: Vec<ReportEntry>) -> ImportPlan {
    let mut d = doc();
    d.report.entries = entries;
    d.scenes.push(scene(
        "level.tscn",
        vec![
            with(node("b", None), unknown("GPUParticles3D")),
            with(node("a", None), unknown("Path3D")),
        ],
    ));
    lower(&d, &opts("imported", std::path::Path::new("/nowhere"))).unwrap()
}

#[test]
fn report_entries_sorted_and_keys_stable() {
    let entries = vec![
        entry("z", "Unknown:Foo", Severity::Dropped),
        entry("a", "uv_transform", Severity::Approximated),
        entry("m", "Unknown:Bar", Severity::NeedsAgent),
        entry("a", "Unknown:Baz", Severity::Info),
    ];
    let mut shuffled = entries.clone();
    shuffled.reverse();
    shuffled.swap(0, 2);
    let first = plan_with_entries(entries);
    let second = plan_with_entries(shuffled);
    let path = "imported/import-report.ron";
    assert_eq!(text(&first, path), text(&second, path), "byte-identical");
    let objects: Vec<&str> = first
        .report
        .entries
        .iter()
        .map(|e| e.source_ref.object.as_str())
        .collect();
    let mut sorted = objects.clone();
    sorted.sort();
    assert_eq!(objects, sorted, "canonical order");
    let refs: Vec<&SourceRef> = first.report.entries.iter().map(|e| &e.source_ref).collect();
    assert!(refs.is_sorted(), "sorted by source ref first");
    assert!(first.report.summary.dropped + first.report.summary.needs_agent >= 3);
    // A key depends only on the category, source ref and feature.
    let a = entry("a", "uv_transform", Severity::Approximated);
    let mut b = entry("a", "uv_transform", Severity::Blocked);
    b.message = "another message".into();
    assert_eq!(a.key, b.key);
    assert_ne!(
        a.key,
        entry("b", "uv_transform", Severity::Approximated).key
    );
    assert_ne!(a.key, entry("a", "uv_set", Severity::Approximated).key);
    assert_eq!(a.key.len(), 16);
}

#[test]
fn report_key_stable_across_runs() {
    let key = entry_key(
        ReportCategory::Component,
        &SourceRef {
            file: "level.tscn".into(),
            object: "godot:level:/root/Fire".into(),
            property_path: "components[0]".into(),
        },
        "Unknown:GPUParticles3D",
    );
    // Pinned: changing the key scheme breaks every agent's work list. Bump the scheme's
    // version string only with a deliberate decision.
    assert_eq!(key, "a5869aed6a840854");
}

#[test]
fn report_drops_exact_duplicate_entries() {
    let twice = vec![
        entry("a", "Unknown:Foo", Severity::Dropped),
        entry("a", "Unknown:Foo", Severity::Dropped),
    ];
    let plan = plan_with_entries(twice);
    let same: Vec<_> = plan
        .report
        .entries
        .iter()
        .filter(|e| e.feature == "Unknown:Foo")
        .collect();
    assert_eq!(same.len(), 1, "{same:?}");
    assert_eq!(
        plan.report.summary.dropped as usize,
        plan.report
            .entries
            .iter()
            .filter(|e| e.severity == Severity::Dropped)
            .count()
    );
}
