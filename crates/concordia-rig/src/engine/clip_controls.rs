//! A clip's control channels as control values (12.10b): what live playback (`RigClipPlayer`)
//! and edit-world previews write into `RigInstance.controls`; and back, a control value as keys
//! (12.12's poses keyed into clips) or as the channel values that key it (baking, 12.11).

use std::collections::BTreeMap;

use concordia_anim::{Axis, ChannelName, ControlField};
use concordia_core::math::{EulerRot, Quat, Vec3};

use crate::format::{EulerOrder, Value};
use crate::pose_library::blend_value;
use crate::unit::euler;

/// One control's keyed fields: (field, axis, channel name).
type Fields = Vec<(ControlField, Option<Axis>, String)>;

/// A clip's channels grouped by the control they key (names that don't parse are skipped;
/// clip validation reports them).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ClipControls {
    controls: BTreeMap<String, Fields>,
}

impl ClipControls {
    /// The controls `channels` key.
    pub fn new<'a>(channels: impl IntoIterator<Item = &'a str>) -> Self {
        let mut controls: BTreeMap<String, Fields> = BTreeMap::new();
        for name in channels {
            if let Ok(channel) = ChannelName::parse(name) {
                controls.entry(channel.control).or_default().push((
                    channel.field,
                    channel.axis,
                    name.to_owned(),
                ));
            }
        }
        Self { controls }
    }

    /// Each keyed control of `initial` (a rig's animatable controls and their initial values) set
    /// from `sample` (a channel's value): unkeyed fields and axes keep the initial value, and the
    /// result is blended from it by `weight` (clamped to 0..=1). Controls the rig lacks are
    /// skipped. Translation, scale and vector axes are values; rotation axes are Euler degrees
    /// applied X, then Y, then Z about the fixed axes.
    pub fn values(
        &self,
        sample: impl Fn(&str) -> Option<f32>,
        initial: &BTreeMap<String, Value>,
        weight: f32,
    ) -> Vec<(String, Value)> {
        self.controls
            .iter()
            .filter_map(|(control, fields)| {
                let base = *initial.get(control)?;
                let keyed: Vec<(ControlField, Option<Axis>, f32)> = fields
                    .iter()
                    .filter_map(|(f, a, name)| Some((*f, *a, sample(name)?)))
                    .collect();
                Some((
                    control.clone(),
                    blend(base, keyed_value(base, &keyed), weight),
                ))
            })
            .collect()
    }
}

/// Control `control`'s channels holding `value` (the inverse of keying): each axis of its
/// fields, rotations as Euler degrees in the order clips apply them (X, then Y, then Z).
pub(crate) fn channel_values(control: &str, value: &Value) -> Vec<(ChannelName, f32)> {
    let channel = |field, axis| ChannelName {
        control: control.to_owned(),
        field,
        axis,
    };
    let axes = |field, v: Vec3| {
        [Axis::X, Axis::Y, Axis::Z]
            .into_iter()
            .map(move |a| (channel(field, Some(a)), v[a as usize]))
            .collect::<Vec<_>>()
    };
    match *value {
        Value::Transform(t) => [
            axes(ControlField::Translation, t.translation),
            axes(ControlField::Rotation, euler_degrees(t.rotation)),
            axes(ControlField::Scale, t.scale),
        ]
        .concat(),
        Value::Vec3(v) => axes(ControlField::Value, v),
        Value::Rotation(q) => axes(ControlField::Rotation, euler_degrees(q)),
        Value::F32(x) => vec![(channel(ControlField::Value, None), x)],
        Value::Bool(b) => vec![(channel(ControlField::Value, None), f32::from(u8::from(b)))],
    }
}

/// `q` as Euler degrees about X, Y and Z, applied X, then Y, then Z (`EulerOrder::Xyz`).
fn euler_degrees(q: Quat) -> Vec3 {
    // `EulerOrder::Xyz` is z · y · x, which glam's intrinsic ZYX decomposes.
    let (z, y, x) = q.to_euler(EulerRot::ZYX);
    Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees())
}

