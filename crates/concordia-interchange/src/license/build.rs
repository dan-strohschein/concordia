//! Builds the licence report from what a format found, the user's declarations and the
//! document's assets. Pure: reading files is the format's and the module's job.

use std::collections::BTreeMap;

use crate::error::IxError;
use crate::license::declarations::{DECLARATIONS_PATH, LicenseDeclaration, LicenseDeclarations};
use crate::license::implications::Implications;
use crate::license::model::{
    Confidence, Evidence, EvidenceKind, LICENSE_REPORT_VERSION, LicenseEntry, LicenseFinding,
    LicenseOrigin, LicenseReport, LicenseSummary, OriginCount,
};
use crate::model::IxAsset;
use crate::report::{ReportCategory, SourceRef, entry_key};

/// What the report is about: the format, the source label and the source's assets.
#[derive(Debug, Clone, Copy)]
pub struct LicenseSubject<'a> {
    /// The format's name, e.g. "godot".
    pub importer: &'a str,
    /// The source, as the import report names it.
    pub source: &'a str,
    /// The document's assets; each one no evidence covers is listed as `Unknown`.
    pub assets: &'a [IxAsset],
}

/// The report: one entry per subject with evidence, per declaration and per uncovered asset.
pub fn build_report(
    subject: LicenseSubject<'_>,
    findings: Vec<LicenseFinding>,
    declarations: &LicenseDeclarations,
) -> Result<LicenseReport, IxError> {
    let table = Implications::standard()?;
    let mut subjects: BTreeMap<String, Vec<Evidence>> = BTreeMap::new();
    for f in findings {
        if f.subject.trim().is_empty() {
            return Err(IxError::Invalid {
                at: "license evidence".into(),
                problem: format!("evidence {:?} has no subject", f.evidence.detail),
            });
        }
        subjects.entry(f.subject).or_default().push(f.evidence);
    }
    for d in &declarations.declare {
        declare(&mut subjects, d);
    }
    for asset in subject.assets {
        let id = asset.id.as_str();
        if !subjects.keys().any(|s| covers(s, id)) {
            subjects.insert(id.to_owned(), Vec::new());
        }
    }
    let entries: Vec<LicenseEntry> = subjects.into_iter().map(|(s, e)| entry(s, e)).collect();
    Ok(LicenseReport {
        schema_version: LICENSE_REPORT_VERSION.to_owned(),
        importer: subject.importer.to_owned(),
        source: subject.source.to_owned(),
        notice: table.notice.clone(),
        summary: summary(&entries),
        entries,
    })
}

/// Adds the declaration to every subject it covers, and as its own subject unless one matches it.
fn declare(subjects: &mut BTreeMap<String, Vec<Evidence>>, d: &LicenseDeclaration) {
    let evidence = declared(d);
    let mut exact = false;
    for (s, list) in subjects.iter_mut() {
        if covers(&d.path, s) {
            exact |= bare(s) == bare(&d.path);
            list.push(evidence.clone());
        }
    }
    if !exact {
        subjects
            .entry(d.path.clone())
            .or_default()
            .push(evidence);
    }
}

fn declared(d: &LicenseDeclaration) -> Evidence {
    let note = d
        .note
        .as_deref()
        .map(|n| format!("; note: {n}"))
        .unwrap_or_default();
    Evidence {
        kind: EvidenceKind::UserDeclaration,
        detail: format!(
            "declared in {DECLARATIONS_PATH} as {:?} (shown as written, not checked){note}",
            d.license
        ),
        confidence: Confidence::High,
        suggests: LicenseOrigin::UserDeclared {
            license: d.license.clone(),
        },
    }
}

fn entry(asset: String, mut evidence: Vec<Evidence>) -> LicenseEntry {
    evidence.sort_by(|a, b| {
        (a.confidence, a.kind, &a.detail, &a.suggests).cmp(&(
            b.confidence,
            b.kind,
            &b.detail,
            &b.suggests,
        ))
    });
    evidence.dedup();
    let kind = |k: EvidenceKind| evidence.iter().find(|e| e.kind == k);
    // Engine references are facts about the source, so they show over declarations.
    let origin = kind(EvidenceKind::EngineReference)
        .or_else(|| kind(EvidenceKind::UserDeclaration))
        .or_else(|| evidence.first())
        .map_or(LicenseOrigin::Unknown, |e| e.suggests.clone());
    let implications = LicenseOrigin::FAMILIES
        .iter()
        .filter(|f| origin.family() == **f || evidence.iter().any(|e| e.suggests.family() == **f))
        .map(|f| (*f).to_owned())
        .collect();
    let source_ref = SourceRef {
        file: asset.clone(),
        ..SourceRef::default()
    };
    LicenseEntry {
        key: entry_key(ReportCategory::Asset, &source_ref, "license"),
        asset,
        origin,
        evidence,
        implications,
    }
}

fn summary(entries: &[LicenseEntry]) -> LicenseSummary {
    let origins = LicenseOrigin::FAMILIES
        .iter()
        .filter_map(|f| {
            let n = entries.iter().filter(|e| e.origin.family() == *f).count();
            (n > 0).then(|| OriginCount {
                origin: (*f).to_owned(),
                entries: u32::try_from(n).unwrap_or(u32::MAX),
            })
        })
        .collect();
    LicenseSummary {
        entries: u32::try_from(entries.len()).unwrap_or(u32::MAX),
        origins,
    }
}

/// Whether `scope` (a file, or a folder ending with `/`) covers `target`, comparing bare paths.
fn covers(scope: &str, target: &str) -> bool {
    let (scope, target) = (bare(scope), bare(target));
    scope == target || (scope.ends_with('/') && target.starts_with(scope))
}

/// A path without its `<format>:` id prefix and `res://`: `godot:res://a/b` and `a/b` compare equal.
fn bare(path: &str) -> &str {
    let path = path.trim();
    let path = match path.split_once(':') {
        Some((scheme, rest))
            if !rest.starts_with("//") && scheme.chars().all(|c| c.is_ascii_alphanumeric()) =>
        {
            rest
        }
        _ => path,
    };
    path.strip_prefix("res://").unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_paths_drop_the_id_prefix_and_res_scheme() {
        assert_eq!(bare("godot:res://addons/x/"), "addons/x/");
        assert_eq!(bare("res://addons/x/"), "addons/x/");
        assert_eq!(bare("unreal:/Game/A.A"), "/Game/A.A");
        assert_eq!(bare("/Game/A.A"), "/Game/A.A");
        assert!(covers("res://addons/x/", "godot:res://addons/x/a.png"));
        assert!(!covers("res://addons/x", "godot:res://addons/xy/a.png"));
        assert!(covers("/Game/Pack/", "unreal:/Game/Pack/SM_A.SM_A"));
    }
}
