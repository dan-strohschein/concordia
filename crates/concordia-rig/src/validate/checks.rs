//! The rule checks behind `validate_with`, one method per part of the rig.

use std::collections::{BTreeMap, BTreeSet};

use concordia_core::suggest::did_you_mean;
use serde_json::Value as Json;

use super::types::{Types, as_input, fields};
use super::{BoneSet, RigDiagnostic, RigDiagnosticKind as Kind};
use crate::format::{Control, ControlValue, Input, Rig, Space, Unit, Value};
use crate::unit::{FieldType, InputDesc, PinType, UnitDescriptor};

/// How far a rotation literal's length may be from one.
const UNIT_LENGTH_TOLERANCE: f32 = 1e-3;

/// The events, by field name.
const EVENTS: [&str; 3] = ["setup", "forward", "backward"];

pub(super) struct Checker<'a> {
    pub(super) rig: &'a Rig,
    pub(super) bones: Option<&'a BoneSet>,
    pub(super) types: Types<'a>,
}

/// Where a unit's fields are: its variant's object, or a custom unit's `args`.
struct UnitAt<'a> {
    name: &'a str,
    unit: &'a Unit,
    at: String,
}

impl UnitAt<'_> {
    fn field(&self, field: &str) -> String {
        match self.unit {
            Unit::Custom { .. } => ptr(&ptr(&self.at, "args"), field),
            _ => ptr(&self.at, field),
        }
    }
}

