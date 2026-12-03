//! Rig diagnostics (12.1): every problem in a rig is collected, each with a JSON Pointer and a fix.

use std::collections::BTreeSet;

use concordia_reflect::{Reflect, ReflectError, validate_json_all};
use concordia_scene::SceneError;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::format::Rig;
use crate::unit::{BuiltinUnits, UnitCatalog};

mod backward;
mod checks;
pub(crate) mod types;

use checks::Checker;
pub(crate) use checks::{
    check_name, check_value, is_custom_name, is_valid_name, ptr, unknown, wrong_kind,
};
use types::Types;

/// What kind of problem a diagnostic reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum RigDiagnosticKind {
    /// The file's syntax, fields, types or reflected ranges.
    Schema,
    /// A name outside `[A-Za-z0-9_-]+`.
    InvalidName,
    /// A unit, control, parameter or output that doesn't exist.
    UnknownName,
    /// A bone the skeleton doesn't have.
    MissingBone,
    /// An input whose kind doesn't fit the unit's descriptor.
    TypeMismatch,
    /// A control or value of the wrong kind for where it is used.
    WrongControlKind,
    /// A pure unit listed in an event (pure units are pulled, not listed).
    PureInEvent,
    /// A unit listed twice in one event.
    DuplicateInEvent,
    /// Pure units whose outputs feed each other, or controls in each other's space.
    Cycle,
    /// A literal outside the range the unit allows, or a malformed list.
    Range,
    /// A warning (12.5): a control the forward event uses that no backward unit writes.
    NotWrittenBackward,
    /// A `rig.apply` edit that can't apply (a name already taken, or a field that isn't an input).
    Edit,
}

/// One problem in a rig: where (a JSON Pointer), what, and how to fix it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub struct RigDiagnostic {
    /// The check that found it.
    pub kind: RigDiagnosticKind,
    /// RFC 6901 JSON Pointer to the offending value (`""` is the root).
    pub path: String,
    /// What is wrong.
    pub message: String,
    /// How to fix it, when there is a likely fix.
    pub suggestion: Option<String>,
}

impl RigDiagnostic {
    /// A diagnostic with no suggestion.
    pub fn new(
        kind: RigDiagnosticKind,
        path: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            kind,
            path: path.into(),
            message: message.into(),
            suggestion: None,
        }
    }

    /// The same diagnostic with `suggestion`.
    pub fn suggesting(mut self, suggestion: Option<String>) -> Self {
        self.suggestion = suggestion;
        self
    }
}

/// A skeleton's bone names, which a rig is checked against.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BoneSet(BTreeSet<String>);

impl BoneSet {
    /// The bones named `names`.
    pub fn new<S: Into<String>>(names: impl IntoIterator<Item = S>) -> Self {
        Self(names.into_iter().map(Into::into).collect())
    }

    /// Whether it has bone `name`.
    pub fn contains(&self, name: &str) -> bool {
        self.0.contains(name)
    }

    /// Every bone name, sorted.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(String::as_str)
    }
}

/// Every structural problem in `rig`, with built-in units only and no skeleton.
pub fn validate(rig: &Rig) -> Vec<RigDiagnostic> {
    validate_with(rig, None, &BuiltinUnits)
}

/// Every problem in `rig`, sorted by path: names, references, types, events, cycles and ranges,
/// and its bones against `bones` when given; custom units resolve through `units`.
pub fn validate_with(
    rig: &Rig,
    bones: Option<&BoneSet>,
    units: &dyn UnitCatalog,
) -> Vec<RigDiagnostic> {
    let checker = Checker {
        rig,
        bones,
        types: Types::new(rig, units),
    };
    let mut out = Vec::new();
    checker.names(&mut out);
    checker.params(&mut out);
    checker.controls(&mut out);
    checker.units(&mut out);
    checker.events(&mut out);
    checker.unit_cycles(&mut out);
    checker.space_cycles(&mut out);
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// Warnings that don't make `rig` invalid (12.5): each control the forward event uses that no
/// unit in the backward event writes, sorted by path.
pub fn warnings(rig: &Rig, units: &dyn UnitCatalog) -> Vec<RigDiagnostic> {
    let mut out = backward::not_written_backward(rig, &Types::new(rig, units));
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// Reads `.rig.ron` text into a rig valid against `bones` and `units`, or every problem found.
pub fn read_rig_with(
    text: &str,
    bones: Option<&BoneSet>,
    units: &dyn UnitCatalog,
) -> Result<Rig, Vec<RigDiagnostic>> {
    read_checked(text, |rig| validate_with(rig, bones, units))
}

/// Reads text into a rig-crate model (shape problems all at once), then runs `check` over it.
pub(crate) fn read_checked<T: Reflect + DeserializeOwned>(
    text: &str,
    check: impl FnOnce(&T) -> Vec<RigDiagnostic>,
) -> Result<T, Vec<RigDiagnostic>> {
    let json = concordia_scene::document_json::<T>(text).map_err(|e| vec![from_scene(&e)])?;
    let shape: Vec<_> = validate_json_all(&json, T::type_info())
        .iter()
        .map(from_reflect)
        .collect();
    if !shape.is_empty() {
        return Err(shape);
    }
    let model: T = serde_json::from_value(json).map_err(|e| {
        vec![RigDiagnostic::new(
            RigDiagnosticKind::Schema,
            "",
            format!("{}: {e}", T::type_info().name),
        )]
    })?;
    match check(&model) {
        problems if problems.is_empty() => Ok(model),
        problems => Err(problems),
    }
}

fn from_reflect(e: &ReflectError) -> RigDiagnostic {
    RigDiagnostic::new(RigDiagnosticKind::Schema, e.path(), e.problem()).suggesting(e.fix())
}

fn from_scene(e: &SceneError) -> RigDiagnostic {
    let path = match e {
        SceneError::InvalidValue { pointer, .. } => pointer.clone(),
        _ => String::new(),
    };
    RigDiagnostic::new(RigDiagnosticKind::Schema, path, e.to_string())
}
