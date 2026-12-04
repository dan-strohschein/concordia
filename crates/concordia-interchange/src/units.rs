//! Translation units for a document's scripts (ADR-0123): one file per script, written with
//! the import but never overwritten, so the progress agents record on a unit survives
//! re-import. `concordia-translate` (M5 5.7) implements [`UnitWriter`] with its own format;
//! [`StubUnits`] writes a minimal stub until it is registered.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::error::IxError;
use crate::model::{IxScriptLanguage, IxScriptRef};

/// The folder unit files go under, project-relative.
pub const UNITS_DIR: &str = "port/units";

/// One unit file: where it goes and its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitFile {
    /// Project-relative path.
    pub path: String,
    /// Its text.
    pub text: String,
}

/// Writes the translation unit of a script.
pub trait UnitWriter: Send + Sync + std::fmt::Debug {
    /// The unit file for `script`.
    fn unit(&self, script: &IxScriptRef) -> Result<UnitFile, IxError>;
}

/// A unit's translation status (ADR-0123: `untranslated → scaffolded → translated → verified`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum UnitStatus {
    /// Nothing translated yet.
    Untranslated,
    /// Scaffolds (failing tests, a module skeleton) exist.
    Scaffolded,
    /// Translated; not yet verified against the oracle.
    Translated,
    /// Verified: oracles green with parity.
    Verified,
}

/// The stub unit file `StubUnits` writes: `port/units/<id>.unit.ron`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct UnitStub {
    /// The unit id (the script's path relative to the source root).
    pub id: String,
    /// The source language.
    pub language: IxScriptLanguage,
    /// The script, relative to the source root.
    pub source: String,
    /// Where translation stands.
    pub status: UnitStatus,
    /// The global name the project runs it under, if it is a singleton (Godot autoloads).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub singleton: Option<String>,
}

/// Writes [`UnitStub`]s until `concordia-translate` registers its own writer.
#[derive(Debug, Clone, Copy, Default)]
pub struct StubUnits;

impl UnitWriter for StubUnits {
    fn unit(&self, script: &IxScriptRef) -> Result<UnitFile, IxError> {
        let path = unit_path(&script.unit_id)?;
        let stub = UnitStub {
            id: script.unit_id.clone(),
            language: script.language,
            source: script.source_path.clone(),
            status: UnitStatus::Untranslated,
            singleton: script.singleton.clone(),
        };
        let text =
            concordia_scene::write_document(&stub).map_err(|e| IxError::Write(e.to_string()))?;
        Ok(UnitFile { path, text })
    }
}

/// `port/units/<id>.unit.ron`, if `id` is a safe relative path.
pub fn unit_path(id: &str) -> Result<String, IxError> {
    let path = format!("{UNITS_DIR}/{id}.unit.ron");
    concordia_command::check_document_path(&path).map_err(|e| IxError::Invalid {
        at: format!("unit {id}"),
        problem: e,
    })?;
    Ok(path)
}
