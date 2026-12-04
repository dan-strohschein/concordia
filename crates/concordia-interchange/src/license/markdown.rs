//! `license-report.md`: the report for people, with each family's questions once at the end.

use std::fmt::Write as _;

use crate::license::implications::Implications;
use crate::license::model::{Evidence, LicenseEntry, LicenseOrigin, LicenseReport};

/// The report as Markdown, with the questions of every family it names.
#[must_use]
pub fn to_markdown(report: &LicenseReport, table: &Implications) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "# Licence report: {}\n", report.source);
    let _ = writeln!(out, "> {}\n", report.notice);
    let _ = writeln!(
        out,
        "Importer `{}`, {} entries.\n",
        report.importer, report.summary.entries
    );
    out.push_str("| Origin | Entries |\n|---|---|\n");
    for c in &report.summary.origins {
        let _ = writeln!(out, "| {} | {} |", c.origin, c.entries);
    }
    let (with, without): (Vec<&LicenseEntry>, Vec<&LicenseEntry>) =
        report.entries.iter().partition(|e| !e.evidence.is_empty());
    for e in with {
        write_entry(&mut out, e);
    }
    if !without.is_empty() {
        out.push_str("\n## Content with no evidence (origin unknown)\n\n");
        for e in without {
            let _ = writeln!(out, "- `{}`", e.asset);
        }
    }
    write_questions(&mut out, report, table);
    out
}

fn write_entry(out: &mut String, e: &LicenseEntry) {
    let _ = writeln!(out, "\n## `{}`\n", e.asset);
    let _ = writeln!(out, "- Origin: {}", origin_text(&e.origin));
    out.push_str("- Evidence:\n");
    for ev in &e.evidence {
        let _ = writeln!(out, "  - {}", evidence_text(ev));
    }
    let _ = writeln!(out, "- Questions: {}", e.implications.join(", "));
}

fn evidence_text(e: &Evidence) -> String {
    format!(
        "{:?} confidence, {:?}: {} (suggests {})",
        e.confidence,
        e.kind,
        e.detail,
        origin_text(&e.suggests)
    )
}

fn origin_text(o: &LicenseOrigin) -> String {
    match o {
        LicenseOrigin::UserDeclared { license } => format!("declared by you as {license:?}"),
        LicenseOrigin::FabOrMarketplace { hint } => format!("Fab or Marketplace ({hint})"),
        LicenseOrigin::EpicSampleOrStarter => "an Epic sample, template or starter pack".into(),
        LicenseOrigin::UnrealEngineContent => "Unreal Engine content".into(),
        LicenseOrigin::GodotAddon { name, license_file } => match license_file {
            Some(f) => format!("Godot addon {name:?} (licence file {f})"),
            None => format!("Godot addon {name:?} (no licence file found)"),
        },
        LicenseOrigin::GodotAssetLibrary {
            name,
            author,
            version,
        } => format!(
            "Godot plugin {name:?} (author {}, version {})",
            author.as_deref().unwrap_or("not given"),
            version.as_deref().unwrap_or("not given")
        ),
        LicenseOrigin::Unknown => "unknown".into(),
    }
}

fn write_questions(out: &mut String, report: &LicenseReport, table: &Implications) {
    out.push_str("\n## Questions to check\n");
    for family in LicenseOrigin::FAMILIES {
        let named = report
            .entries
            .iter()
            .any(|e| e.implications.iter().any(|f| f == family));
        let Some(imp) = table.family(family).filter(|_| named) else {
            continue;
        };
        let _ = writeln!(out, "\n### {family}\n\n_{}_\n", imp.notice);
        for q in &imp.questions {
            let _ = writeln!(out, "- {q}");
        }
        for l in &imp.links {
            let _ = writeln!(out, "- [{}]({})", l.title, l.url);
        }
    }
}