impl Checker<'_> {
    /// Parameter, control and unit names follow ADR-0068's `[A-Za-z0-9_-]+`.
    pub(super) fn names(&self, out: &mut Vec<RigDiagnostic>) {
        let groups = [
            ("params", self.rig.params.keys().collect::<Vec<_>>()),
            ("controls", self.rig.controls.keys().collect()),
            ("units", self.rig.units.keys().collect()),
        ];
        for (group, names) in groups {
            for name in names {
                check_name(name, &ptr(&ptr("", group), name), out);
            }
        }
    }

    /// Parameter defaults are well-formed values.
    pub(super) fn params(&self, out: &mut Vec<RigDiagnostic>) {
        for (name, value) in &self.rig.params {
            check_value(value, &ptr("/params", name), out);
        }
    }

    /// Each control's space, initial value, limits and shape.
    pub(super) fn controls(&self, out: &mut Vec<RigDiagnostic>) {
        for (name, control) in &self.rig.controls {
            let at = ptr("/controls", name);
            self.space(&control.space, &ptr(&at, "space"), out);
            check_initial(name, control, &at, out);
            check_limits(name, control, &at, out);
            if let Some(shape) = &control.shape
                && shape.color.iter().any(|c| !(0.0..=1.0).contains(c))
            {
                out.push(
                    RigDiagnostic::new(
                        Kind::Range,
                        ptr(&ptr(&at, "shape"), "color"),
                        "a shape colour channel is outside 0..=1",
                    )
                    .suggesting(Some("use linear RGB values from 0 to 1".into())),
                );
            }
        }
    }

    fn space(&self, space: &Space, at: &str, out: &mut Vec<RigDiagnostic>) {
        match space {
            Space::Bone(bone) => self.bone(bone, &ptr(at, "Bone"), out),
            Space::Control(other) if !self.rig.controls.contains_key(other) => out.push(unknown(
                "control",
                other,
                self.rig.controls.keys().map(String::as_str),
                &ptr(at, "Control"),
            )),
            _ => {}
        }
    }

    /// Every unit against its descriptor: references, ranges and kinds.
    pub(super) fn units(&self, out: &mut Vec<RigDiagnostic>) {
        for (name, unit) in &self.rig.units {
            let here = UnitAt {
                name,
                unit,
                at: ptr(&ptr("/units", name), unit.variant_name()),
            };
            if let Unit::Custom { unit: custom, .. } = unit {
                check_custom_name(custom, &ptr(&here.at, "unit"), out);
            }
            let Some(descriptor) = self.types.descriptor(unit) else {
                out.push(
                    RigDiagnostic::new(
                        Kind::UnknownName,
                        ptr(&here.at, "unit"),
                        format!("no custom unit named `{}` is registered", unit.type_name()),
                    )
                    .suggesting(Some(
                        "register it with the rig module's custom units".into(),
                    )),
                );
                continue;
            };
            let values = fields(unit);
            self.unknown_args(&here, &descriptor, &values, out);
            for input in &descriptor.inputs {
                self.field(&here, input, values.get(&input.name), out);
            }
            self.kinds(&here, &descriptor, &values, out);
        }
    }

    /// A custom unit's arguments its descriptor doesn't declare.
    fn unknown_args(
        &self,
        here: &UnitAt<'_>,
        descriptor: &UnitDescriptor,
        values: &serde_json::Map<String, Json>,
        out: &mut Vec<RigDiagnostic>,
    ) {
        if !matches!(here.unit, Unit::Custom { .. }) {
            return;
        }
        let declared = || descriptor.inputs.iter().map(|i| i.name.as_str());
        for arg in values.keys().filter(|k| !declared().any(|d| d == *k)) {
            out.push(unknown("argument", arg, declared(), &here.field(arg)));
        }
    }

    /// One field's references, list lengths and literal ranges.
    fn field(
        &self,
        here: &UnitAt<'_>,
        input: &InputDesc,
        value: Option<&Json>,
        out: &mut Vec<RigDiagnostic>,
    ) {
        let at = here.field(&input.name);
        let Some(value) = value.filter(|v| !v.is_null()) else {
            if let FieldType::Pin {
                optional: false, ..
            } = input.ty
            {
                out.push(
                    RigDiagnostic::new(Kind::Schema, at, format!("missing input `{}`", input.name))
                        .suggesting(Some(format!("add `{}: ..`", input.name))),
                );
            }
            return;
        };
        match input.ty {
            FieldType::Pin { range, .. } => {
                if let Some(input_value) = as_input(value) {
                    self.input_refs(&input_value, &at, out);
                    check_range(&input_value, range, &at, out);
                }
            }
            FieldType::Bone => self.bone(value.as_str().unwrap_or_default(), &at, out),
            FieldType::Chain { min_len } => self.chain(value, min_len, &at, out),
            FieldType::Weights => self.weights(here, value, &at, out),
            FieldType::Control(ty) => self.named_control(here, &input.name, ty, value, &at, out),
            FieldType::Param(_) => {
                let name = value.as_str().unwrap_or_default();
                if !self.rig.params.contains_key(name) {
                    out.push(unknown(
                        "parameter",
                        name,
                        self.rig.params.keys().map(String::as_str),
                        &at,
                    ));
                }
            }
            FieldType::Setting => {}
        }
    }

    fn chain(&self, value: &Json, min_len: u32, at: &str, out: &mut Vec<RigDiagnostic>) {
        let bones = strings(value);
        for (i, bone) in bones.iter().enumerate() {
            self.bone(bone, &ptr(at, &i.to_string()), out);
        }
        if bones.len() < min_len as usize {
            out.push(RigDiagnostic::new(
                Kind::Range,
                at,
                format!(
                    "the chain has {} bone(s); it needs at least {min_len}",
                    bones.len()
                ),
            ));
        }
    }

    fn weights(&self, here: &UnitAt<'_>, value: &Json, at: &str, out: &mut Vec<RigDiagnostic>) {
        let weights: Vec<f64> = value
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Json::as_f64)
            .collect();
        let bones = fields(here.unit)
            .get("chain")
            .map(|c| strings(c).len())
            .unwrap_or_default();
        if weights.len() != bones {
            out.push(
                RigDiagnostic::new(
                    Kind::Range,
                    at,
                    format!("{} weight(s) for a chain of {bones} bone(s)", weights.len()),
                )
                .suggesting(Some("give one weight per chain bone".into())),
            );
        }
        for (i, w) in weights
            .iter()
            .enumerate()
            .filter(|(_, w)| !(0.0..=1.0).contains(*w))
        {
            out.push(RigDiagnostic::new(
                Kind::Range,
                ptr(at, &i.to_string()),
                format!("weight {w} is outside 0..=1"),
            ));
        }
    }

    /// A field naming a control: it must exist and, unless it binds the type variable, fit.
    fn named_control(
        &self,
        here: &UnitAt<'_>,
        field: &str,
        ty: PinType,
        value: &Json,
        at: &str,
        out: &mut Vec<RigDiagnostic>,
    ) {
        let name = value.as_str().unwrap_or_default();
        let Some(control) = self.rig.controls.get(name) else {
            out.push(unknown(
                "control",
                name,
                self.rig.controls.keys().map(String::as_str),
                at,
            ));
            return;
        };
        if !matches!(ty, PinType::Var(_)) && !ty.accepts(control.value, None) {
            out.push(
                RigDiagnostic::new(
                    Kind::WrongControlKind,
                    at,
                    format!(
                        "`{}` ({}) field `{field}` needs a {} control; `{name}` holds {:?}",
                        here.name,
                        here.unit.type_name(),
                        ty.describe(None),
                        control.value
                    ),
                )
                .suggesting(Some(format!("use a {} control", ty.describe(None)))),
            );
        }
    }

    /// Unknown names an input refers to.
    fn input_refs(&self, input: &Input, at: &str, out: &mut Vec<RigDiagnostic>) {
        let rig = self.rig;
        match input {
            Input::Lit(value) => check_value(value, at, out),
            Input::Param(name) if !rig.params.contains_key(name) => {
                out.push(unknown(
                    "parameter",
                    name,
                    rig.params.keys().map(String::as_str),
                    at,
                ));
            }
            Input::Control(name) if !rig.controls.contains_key(name) => {
                out.push(unknown(
                    "control",
                    name,
                    rig.controls.keys().map(String::as_str),
                    at,
                ));
            }
            Input::Bone(bone) => self.bone(bone, at, out),
            Input::Out(unit, output) => self.output_ref(unit, output, at, out),
            _ => {}
        }
    }

    fn output_ref(&self, unit: &str, output: &str, at: &str, out: &mut Vec<RigDiagnostic>) {
        let Some(target) = self.rig.units.get(unit) else {
            out.push(unknown(
                "unit",
                unit,
                self.rig.units.keys().map(String::as_str),
                at,
            ));
            return;
        };
        let Some(descriptor) = self.types.descriptor(target) else {
            return;
        };
        if descriptor.output(output).is_some() {
            return;
        }
        let outputs: Vec<&str> = descriptor.outputs.iter().map(|o| o.name.as_str()).collect();
        let suggestion = match (
            outputs.is_empty(),
            did_you_mean(output, outputs.iter().copied()).first(),
        ) {
            (true, _) => {
                format!("`{unit}` is a mutating unit with no outputs; list it in an event")
            }
            (false, Some(best)) => format!("did you mean `{best}`?"),
            (false, None) => format!("its outputs are {}", outputs.join(", ")),
        };
        out.push(
            RigDiagnostic::new(
                Kind::UnknownName,
                at,
                format!(
                    "unit `{unit}` ({}) has no output `{output}`",
                    target.type_name()
                ),
            )
            .suggesting(Some(suggestion)),
        );
    }

    /// Input kinds against the descriptor, with the unit's type variable bound.
    fn kinds(
        &self,
        here: &UnitAt<'_>,
        descriptor: &UnitDescriptor,
        values: &serde_json::Map<String, Json>,
        out: &mut Vec<RigDiagnostic>,
    ) {
        let var = self.types.var_of(here.name);
        for input in &descriptor.inputs {
            // Named controls are checked by kind in `named_control`; pins and parameters here.
            let checked = match input.ty {
                FieldType::Pin { ty, .. } | FieldType::Param(ty) => ty,
                FieldType::Control(ty @ PinType::Var(_)) => ty,
                _ => continue,
            };
            let Some(kind) = values
                .get(&input.name)
                .and_then(|v| self.types.field_kind(&input.ty, v))
            else {
                continue;
            };
            if checked.accepts(kind, var) {
                continue;
            }
            out.push(
                RigDiagnostic::new(
                    Kind::TypeMismatch,
                    here.field(&input.name),
                    format!(
                        "`{}` ({}) input `{}` expects {}, found {kind:?}",
                        here.name,
                        here.unit.type_name(),
                        input.name,
                        checked.describe(var)
                    ),
                )
                .suggesting(Some(format!("give it a {} value", checked.describe(var)))),
            );
        }
    }

    /// Event lists name mutating units, each at most once per event.
    pub(super) fn events(&self, out: &mut Vec<RigDiagnostic>) {
        let lists = [&self.rig.setup, &self.rig.forward, &self.rig.backward];
        for (event, list) in EVENTS.into_iter().zip(lists) {
            let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
            for (i, name) in list.iter().enumerate() {
                let at = ptr(&ptr("", event), &i.to_string());
                self.event_entry(event, name, &at, out);
                if let Some(first) = seen.get(name.as_str()) {
                    out.push(
                        RigDiagnostic::new(
                            Kind::DuplicateInEvent,
                            at,
                            format!("`{name}` is already listed at /{event}/{first}"),
                        )
                        .suggesting(Some("remove this entry; a unit runs once per event".into())),
                    );
                } else {
                    seen.insert(name, i);
                }
            }
        }
    }

    fn event_entry(&self, event: &str, name: &str, at: &str, out: &mut Vec<RigDiagnostic>) {
        let Some(unit) = self.rig.units.get(name) else {
            out.push(unknown(
                "unit",
                name,
                self.rig.units.keys().map(String::as_str),
                at,
            ));
            return;
        };
        if self.types.descriptor(unit).is_some_and(|d| d.is_pure()) {
            out.push(
                RigDiagnostic::new(
                    Kind::PureInEvent,
                    at,
                    format!(
                        "`{name}` is a pure unit ({}); units that use its outputs pull it",
                        unit.type_name()
                    ),
                )
                .suggesting(Some(format!("remove it from `{event}`"))),
            );
        }
    }

    /// Units whose outputs feed each other.
    pub(super) fn unit_cycles(&self, out: &mut Vec<RigDiagnostic>) {
        let graph: BTreeMap<&str, Vec<&str>> = self
            .rig
            .units
            .iter()
            .map(|(name, unit)| (name.as_str(), self.out_edges(unit)))
            .collect();
        for cycle in find_cycles(&graph) {
            out.push(
                RigDiagnostic::new(
                    Kind::Cycle,
                    ptr("/units", cycle[0]),
                    format!("pure units feed each other: {}", describe_cycle(&cycle)),
                )
                .suggesting(Some(
                    "break the cycle: read one of the values from a control or parameter".into(),
                )),
            );
        }
    }

    fn out_edges<'r>(&'r self, unit: &Unit) -> Vec<&'r str> {
        let units = &self.rig.units;
        fields(unit)
            .values()
            .filter_map(as_input)
            .filter_map(|input| match input {
                Input::Out(target, _) => units.get_key_value(&target),
                _ => None,
            })
            .filter(|(_, u)| self.types.descriptor(u).is_some_and(|d| d.is_pure()))
            .map(|(k, _)| k.as_str())
            .collect()
    }

    /// Controls in each other's space.
    pub(super) fn space_cycles(&self, out: &mut Vec<RigDiagnostic>) {
        let graph: BTreeMap<&str, Vec<&str>> = self
            .rig
            .controls
            .iter()
            .map(|(name, control)| {
                let parent = match &control.space {
                    Space::Control(p) => {
                        self.rig.controls.get_key_value(p).map(|(k, _)| k.as_str())
                    }
                    _ => None,
                };
                (name.as_str(), parent.into_iter().collect())
            })
            .collect();
        for cycle in find_cycles(&graph) {
            out.push(RigDiagnostic::new(
                Kind::Cycle,
                ptr(&ptr("/controls", cycle[0]), "space"),
                format!(
                    "controls are in each other's space: {}",
                    describe_cycle(&cycle)
                ),
            ));
        }
    }

    fn bone(&self, bone: &str, at: &str, out: &mut Vec<RigDiagnostic>) {
        let Some(bones) = self.bones else {
            return;
        };
        if bones.contains(bone) {
            return;
        }
        let near = did_you_mean(bone, bones.names())
            .first()
            .map(|b| format!("did you mean `{b}`?"));
        out.push(
            RigDiagnostic::new(
                Kind::MissingBone,
                at,
                format!("the skeleton has no bone `{bone}`"),
            )
            .suggesting(near),
        );
    }
}

