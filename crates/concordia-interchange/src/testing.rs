//! Test helpers for importer suites.

use std::collections::BTreeSet;

use crate::lower::ImportPlan;
use crate::model::{IxDocument, IxNode};
use crate::report::{Severity, SourceRef};

/// Panics unless every component of every node and every material in `doc` was either mapped
/// or named by a report entry, and every dropped item's data is in provenance: lowering never
/// drops data silently.
pub fn assert_no_silent_drop(doc: &IxDocument, plan: &ImportPlan) {
    let covered: BTreeSet<&SourceRef> = plan.coverage.iter().map(|c| &c.source).collect();
    let mut missing = Vec::new();
    let mut check = |at: SourceRef| {
        if !covered.contains(&at) {
            missing.push(at);
        }
    };
    for s in &doc.scenes {
        node_components(s.id.as_str(), &s.nodes, &BTreeSet::new(), &mut check);
    }
    for p in &doc.prefabs {
        let removed: BTreeSet<&str> = p
            .removed_components
            .iter()
            .map(|r| r.target.as_str())
            .collect();
        node_components(p.id.as_str(), &p.nodes, &removed, &mut check);
    }
    for m in &doc.materials {
        check(SourceRef {
            file: String::new(),
            object: m.id.as_str().to_owned(),
            property_path: String::new(),
        });
    }
    assert!(
        missing.is_empty(),
        "silently dropped (neither mapped nor reported): {missing:#?}"
    );
    let kept: BTreeSet<&str> = plan
        .provenance
        .records
        .iter()
        .flat_map(|r| r.unmapped.iter().map(|u| u.report_key.as_str()))
        .collect();
    let lost: Vec<_> = plan
        .report
        .entries
        .iter()
        .filter(|e| {
            e.severity == Severity::Dropped && e.source_ref.property_path.starts_with("components[")
        })
        .filter(|e| !kept.contains(e.key.as_str()))
        .collect();
    assert!(
        lost.is_empty(),
        "dropped components missing from provenance: {lost:#?}"
    );
}

/// Checks each node's own components (indices shift only on nodes with removals, skipped).
fn node_components(
    container: &str,
    nodes: &[IxNode],
    removed: &BTreeSet<&str>,
    check: &mut impl FnMut(SourceRef),
) {
    for n in nodes.iter().filter(|n| !removed.contains(n.id.as_str())) {
        for i in 0..n.components.len() {
            check(SourceRef {
                file: container.to_owned(),
                object: n.id.as_str().to_owned(),
                property_path: format!("components[{i}]"),
            });
        }
    }
}
