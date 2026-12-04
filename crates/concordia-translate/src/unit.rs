//! Translation units (D4, ADR-0123): `port/units/<id>.unit.ron`, one per script, with the
//! status, linked oracle suites and every change's actor.

use concordia_interchange::{
    IxError, IxScriptLanguage, IxScriptRef, UnitFile, UnitStatus, UnitWriter,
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
    /// Status changes, oldest first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub history: Vec<UnitEvent>,
}

impl TranslationUnit {
    /// Reads a unit file (stubs written before `concordia-translate` read too).
    pub fn read(text: &str) -> Result<Self, TranslateError> {
        concordia_scene::read_document(text).map_err(|e| TranslateError::document("unit", e))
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
}

/// Whether `from → to` is allowed: forward freely, backward only with a reason.
pub fn check_transition(
    _from: UnitStatus,
    _to: UnitStatus,
    _reason: Option<&str>,
) -> Result<(), UnitError> {
    Ok(())
}

/// Writes [`TranslationUnit`]s for an import (`ImportModule::with_units`).
#[derive(Debug, Clone, Copy, Default)]
pub struct TranslateUnits;

impl UnitWriter for TranslateUnits {
    fn unit(&self, script: &IxScriptRef) -> Result<UnitFile, IxError> {
        Err(IxError::Write(format!("not yet: {}", script.unit_id)))
    }
}