/// An unknown name, with the nearest known one.
pub(crate) fn unknown<'a>(
    what: &str,
    name: &str,
    known: impl IntoIterator<Item = &'a str>,
    at: &str,
) -> RigDiagnostic {
    let near = did_you_mean(name, known)
        .first()
        .map(|n| format!("did you mean `{n}`?"));
    RigDiagnostic::new(Kind::UnknownName, at, format!("no {what} named `{name}`")).suggesting(near)
}

pub(crate) fn check_name(name: &str, at: &str, out: &mut Vec<RigDiagnostic>) {
    if is_valid_name(name) {
        return;
    }
    let fixed: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    out.push(
        RigDiagnostic::new(
            Kind::InvalidName,
            at,
            format!("`{name}` is not a valid name ([A-Za-z0-9_-]+)"),
        )
        .suggesting((!fixed.is_empty()).then(|| format!("rename it `{fixed}`"))),
    );
}

/// A unit, control, parameter or argument name: `[A-Za-z0-9_-]+`.
pub(crate) fn is_valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// A custom unit is `<module>/<name>`, both valid names.
/// A custom unit's name: `<module>/<name>`, each part a valid name.
pub(crate) fn is_custom_name(name: &str) -> bool {
    matches!(name.split_once('/'), Some((module, unit)) if is_valid_name(module) && is_valid_name(unit))
}

