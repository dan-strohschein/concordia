//! Structured rig edits (12.9): what `rig.apply` does to a rig, all or nothing.

use std::borrow::Cow;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};
use serde_json::Value as Json;

use crate::format::{Control, Input, Rig, Unit, Value};
use crate::program::RigEvent;
use crate::unit::{FieldType, UnitCatalog, UnitDescriptor, builtin};
use crate::validate::{RigDiagnostic, RigDiagnosticKind as Kind, ptr, unknown};

/// One of a rig's event lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum EventName {
    /// Run once when the rig binds.
    Setup,
    /// Run every evaluation (controls → bones).
    #[default]
    Forward,
    /// Bones → controls.
    Backward,
}

impl EventName {
    /// The program event it names.
    pub fn event(self) -> RigEvent {
        match self {
            Self::Setup => RigEvent::Setup,
            Self::Forward => RigEvent::Forward,
            Self::Backward => RigEvent::Backward,
        }
    }

    fn list_mut(self, rig: &mut Rig) -> &mut Vec<String> {
        match self {
            Self::Setup => &mut rig.setup,
            Self::Forward => &mut rig.forward,
            Self::Backward => &mut rig.backward,
        }
    }
}

/// One structured edit of a rig.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum RigEdit {
    /// Adds unit `name` (the name must be free).
    AddUnit {
        /// The new unit's name.
        name: String,
        /// The unit, e.g. `{"TwoBoneIk": {...}}`.
        unit: Unit,
    },
    /// Removes unit `name` and its entries in the event lists.
    RemoveUnit {
        /// The unit's name.
        name: String,
    },
    /// Replaces unit `name` (it must exist).
    ReplaceUnit {
        /// The unit's name.
        name: String,
        /// Its new definition.
        unit: Unit,
    },
    /// Sets one input of a unit (a field the unit's descriptor lists as a pin).
    SetInput {
        /// The unit's name.
        unit: String,
        /// The input's name, e.g. "weight".
        input: String,
        /// Where it takes its value from, e.g. `{"Control": "foot_l_ik"}`.
        value: Input,
    },
    /// Adds control `name` (the name must be free).
    AddControl {
        /// The new control's name.
        name: String,
        /// The control.
        control: Control,
    },
    /// Removes control `name`.
    RemoveControl {
        /// The control's name.
        name: String,
    },
    /// Replaces control `name` (it must exist).
    ReplaceControl {
        /// The control's name.
        name: String,
        /// Its new definition.
        control: Control,
    },
    /// Sets an event's units, in order.
    SetEvent {
        /// The event list.
        event: EventName,
        /// Mutating units, in the order they run.
        units: Vec<String>,
    },
    /// Adds parameter `name` or changes its default.
    SetParam {
        /// The parameter's name.
        name: String,
        /// Its default value.
        value: Value,
    },
    /// Removes parameter `name`.
    RemoveParam {
        /// The parameter's name.
        name: String,
    },
}

/// Applies `edits` to `rig` in order, all or nothing: on any refused edit `rig` is unchanged and
/// every refusal comes back (each message names its edit). Edits that leave references broken
/// apply; validation reports those.
pub fn apply_edits(
    rig: &mut Rig,
    edits: &[RigEdit],
    units: &dyn UnitCatalog,
) -> Result<(), Vec<RigDiagnostic>> {
    let mut next = rig.clone();
    let mut refused = Vec::new();
    for (i, edit) in edits.iter().enumerate() {
        if let Err(d) = apply_one(&mut next, edit, units) {
            refused.push(RigDiagnostic {
                message: format!("edit {i} ({}): {}", edit.variant(), d.message),
                ..d
            });
        }
    }
    match refused.is_empty() {
        true => {
            *rig = next;
            Ok(())
        }
        false => Err(refused),
    }
}

impl RigEdit {
    /// The edit's variant name.
    fn variant(&self) -> &'static str {
        match self {
            Self::AddUnit { .. } => "AddUnit",
            Self::RemoveUnit { .. } => "RemoveUnit",
            Self::ReplaceUnit { .. } => "ReplaceUnit",
            Self::SetInput { .. } => "SetInput",
            Self::AddControl { .. } => "AddControl",
            Self::RemoveControl { .. } => "RemoveControl",
            Self::ReplaceControl { .. } => "ReplaceControl",
            Self::SetEvent { .. } => "SetEvent",
            Self::SetParam { .. } => "SetParam",
            Self::RemoveParam { .. } => "RemoveParam",
        }
    }
}

