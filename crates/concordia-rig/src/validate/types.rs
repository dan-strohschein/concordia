//! The kinds of unit inputs and outputs, resolved through `Out` edges without looping on cycles.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value as Json};

use crate::format::{ControlValue, Input, Rig, Unit};
use crate::unit::{FieldType, PinType, UnitCatalog, UnitDescriptor, builtin};

/// Resolves kinds in one rig; each unit's type variable is computed once.
pub(crate) struct Types<'a> {
    rig: &'a Rig,
    units: &'a dyn UnitCatalog,
    vars: RefCell<BTreeMap<String, Option<ControlValue>>>,
    busy: RefCell<BTreeSet<String>>,
}

impl<'a> Types<'a> {
    pub(crate) fn new(rig: &'a Rig, units: &'a dyn UnitCatalog) -> Self {
        Self {
            rig,
            units,
            vars: RefCell::default(),
            busy: RefCell::default(),
        }
    }

    /// A unit's descriptor: built-in, or a registered custom unit.
    pub(crate) fn descriptor(&self, unit: &Unit) -> Option<Cow<'static, UnitDescriptor>> {
        match unit {
            Unit::Custom { unit, .. } => self.units.custom(unit).map(Cow::Owned),
            other => builtin(other.variant_name()).map(Cow::Borrowed),
        }
    }

    /// The kind an input carries (`None`: unknown, or on a cycle).
    pub(crate) fn input_kind(&self, input: &Input) -> Option<ControlValue> {
        match input {
            Input::Lit(value) => Some(value.kind()),
            Input::Param(name) => self.rig.params.get(name).map(|v| v.kind()),
            Input::Control(name) => self.rig.controls.get(name).map(|c| c.value),
            Input::Bone(_) => Some(ControlValue::Transform),
            Input::Out(unit, output) => self.output_kind(unit, output),
        }
    }

    /// The kind a unit's output carries.
    pub(crate) fn output_kind(&self, unit: &str, output: &str) -> Option<ControlValue> {
        let descriptor = self.descriptor(self.rig.units.get(unit)?)?;
        match descriptor.output(output)?.ty {
            PinType::Is(kind) => Some(kind),
            PinType::Var(_) => self.var_of(unit),
            PinType::OneOf(_) => None,
        }
    }

    /// The kind a unit's type variable is bound to: its first `Var` field of a known kind that
    /// fits the bound.
    pub(crate) fn var_of(&self, unit: &str) -> Option<ControlValue> {
        if let Some(known) = self.vars.borrow().get(unit) {
            return *known;
        }
        if !self.busy.borrow_mut().insert(unit.to_owned()) {
            return None;
        }
        let bound = self.bind_var(unit);
        self.busy.borrow_mut().remove(unit);
        self.vars.borrow_mut().insert(unit.to_owned(), bound);
        bound
    }

    fn bind_var(&self, name: &str) -> Option<ControlValue> {
        let unit = self.rig.units.get(name)?;
        let descriptor = self.descriptor(unit)?;
        let fields = fields(unit);
        descriptor.inputs.iter().find_map(|input| {
            let PinType::Var(bound) = pin_type(&input.ty)? else {
                return None;
            };
            self.field_kind(&input.ty, fields.get(&input.name)?)
                .filter(|k| bound.accepts(*k))
        })
    }

    /// The kind a field holds: an input's kind, or a named control's or parameter's.
    pub(crate) fn field_kind(&self, ty: &FieldType, value: &Json) -> Option<ControlValue> {
        match ty {
            FieldType::Pin { .. } => self.input_kind(&as_input(value)?),
            FieldType::Control(_) => self.rig.controls.get(value.as_str()?).map(|c| c.value),
            FieldType::Param(_) => self.rig.params.get(value.as_str()?).map(|v| v.kind()),
            _ => None,
        }
    }
}

/// The value type a field is checked against, for pins and named controls or parameters.
pub(crate) fn pin_type(ty: &FieldType) -> Option<PinType> {
    match ty {
        FieldType::Pin { ty, .. } | FieldType::Control(ty) | FieldType::Param(ty) => Some(*ty),
        _ => None,
    }
}

/// A unit's fields by name: a built-in's own fields, a custom unit's arguments.
pub(crate) fn fields(unit: &Unit) -> Map<String, Json> {
    let json = match unit {
        Unit::Custom { args, .. } => serde_json::to_value(args).ok(),
        other => serde_json::to_value(other)
            .ok()
            .and_then(|v| v.as_object()?.values().next().cloned()),
    };
    match json {
        Some(Json::Object(map)) => map,
        _ => Map::new(),
    }
}

/// A field's value as an input (`None`: absent or not an input).
pub(crate) fn as_input(value: &Json) -> Option<Input> {
    serde_json::from_value(value.clone()).ok()
}