fn check_custom_name(name: &str, at: &str, out: &mut Vec<RigDiagnostic>) {
    if !is_custom_name(name) {
        out.push(
            RigDiagnostic::new(
                Kind::InvalidName,
                at,
                format!("`{name}` is not `<module>/<name>`"),
            )
            .suggesting(Some(
                "name it `<module>/<name>`, each part [A-Za-z0-9_-]+".into(),
            )),
        );
    }
}

/// Rotation literals are unit quaternions.
pub(crate) fn check_value(value: &Value, at: &str, out: &mut Vec<RigDiagnostic>) {
    let rotation = match value {
        Value::Rotation(q) => *q,
        Value::Transform(t) => t.rotation,
        _ => return,
    };
    if (rotation.length() - 1.0).abs() > UNIT_LENGTH_TOLERANCE {
        out.push(
            RigDiagnostic::new(
                Kind::Range,
                at,
                format!("rotation {rotation} is not unit length"),
            )
            .suggesting(Some("normalize the quaternion (x, y, z, w)".into())),
        );
    }
}

/// A literal `F32` within the unit's range.
fn check_range(
    input: &Input,
    range: Option<crate::unit::PinRange>,
    at: &str,
    out: &mut Vec<RigDiagnostic>,
) {
    let (Input::Lit(Value::F32(x)), Some(r)) = (input, range) else {
        return;
    };
    if !(r.min..=r.max).contains(x) {
        out.push(
            RigDiagnostic::new(
                Kind::Range,
                at,
                format!("{x} is outside [{}, {}]", r.min, r.max),
            )
            .suggesting(Some(format!("use a value from {} to {}", r.min, r.max))),
        );
    }
}

