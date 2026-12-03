//! The backward-coverage warning (12.5): controls the forward event uses that no unit in the
//! backward event writes, so a backward solve would leave them at their setup values.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value as Json};

use super::types::{Types, as_input, fields};
use super::{RigDiagnostic, RigDiagnosticKind};
use crate::format::{Input, Rig, Space, Unit};
use crate::unit::FieldType;

/// One warning per control the forward event reads and no backward unit writes, naming the
/// forward units that read it.
pub(super) fn not_written_backward(rig: &Rig, types: &Types<'_>) -> Vec<RigDiagnostic> {
    let written = written_by(rig, types, &rig.backward);
    readers(rig, types)
        .into_iter()
        .filter(|(control, _)| !written.contains(control))
        .map(|(control, units)| warning(rig, types, control, &units))
        .collect()
}

/// The controls the mutating units of `event` write.
fn written_by<'r>(rig: &'r Rig, types: &Types<'_>, event: &'r [String]) -> BTreeSet<&'r str> {
    let mut written = BTreeSet::new();
    for unit in event.iter().filter_map(|name| rig.units.get(name)) {
        let Some(descriptor) = types.descriptor(unit) else {
            continue;
        };
        if descriptor.is_pure() {
            continue;
        }
        let values = fields(unit);
        for input in &descriptor.inputs {
            if matches!(input.ty, FieldType::Control(_))
                && let Some(name) = values
                    .get(&input.name)
                    .and_then(Json::as_str)
                    .and_then(|n| control(rig, n))
            {
                written.insert(name);
            }
        }
    }
    written
}

/// Each control the forward event reads (through pure units and control spaces too), with the
/// listed forward units that read it, in event order.
fn readers<'r>(rig: &'r Rig, types: &Types<'_>) -> BTreeMap<&'r str, Vec<&'r str>> {
    let mut out: BTreeMap<&'r str, Vec<&'r str>> = BTreeMap::new();
    for (listed, unit) in rig
        .forward
        .iter()
        .filter_map(|n| rig.units.get_key_value(n))
    {
        let mut read = BTreeSet::new();
        let mut seen = BTreeSet::new();
        reads(rig, types, unit, false, &mut read, &mut seen);
        for control in with_spaces(rig, read) {
            let units = out.entry(control).or_default();
            if !units.contains(&listed.as_str()) {
                units.push(listed.as_str());
            }
        }
    }
    out
}

/// The controls `unit` reads: its control inputs, its control fields if it is pure (a pure unit
/// only reads), and what the pure units it takes outputs from read.
fn reads<'r>(
    rig: &'r Rig,
    types: &Types<'_>,
    unit: &Unit,
    pure: bool,
    read: &mut BTreeSet<&'r str>,
    seen: &mut BTreeSet<&'r str>,
) {
    let Some(descriptor) = types.descriptor(unit) else {
        return;
    };
    let values: Map<String, Json> = fields(unit);
    for input in &descriptor.inputs {
        let Some(value) = values.get(&input.name) else {
            continue;
        };
        match input.ty {
            FieldType::Pin { .. } => match as_input(value) {
                Some(Input::Control(name)) => read.extend(control(rig, &name)),
                Some(Input::Out(dep, _)) => {
                    if let Some((dep, unit)) = rig.units.get_key_value(&dep)
                        && seen.insert(dep.as_str())
                    {
                        reads(rig, types, unit, true, read, seen);
                    }
                }
                _ => {}
            },
            FieldType::Control(_) if pure => {
                read.extend(value.as_str().and_then(|n| control(rig, n)));
            }
            _ => {}
        }
    }
}

/// `name` as the rig's own key, if it is a control.
fn control<'r>(rig: &'r Rig, name: &str) -> Option<&'r str> {
    rig.controls.get_key_value(name).map(|(k, _)| k.as_str())
}

/// `read` plus every control their spaces sit in, transitively.
fn with_spaces<'r>(rig: &'r Rig, read: BTreeSet<&'r str>) -> BTreeSet<&'r str> {
    let mut all = BTreeSet::new();
    let mut todo: Vec<&'r str> = read.into_iter().collect();
    while let Some(name) = todo.pop() {
        if !all.insert(name) {
            continue;
        }
        if let Some(Space::Control(parent)) = rig.controls.get(name).map(|c| &c.space) {
            todo.extend(control(rig, parent));
        }
    }
    all
}

fn warning(rig: &Rig, types: &Types<'_>, control: &str, units: &[&str]) -> RigDiagnostic {
    let named = units
        .iter()
        .map(|u| format!("`{u}`"))
        .collect::<Vec<_>>()
        .join(", ");
    let invertible = units.iter().any(|u| {
        rig.units
            .get(*u)
            .and_then(|unit| types.descriptor(unit))
            .is_some_and(|d| d.invertible)
    });
    let fix = if invertible {
        format!(
            "add a unit to `backward` that writes it, such as SetControlFromBone(control: \"{control}\", bone: …)"
        )
    } else {
        format!(
            "add a unit to `backward` that writes it; {named} is not invertible, so backward can only approximate `{control}`"
        )
    };
    RigDiagnostic::new(
        RigDiagnosticKind::NotWrittenBackward,
        format!("/controls/{}", pointer_token(control)),
        format!(
            "control `{control}` drives the forward event ({named}) but no unit in `backward` writes it, so a backward solve leaves it at its setup value"
        ),
    )
    .suggesting(Some(fix))
}

/// `token` escaped for a JSON Pointer.
fn pointer_token(token: &str) -> String {
    token.replace('~', "~0").replace('/', "~1")
}
