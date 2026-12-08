//! Control channel names: `"<control>.<field>[.<axis>]"` (`foot_l_ik.translation.y`,
//! `blink.value`).

use std::fmt;

/// A control field a channel keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ControlField {
    /// Translation (needs an axis).
    Translation,
    /// Rotation, Euler degrees in the control's order (needs an axis).
    Rotation,
    /// Scale (needs an axis).
    Scale,
    /// A number, flag or vector control's value (an axis for vectors).
    Value,
}

/// An axis of a vector field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Axis {
    /// X.
    X,
    /// Y.
    Y,
    /// Z.
    Z,
}

/// A parsed channel name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ChannelName {
    /// The control.
    pub control: String,
    /// The field.
    pub field: ControlField,
    /// The axis, for vector fields.
    pub axis: Option<Axis>,
}

/// Field names, as written.
pub(crate) const FIELDS: [&str; 4] = ["translation", "rotation", "scale", "value"];
const AXES: [&str; 3] = ["x", "y", "z"];

/// Why a channel name doesn't parse: what is wrong, and the corrected name when one is likely.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct ChannelNameError {
    /// What is wrong.
    pub message: String,
    /// The likely intended name.
    pub suggestion: Option<String>,
}

impl ChannelName {
    /// Parses `"<control>.<field>[.<axis>]"`; transform fields need an axis.
    pub fn parse(name: &str) -> Result<Self, ChannelNameError> {
        let parts: Vec<&str> = name.split('.').collect();
        let (control, field, axis) = match parts.as_slice() {
            [c, f] => (*c, *f, None),
            [c, f, a] => (*c, *f, Some(*a)),
            _ => return Err(error(name, "is not `<control>.<field>[.<axis>]`", None)),
        };
        if !valid_control(control) {
            return Err(error(name, "names a control outside [A-Za-z0-9_-]+", None));
        }
        let field = parse_field(field).ok_or_else(|| {
            let fix = nearest(field, &FIELDS).map(|f| rejoin(control, f, axis));
            error(
                name,
                &format!("has no field {field:?} (one of {FIELDS:?})"),
                fix,
            )
        })?;
        let axis = parse_axis(axis).map_err(|a| {
            let fix = nearest(a, &AXES).map(|x| rejoin(control, field_name(field), Some(x)));
            error(name, &format!("has no axis {a:?} (one of x, y, z)"), fix)
        })?;
        if axis.is_none() && field != ControlField::Value {
            let fix = Some(rejoin(control, field_name(field), Some("x")));
            return Err(error(
                name,
                "needs an axis (x, y or z) for a transform field",
                fix,
            ));
        }
        Ok(Self {
            control: control.to_owned(),
            field,
            axis,
        })
    }
}

impl fmt::Display for ChannelName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let axis = self.axis.map(|a| AXES[a as usize]);
        f.write_str(&rejoin(&self.control, field_name(self.field), axis))
    }
}

fn error(name: &str, problem: &str, suggestion: Option<String>) -> ChannelNameError {
    ChannelNameError {
        message: format!("channel {name:?} {problem}"),
        suggestion,
    }
}

/// Whether `name` is a non-empty `[A-Za-z0-9_-]+` control name.
fn valid_control(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn parse_field(field: &str) -> Option<ControlField> {
    match field {
        "translation" => Some(ControlField::Translation),
        "rotation" => Some(ControlField::Rotation),
        "scale" => Some(ControlField::Scale),
        "value" => Some(ControlField::Value),
        _ => None,
    }
}

fn field_name(field: ControlField) -> &'static str {
    FIELDS[field as usize]
}

fn parse_axis(axis: Option<&str>) -> Result<Option<Axis>, &str> {
    match axis {
        None => Ok(None),
        Some("x") => Ok(Some(Axis::X)),
        Some("y") => Ok(Some(Axis::Y)),
        Some("z") => Ok(Some(Axis::Z)),
        Some(other) => Err(other),
    }
}

fn nearest<'a>(input: &str, options: &[&'a str]) -> Option<&'a str> {
    concordia_core::suggest::did_you_mean(input, options.iter().copied())
        .first()
        .copied()
}

fn rejoin(control: &str, field: &str, axis: Option<&str>) -> String {
    match axis {
        Some(a) => format!("{control}.{field}.{a}"),
        None => format!("{control}.{field}"),
    }
}

/// A parsed layer channel name: `"<bone>.<translation|rotation|scale>.<x|y|z>"` (the bone may
/// hold dots; the last two parts are the part and axis).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LayerChannel {
    /// The bone.
    pub bone: String,
    /// The part: translation, rotation (Euler degrees) or scale.
    pub part: ControlField,
    /// The axis.
    pub axis: Axis,
}

impl LayerChannel {
    /// Parses `"<bone>.<part>.<axis>"`.
    pub fn parse(name: &str) -> Result<Self, String> {
        let shape =
            || format!("layer {name:?} is not `<bone>.<translation|rotation|scale>.<x|y|z>`");
        let mut parts = name.rsplitn(3, '.');
        let (Some(axis), Some(part), Some(bone)) = (parts.next(), parts.next(), parts.next())
        else {
            return Err(shape());
        };
        let part = parse_field(part)
            .filter(|f| *f != ControlField::Value)
            .ok_or_else(shape)?;
        let axis = parse_axis(Some(axis)).ok().flatten().ok_or_else(shape)?;
        if bone.is_empty() {
            return Err(shape());
        }
        Ok(Self {
            bone: bone.to_owned(),
            part,
            axis,
        })
    }
}

impl fmt::Display for LayerChannel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let axis = AXES[self.axis as usize];
        f.write_str(&rejoin(&self.bone, field_name(self.part), Some(axis)))
    }
}