fn check_initial(name: &str, control: &Control, at: &str, out: &mut Vec<RigDiagnostic>) {
    let Some(initial) = &control.initial else {
        return;
    };
    let here = ptr(at, "initial");
    if initial.kind() != control.value {
        out.push(wrong_kind(name, control.value, initial.kind(), &here));
        return;
    }
    check_value(initial, &here, out);
}

fn check_limits(name: &str, control: &Control, at: &str, out: &mut Vec<RigDiagnostic>) {
    let Some(limits) = &control.limits else {
        return;
    };
    let here = ptr(at, "limits");
    if !matches!(control.value, ControlValue::F32 | ControlValue::Vec3) {
        out.push(
            RigDiagnostic::new(
                Kind::WrongControlKind,
                here,
                format!(
                    "limits apply to F32 and Vec3 controls; `{name}` holds {:?}",
                    control.value
                ),
            )
            .suggesting(Some("remove the limits".into())),
        );
        return;
    }
    let mut bad_kind = false;
    for (end, value) in [("min", &limits.min), ("max", &limits.max)] {
        if value.kind() != control.value {
            out.push(wrong_kind(
                name,
                control.value,
                value.kind(),
                &ptr(&here, end),
            ));
            bad_kind = true;
        }
    }
    if bad_kind {
        return;
    }
    let (lo, hi) = (components(&limits.min), components(&limits.max));
    if lo.iter().zip(&hi).any(|(l, h)| l > h) {
        out.push(RigDiagnostic::new(
            Kind::Range,
            here,
            "a limit's `min` is above its `max`",
        ));
        return;
    }
    if let Some(initial) = control.initial.filter(|v| v.kind() == control.value) {
        let v = components(&initial);
        if v.iter()
            .zip(lo.iter().zip(&hi))
            .any(|(x, (l, h))| x < l || x > h)
        {
            out.push(RigDiagnostic::new(
                Kind::Range,
                ptr(at, "initial"),
                "the initial value is outside the limits",
            ));
        }
    }
}

