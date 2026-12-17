//! Translation units for a document's scripts (ADR-0123): one file per script, written with
//! the import but never overwritten, so the progress agents record on a unit survives
//! re-import. `concordia-translate` (M5 5.7) implements [`UnitWriter`] with its own format;
//! [`StubUnits`] writes a minimal stub until it is registered.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::error::IxError;
use crate::model::{IxScriptLanguage, IxScriptRef};
use crate::report::Severity;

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

    /// The binding recorded in an existing unit file's `text`, if its script is translated and
    /// bound (M5 5.8); units without one, like stubs, have none.
    fn binding(&self, _text: &str) -> Result<Option<ScriptBinding>, IxError> {
        Ok(None)
    }

    /// The progress recorded in an existing unit file's `text`; `None` when unreadable or, by
    /// default, for every file (the report then treats the script as untranslated).
    fn progress(&self, _text: &str) -> Option<UnitProgress> {
        None
    }

    /// The scripts that need units: `scripts` and every script they reach in the source folder
    /// (M21 21.24: a translator follows `preload`, `class_name`, `extends` and autoloads); by
    /// default `scripts` alone. Files the slice can't read are entries in `report`, not errors.
    fn slice(
        &self,
        _source: &std::path::Path,
        scripts: Vec<IxScriptRef>,
        _report: &mut crate::report::ImportReport,
    ) -> Result<Vec<IxScriptRef>, IxError> {
        Ok(scripts)
    }
}

/// How a translated script attaches to the entities that carried it (M5 5.8): the component it
/// became, which takes the node's exported values by field name, and the fields that hold other
/// entities, each by node path from the scripted node (`Gem`, `../Door`) or an autoload
/// (`/root/GameState`), and the engine components it needs beside it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ScriptBinding {
    /// The registered component the script became (`<module>.<Type>`).
    pub component: String,
    /// Entity fields by name: the node path each resolves to.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub nodes: std::collections::BTreeMap<String, String>,
    /// Engine components the translation needs beside its own, by name, with their values over
    /// the defaults (e.g. `InputActions` watching the actions Godot's `Input` read).
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub with: std::collections::BTreeMap<String, serde_json::Value>,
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
    /// Deliberately not ported; the unit carries the reason (M21 21.63).
    Excluded,
}

/// Where a unit's translation stands, as an import report reads it (M21 21.63).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnitProgress {
    /// The unit's status.
    pub status: UnitStatus,
    /// Why it is excluded, if it is.
    pub reason: Option<String>,
}

impl UnitProgress {
    /// The severity and message of a script's report entries at this progress; `None` while
    /// translation is still agent work (untranslated or scaffolded).
    pub fn outcome(&self) -> Option<(Severity, String)> {
        match self.status {
            UnitStatus::Untranslated | UnitStatus::Scaffolded => None,
            UnitStatus::Translated | UnitStatus::Verified => Some((
                Severity::Info,
                format!("translated (unit status {:?})", self.status),
            )),
            UnitStatus::Excluded => Some((
                Severity::Dropped,
                format!(
                    "excluded from the port: {}",
                    self.reason.as_deref().unwrap_or("no reason given")
                ),
            )),
        }
    }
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
