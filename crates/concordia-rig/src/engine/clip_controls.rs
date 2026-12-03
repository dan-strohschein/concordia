//! A clip's control channels as control values (12.10b): what live playback (`RigClipPlayer`)
//! and edit-world previews write into `RigInstance.controls`.

use std::collections::BTreeMap;

use concordia_anim::{Axis, ChannelName, ControlField};
use concordia_core::math::{EulerRot, Quat, Vec3};

use crate::format::{EulerOrder, Value};
use crate::unit::{euler, lerp};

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
    // `EulerOrder::Xyz` is z · y · x, which glam's intrinsic ZYX decomposes.
    let (z, y, x) = q.to_euler(EulerRot::ZYX);
    let mut degrees = Vec3::new(x.to_degrees(), y.to_degrees(), z.to_degrees());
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

/// `keyed` over `base` by `weight` (at least 1: `keyed`; NaN or below 0: 0): flags switch at
/// one half, everything else interpolates.
fn blend(base: Value, keyed: Value, weight: f32) -> Value {
    let w = if weight > 0.0 { weight } else { 0.0 };
    match (base, w) {
        (_, w) if w >= 1.0 => keyed,
        (Value::Bool(_), w) => match w >= 0.5 {
            true => keyed,
            false => base,
        },
        _ => lerp(base, keyed, w),
    }
}