pub(crate) fn wrong_kind(
    name: &str,
    want: ControlValue,
    found: ControlValue,
    at: &str,
) -> RigDiagnostic {
    RigDiagnostic::new(
        Kind::WrongControlKind,
        at,
        format!("control `{name}` holds {want:?}, but this value is {found:?}"),
    )
    .suggesting(Some(format!("write a {want:?} value")))
}

/// The numbers of an `F32` or `Vec3` value.
fn components(value: &Value) -> Vec<f32> {
    match value {
        Value::F32(x) => vec![*x],
        Value::Vec3(v) => v.to_array().to_vec(),
        _ => Vec::new(),
    }
}

fn strings(value: &Json) -> Vec<&str> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Json::as_str)
        .collect()
}

/// Every cycle in `graph`, each once, starting at its smallest name, in name order.
fn find_cycles<'a>(graph: &BTreeMap<&'a str, Vec<&'a str>>) -> Vec<Vec<&'a str>> {
    let mut done = BTreeSet::new();
    let mut found = BTreeSet::new();
    for &start in graph.keys() {
        let mut stack = Vec::new();
        visit(start, graph, &mut stack, &mut done, &mut found);
    }
    found.into_iter().collect()
}

fn visit<'a>(
    node: &'a str,
    graph: &BTreeMap<&'a str, Vec<&'a str>>,
    stack: &mut Vec<&'a str>,
    done: &mut BTreeSet<&'a str>,
    found: &mut BTreeSet<Vec<&'a str>>,
) {
    if done.contains(node) {
        return;
    }
    if let Some(i) = stack.iter().position(|n| *n == node) {
        found.insert(rotate_to_smallest(&stack[i..]));
        return;
    }
    stack.push(node);
    let mut next: Vec<&str> = graph.get(node).cloned().unwrap_or_default();
    next.sort_unstable();
    next.dedup();
    for n in next {
        visit(n, graph, stack, done, found);
    }
    stack.pop();
    done.insert(node);
}

fn rotate_to_smallest<'a>(cycle: &[&'a str]) -> Vec<&'a str> {
    let first = (0..cycle.len()).min_by_key(|&i| cycle[i]).unwrap_or(0);
    cycle[first..]
        .iter()
        .chain(&cycle[..first])
        .copied()
        .collect()
}

fn describe_cycle(cycle: &[&str]) -> String {
    let mut names: Vec<&str> = cycle.to_vec();
    names.extend(cycle.first());
    names.join(" → ")
}

/// Appends an escaped RFC 6901 token to a pointer.
pub(crate) fn ptr(at: &str, token: &str) -> String {
    format!("{at}/{}", token.replace('~', "~0").replace('/', "~1"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_cycles_reports_each_cycle_once_from_its_smallest_name() {
        let graph: BTreeMap<&str, Vec<&str>> = [
            ("c", vec!["a"]),
            ("a", vec!["b"]),
            ("b", vec!["c"]),
            ("d", vec!["d"]),
            ("e", vec!["a"]),
        ]
        .into_iter()
        .collect();
        assert_eq!(find_cycles(&graph), vec![vec!["a", "b", "c"], vec!["d"]]);
    }
}