/// `base` with the keyed fields replaced; fields its kind doesn't have are ignored.
fn keyed_value(base: Value, keyed: &[(ControlField, Option<Axis>, f32)]) -> Value {
    match base {
        Value::Transform(mut t) => {
            set_axes(&mut t.translation, keyed, ControlField::Translation);
            set_axes(&mut t.scale, keyed, ControlField::Scale);
            t.rotation = rotated(t.rotation, keyed);
            Value::Transform(t)
        }
        Value::Vec3(mut v) => {
            set_axes(&mut v, keyed, ControlField::Value);
            Value::Vec3(v)
        }
        Value::Rotation(q) => Value::Rotation(rotated(q, keyed)),
        Value::F32(x) => Value::F32(scalar(keyed).unwrap_or(x)),
        Value::Bool(b) => Value::Bool(scalar(keyed).map_or(b, |v| v >= 0.5)),
    }
}

fn set_axes(v: &mut Vec3, keyed: &[(ControlField, Option<Axis>, f32)], field: ControlField) {
    for (f, axis, value) in keyed {
        if let (true, Some(axis)) = (*f == field, axis) {
            v[*axis as usize] = *value;
        }
    }
}

/// `q` with its keyed Euler axes replaced (the others decomposed from `q`); `q` itself when no
/// rotation axis is keyed.
fn rotated(q: Quat, keyed: &[(ControlField, Option<Axis>, f32)]) -> Quat {
    if !keyed.iter().any(|(f, _, _)| *f == ControlField::Rotation) {
        return q;
    }
    let mut degrees = euler_degrees(q);
    set_axes(&mut degrees, keyed, ControlField::Rotation);
    euler(degrees, EulerOrder::Xyz)
}

/// A number or flag control's keyed value.
fn scalar(keyed: &[(ControlField, Option<Axis>, f32)]) -> Option<f32> {
    keyed
        .iter()
        .find(|(f, a, _)| *f == ControlField::Value && a.is_none())
        .map(|(_, _, v)| *v)
}

/// `keyed` over `base` by `weight` (at least 1: `keyed`; NaN or below 0: `base`), by the pose
/// library's rule: flags switch at one half, everything else interpolates.
fn blend(base: Value, keyed: Value, weight: f32) -> Value {
    let w = if weight > 0.0 { weight.min(1.0) } else { 0.0 };
    blend_value(base, keyed, w)
}

/// The keys that set control `control` to `value` (the inverse of a clip's channels): every
/// translation, rotation (Euler degrees, X then Y then Z about the fixed axes) and scale axis of
/// a transform, every axis of a vector or rotation, and a number's or flag's (1 or 0) value.
pub fn control_keys(control: &str, value: Value) -> Vec<(String, f32)> {
    let channel = |field, axis| {
        ChannelName {
            control: control.to_owned(),
            field,
            axis,
        }
        .to_string()
    };
    let axes = |field, v: Vec3| {
        [Axis::X, Axis::Y, Axis::Z]
            .into_iter()
            .map(move |a| (channel(field, Some(a)), v[a as usize]))
            .collect::<Vec<_>>()
    };
    match value {
        Value::Transform(t) => [
            axes(ControlField::Translation, t.translation),
            axes(ControlField::Rotation, euler_degrees(t.rotation)),
            axes(ControlField::Scale, t.scale),
        ]
        .concat(),
        Value::Vec3(v) => axes(ControlField::Value, v),
        Value::Rotation(q) => axes(ControlField::Rotation, euler_degrees(q)),
        Value::F32(x) => vec![(channel(ControlField::Value, None), x)],
        Value::Bool(b) => vec![(channel(ControlField::Value, None), f32::from(u8::from(b)))],
    }
}

/// `q` as Euler degrees about x, y and z, applied X, then Y, then Z about the fixed axes.
fn euler_degrees(q: Quat) -> Vec3 {
    // `EulerOrder::Xyz` is z · y · x, which glam's intrinsic ZYX decomposes.
    let (z, y, x) = q.to_euler(EulerRot::ZYX);
    Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees())
}
