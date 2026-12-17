//! Translation units (D4, ADR-0123): `port/units/<id>.unit.ron`, one per script, with the
//! status, linked oracle suites and every change's actor.

use concordia_interchange::{
    ImportReport, IxError, IxScriptLanguage, IxScriptRef, ReportCategory, ReportEntry,
    ScriptBinding, Severity, SourceRef, UnitFile, UnitProgress, UnitStatus, UnitWriter,
};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::error::TranslateError;

/// One status change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct UnitEvent {
    /// Before.
    pub from: UnitStatus,
    /// After.
    pub to: UnitStatus,
    /// Who.
    pub actor: String,
    /// Why (required to reopen).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// A translation unit file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct TranslationUnit {
    /// The unit id (the script's path relative to the source root).
    pub id: String,
    /// The source language.
    pub language: IxScriptLanguage,
    /// The script, relative to the source root.
    pub source: String,
    /// Where translation stands.
    pub status: UnitStatus,
    /// The global name it runs under, if a singleton (Godot autoloads).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub singleton: Option<String>,
    /// The oracle suites that verify it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub oracle_suites: Vec<String>,
    /// Playtests (`.playtest.ron`) that verify it, e.g. a converted trace's (M5 5.12).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub playtests: Vec<String>,
    /// Status changes, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<UnitEvent>,
    /// The component the translation became and its entity fields; an import attaches it to
    /// every node carrying the script (M5 5.8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binding: Option<ScriptBinding>,
    /// Why the unit stops short of its next status (an engine gap, say); a status change clears
    /// it unless the same change gives a new one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Why the unit is excluded from the port; required when, and only when, it is `Excluded`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// The longest unit note, in characters.
pub const NOTE_MAX_CHARS: usize = 2000;

impl TranslationUnit {
    /// Reads a unit file (stubs written before `concordia-translate` read too).
    pub fn read(text: &str) -> Result<Self, TranslateError> {
        let unit: Self = concordia_scene::read_document(text)
            .map_err(|e| TranslateError::document("unit", e))?;
        unit.check()
            .map_err(|e| TranslateError::document(format!("unit {}", unit.id), e))?;
        Ok(unit)
    }

    /// Whether the exclusion reason fits the status: an excluded unit has one, others none.
    pub fn check(&self) -> Result<(), UnitError> {
        let has_reason = self.reason.as_deref().is_some_and(|r| !r.trim().is_empty());
        match (self.status == UnitStatus::Excluded, has_reason) {
            (true, false) => Err(UnitError::ExcludedWithoutReason),
            (false, true) => Err(UnitError::ReasonNotExcluded {
                status: self.status,
            }),
            _ => Ok(()),
        }
    }

    /// Its progress, as an import report reads it.
    pub fn progress(&self) -> UnitProgress {
        UnitProgress {
            status: self.status,
            reason: self.reason.clone(),
        }
    }

    /// Canonical RON.
    pub fn to_ron(&self) -> Result<String, TranslateError> {
        concordia_scene::write_document(self).map_err(|e| TranslateError::document("unit", e))
    }
}

/// Why a status change is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UnitError {
    /// The unit already has that status.
    #[error("the unit is already {status:?}")]
    Unchanged {
        /// The status.
        status: UnitStatus,
    },
    /// Backward without a reason.
    #[error("{from:?} → {to:?} goes back: reopen it with a reason")]
    Backward {
        /// Before.
        from: UnitStatus,
        /// After.
        to: UnitStatus,
    },
    /// A reason was given for a forward move.
    #[error("a reason reopens a unit; {from:?} → {to:?} goes forward")]
    ReopenForward {
        /// Before.
        from: UnitStatus,
        /// After.
        to: UnitStatus,
    },
    /// A note on a verified unit: there is no next status to stop short of.
    #[error("a verified unit has no next status to stop short of; it can't carry a note")]
    NoteOnVerified,
    /// An excluded unit without a reason.
    #[error("an excluded unit needs a reason (why it is not ported)")]
    ExcludedWithoutReason,
    /// An exclusion reason on a unit that isn't excluded.
    #[error("only an excluded unit carries a reason; this one is {status:?}")]
    ReasonNotExcluded {
        /// The status.
        status: UnitStatus,
    },
    /// A note too long to read.
    #[error("a unit note is at most {max} characters; this one has {chars}")]
    NoteTooLong {
        /// Its length.
        chars: usize,
        /// The limit.
        max: usize,
    },
}

/// Whether a unit at `status` can carry `note` (blank means none).
pub fn check_note(status: UnitStatus, note: &str) -> Result<(), UnitError> {
    if note.trim().is_empty() {
        return Ok(());
    }
    if status == UnitStatus::Verified {
        return Err(UnitError::NoteOnVerified);
    }
    let chars = note.chars().count();
    if chars > NOTE_MAX_CHARS {
        return Err(UnitError::NoteTooLong {
            chars,
            max: NOTE_MAX_CHARS,
        });
    }
    Ok(())
}