fn apply_one(rig: &mut Rig, edit: &RigEdit, units: &dyn UnitCatalog) -> Result<(), RigDiagnostic> {
    match edit {
        RigEdit::AddUnit { name, unit } => {
            free(rig.units.contains_key(name), "unit", name, "/units")?;
            rig.units.insert(name.clone(), unit.clone());
        }
        RigEdit::RemoveUnit { name } => {
            existing(&rig.units, "unit", name, "/units")?;
            rig.units.remove(name);
            for event in [EventName::Setup, EventName::Forward, EventName::Backward] {
                event.list_mut(rig).retain(|u| u != name);
            }
        }
        RigEdit::ReplaceUnit { name, unit } => {
            existing(&rig.units, "unit", name, "/units")?;
            rig.units.insert(name.clone(), unit.clone());
        }
        RigEdit::SetInput { unit, input, value } => set_input(rig, unit, input, value, units)?,
        RigEdit::AddControl { name, control } => {
            free(
                rig.controls.contains_key(name),
                "control",
                name,
                "/controls",
            )?;
            rig.controls.insert(name.clone(), control.clone());
        }
        RigEdit::RemoveControl { name } => {
            existing(&rig.controls, "control", name, "/controls")?;
            rig.controls.remove(name);
        }
        RigEdit::ReplaceControl { name, control } => {
            existing(&rig.controls, "control", name, "/controls")?;
            rig.controls.insert(name.clone(), control.clone());
        }
        RigEdit::SetEvent { event, units } => *event.list_mut(rig) = units.clone(),
        RigEdit::SetParam { name, value } => {
            rig.params.insert(name.clone(), *value);
        }
        RigEdit::RemoveParam { name } => {
            existing(&rig.params, "parameter", name, "/params")?;
            rig.params.remove(name);
        }
    }
    Ok(())
}

/// Refuses a name that is already taken.
fn free(taken: bool, what: &str, name: &str, at: &str) -> Result<(), RigDiagnostic> {
    match taken {
        false => Ok(()),
        true => Err(RigDiagnostic::new(
            Kind::Edit,
            ptr(at, name),
            format!("a {what} named `{name}` already exists"),
        )
        .suggesting(Some(format!(
            "pick another name, or use Replace{} to change it",
            capitalized(what)
        )))),
    }
}

/// Refuses a name that doesn't exist, suggesting the nearest.
fn existing<T>(
    map: &std::collections::BTreeMap<String, T>,
    what: &str,
    name: &str,
    at: &str,
) -> Result<(), RigDiagnostic> {
    match map.contains_key(name) {
        true => Ok(()),
        false => Err(unknown(
            what,
            name,
            map.keys().map(String::as_str),
            &ptr(at, name),
        )),
    }
}

fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    chars
        .next()
        .map(|c| c.to_ascii_uppercase().to_string() + chars.as_str())
        .unwrap_or_default()
}

/// Sets input `input` of unit `name` to `value`.
fn set_input(
    rig: &mut Rig,
    name: &str,
    input: &str,
    value: &Input,
    units: &dyn UnitCatalog,
) -> Result<(), RigDiagnostic> {
    existing(&rig.units, "unit", name, "/units")?;
    let unit = rig.units.get_mut(name).ok_or_else(|| {
        RigDiagnostic::new(Kind::UnknownName, ptr("/units", name), "no such unit")
    })?;
    let at = ptr(&ptr("/units", name), unit.variant_name());
    let descriptor = descriptor(unit, units).ok_or_else(|| {
        RigDiagnostic::new(
            Kind::UnknownName,
            ptr(&at, "unit"),
            format!("no custom unit named `{}` is registered", unit.type_name()),
        )
    })?;
    check_pin(&descriptor, input, &at)?;
    match unit {
        Unit::Custom { args, .. } => {
            args.insert(input.to_owned(), value.clone());
            Ok(())
        }
        builtin_unit => set_field(builtin_unit, input, value, &ptr(&at, input)),
    }
}

/// A unit's descriptor: built-in, or a registered custom unit.
fn descriptor(unit: &Unit, units: &dyn UnitCatalog) -> Option<Cow<'static, UnitDescriptor>> {
    match unit {
        Unit::Custom { unit, .. } => units.custom(unit).map(Cow::Owned),
        other => builtin(other.variant_name()).map(Cow::Borrowed),
    }
}

/// Refuses `input` unless the descriptor lists it as a pin.
fn check_pin(descriptor: &UnitDescriptor, input: &str, at: &str) -> Result<(), RigDiagnostic> {
    let is_pin = |ty: &FieldType| matches!(ty, FieldType::Pin { .. });
    match descriptor.input(input) {
        Some(field) if is_pin(&field.ty) => Ok(()),
        Some(_) => Err(RigDiagnostic::new(
            Kind::Edit,
            ptr(at, input),
            format!(
                "`{input}` of {} is a setting, not an input",
                descriptor.name
            ),
        )
        .suggesting(Some("change it with ReplaceUnit".into()))),
        None => Err(unknown(
            &format!("input of {}", descriptor.name),
            input,
            descriptor
                .inputs
                .iter()
                .filter(|f| is_pin(&f.ty))
                .map(|f| f.name.as_str()),
            &ptr(at, input),
        )),
    }
}

/// Sets field `field` of a built-in unit through its serialized form.
fn set_field(unit: &mut Unit, field: &str, value: &Input, at: &str) -> Result<(), RigDiagnostic> {
    let schema = |e: serde_json::Error| RigDiagnostic::new(Kind::Schema, at, e.to_string());
    let mut json = serde_json::to_value(&*unit).map_err(schema)?;
    let fields = json
        .as_object_mut()
        .and_then(|o| o.values_mut().next())
        .and_then(Json::as_object_mut)
        .ok_or_else(|| RigDiagnostic::new(Kind::Schema, at, "the unit has no fields"))?;
    fields.insert(
        field.to_owned(),
        serde_json::to_value(value).map_err(schema)?,
    );
    *unit = serde_json::from_value(json).map_err(schema)?;
    Ok(())
}