/// Whether `from → to` is allowed: forward freely, backward only with a reason.
pub fn check_transition(
    from: UnitStatus,
    to: UnitStatus,
    reason: Option<&str>,
) -> Result<(), UnitError> {
    let reason = reason.filter(|r| !r.trim().is_empty());
    if from == to {
        return Err(UnitError::Unchanged { status: to });
    }
    match (from, to) {
        (_, UnitStatus::Excluded) if reason.is_none() => {
            return Err(UnitError::ExcludedWithoutReason);
        }
        (_, UnitStatus::Excluded) => return Ok(()),
        (UnitStatus::Excluded, _) if reason.is_none() => {
            return Err(UnitError::Backward { from, to });
        }
        (UnitStatus::Excluded, _) => return Ok(()),
        _ => {}
    }
    match rank(to).cmp(&rank(from)) {
        std::cmp::Ordering::Equal => Err(UnitError::Unchanged { status: to }),
        std::cmp::Ordering::Greater if reason.is_some() => {
            Err(UnitError::ReopenForward { from, to })
        }
        std::cmp::Ordering::Greater => Ok(()),
        std::cmp::Ordering::Less if reason.is_some() => Ok(()),
        std::cmp::Ordering::Less => Err(UnitError::Backward { from, to }),
    }
}

/// A status's place in `untranslated → scaffolded → translated → verified`.
fn rank(s: UnitStatus) -> u8 {
    match s {
        UnitStatus::Untranslated => 0,
        UnitStatus::Scaffolded => 1,
        UnitStatus::Translated => 2,
        UnitStatus::Verified => 3,
        // Apart from the order: `check_transition` handles it first.
        UnitStatus::Excluded => u8::MAX,
    }
}

/// Writes [`TranslationUnit`]s for an import (`ImportModule::with_units`).
#[derive(Debug, Clone, Copy, Default)]
pub struct TranslateUnits;

impl UnitWriter for TranslateUnits {
    fn unit(&self, script: &IxScriptRef) -> Result<UnitFile, IxError> {
        let path = concordia_interchange::unit_path(&script.unit_id)?;
        let unit = TranslationUnit {
            id: script.unit_id.clone(),
            language: script.language,
            source: script.source_path.clone(),
            status: UnitStatus::Untranslated,
            singleton: script.singleton.clone(),
            oracle_suites: Vec::new(),
            playtests: Vec::new(),
            history: Vec::new(),
            binding: None,
            note: None,
            reason: None,
        };
        let text = unit.to_ron().map_err(|e| IxError::Write(e.to_string()))?;
        Ok(UnitFile { path, text })
    }

    fn progress(&self, text: &str) -> Option<UnitProgress> {
        TranslationUnit::read(text).ok().map(|u| u.progress())
    }

    fn binding(&self, text: &str) -> Result<Option<ScriptBinding>, IxError> {
        let unit = TranslationUnit::read(text).map_err(|e| IxError::Invalid {
            at: "translation unit".into(),
            problem: e.to_string(),
        })?;
        if let Some(b) = &unit.binding {
            crate::methods::check_binding(b).map_err(|problem| IxError::Invalid {
                at: format!("unit {} binding", unit.id),
                problem,
            })?;
        }
        Ok(unit.binding)
    }

    /// A Godot project's slice: the GDScripts reached from `scripts` (and the autoloads among
    /// them) through the dependency graph, each a unit; other sources keep `scripts` as they are.
    /// A file the scan can't read is left out of the graph, `Approximated` in `report`.
    fn slice(
        &self,
        source: &std::path::Path,
        scripts: Vec<IxScriptRef>,
        report: &mut ImportReport,
    ) -> Result<Vec<IxScriptRef>, IxError> {
        if !source.join("project.godot").is_file() {
            return Ok(scripts);
        }
        let invalid = |e: TranslateError| IxError::Invalid {
            at: "translation slice".into(),
            problem: e.to_string(),
        };
        let maps = crate::maps::Maps::builtin().map_err(invalid)?;
        let (project, unreadable) =
            crate::project::GodotProject::scan_tolerant(source, &maps.api).map_err(invalid)?;
        for file in unreadable {
            report.push(unreadable_entry(&file));
        }
        Ok(slice_of(&project, scripts))
    }
}

/// The report entry for a file the slice couldn't read: nothing it references is followed.
fn unreadable_entry(file: &crate::project::Unreadable) -> ReportEntry {
    let source_ref = SourceRef {
        file: format!("godot:{}", file.path),
        ..SourceRef::default()
    };
    ReportEntry::new(
        Severity::Approximated,
        ReportCategory::Script,
        source_ref,
        "translation_slice",
        format!(
            "the translation slice can't read the file, so the scripts only it reaches get no \
             unit: {}",
            file.problem
        ),
    )
}

/// `scripts` plus every `.gd` script the project graph reaches from them, sorted by unit id.
pub fn slice_of(
    project: &crate::project::GodotProject,
    scripts: Vec<IxScriptRef>,
) -> Vec<IxScriptRef> {
    let known: std::collections::BTreeSet<&str> =
        project.scripts().map(|(path, _)| path.as_str()).collect();
    let entries: Vec<String> = scripts
        .iter()
        .map(|s| format!("res://{}", s.source_path))
        .filter(|p| known.contains(p.as_str()))
        .collect();
    let manifest = crate::project::SliceManifest { entries };
    let reached = project
        .graph()
        .closure_scripts(&manifest)
        .unwrap_or_default();
    let mut out = scripts;
    for id in reached {
        if !out.iter().any(|s| s.unit_id == id) {
            out.push(IxScriptRef {
                unit_id: id.clone(),
                language: IxScriptLanguage::GdScript,
                source_path: id,
                field_values: std::collections::BTreeMap::new(),
                singleton: None,
            });
        }
    }
    out.sort_by(|a, b| a.unit_id.cmp(&b.unit_id));
    out
}
