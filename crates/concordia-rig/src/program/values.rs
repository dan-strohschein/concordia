//! Checks on values entering a frame (12.2): kind, finiteness, unit rotations and limits.

use concordia_core::math::{Mat4, Quat};
use concordia_scene::builtin::Transform;

use crate::format::{ControlValue, Value};

/// Why a value was refused (no allocation, so evaluation can use it too).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reject {
    /// The value's kind, which isn't the slot's.
    Kind(ControlValue),
    /// NaN or an infinity.
    NonFinite,
    /// A zero-length rotation.
    ZeroRotation,
}

/// `value` as a slot of `kind` stores it: finite, rotations normalized, within `limits`.
pub(crate) fn admit(
    kind: ControlValue,
    limits: Option<&(Value, Value)>,
    value: Value,
) -> Result<Value, Reject> {
    if value.kind() != kind {
        return Err(Reject::Kind(value.kind()));
    }
    if !is_finite(&value) {
        return Err(Reject::NonFinite);
    }
    let value = normalized(value)?;
    Ok(limits.map_or(value, |(min, max)| clamp(value, *min, *max)))
}

/// Whether every number in `value` is finite.
pub(crate) fn is_finite(value: &Value) -> bool {
    match value {
        Value::Transform(t) => transform_is_finite(t),
        Value::Vec3(v) => v.is_finite(),
        Value::Rotation(q) => q.is_finite(),
        Value::F32(x) => x.is_finite(),
        Value::Bool(_) => true,
    }
}

/// Whether every number in `t` is finite.
pub(crate) fn transform_is_finite(t: &Transform) -> bool {
    t.translation.is_finite() && t.rotation.is_finite() && t.scale.is_finite()
}

fn normalized(value: Value) -> Result<Value, Reject> {
    Ok(match value {
        Value::Rotation(q) => Value::Rotation(unit(q)?),
        Value::Transform(t) => Value::Transform(Transform {
            rotation: unit(t.rotation)?,
            ..t
        }),
        other => other,
    })
}

fn unit(q: Quat) -> Result<Quat, Reject> {
    let len = q.length();
    if len > 0.0 && len.is_finite() {
        Ok(if len == 1.0 { q } else { q / len })
    } else {
        Err(Reject::ZeroRotation)
    }
}

/// `value` limited to `min..=max` per component (numbers and vectors; other kinds unchanged).
pub(crate) fn clamp(value: Value, min: Value, max: Value) -> Value {
    match (value, min, max) {
        (Value::F32(v), Value::F32(lo), Value::F32(hi)) => Value::F32(v.max(lo).min(hi)),
        (Value::Vec3(v), Value::Vec3(lo), Value::Vec3(hi)) => Value::Vec3(v.max(lo).min(hi)),
        (other, _, _) => other,
    }
}

/// A spatial value as a matrix (numbers and flags: the identity).
pub(crate) fn value_matrix(value: &Value) -> Mat4 {
    match value {
        Value::Transform(t) => concordia_anim::transform_matrix(t),
        Value::Vec3(v) => Mat4::from_translation(*v),
        Value::Rotation(q) => Mat4::from_quat(*q),
        Value::F32(_) | Value::Bool(_) => Mat4::IDENTITY,
    }
}

/// `value` carried through matrix `m` (numbers and flags unchanged).
pub(crate) fn apply(m: Mat4, value: Value) -> Value {
    match value {
        Value::Transform(t) => Value::Transform(concordia_anim::matrix_transform(
            m * concordia_anim::transform_matrix(&t),
        )),
        Value::Vec3(v) => Value::Vec3(m.transform_point3(v)),
        Value::Rotation(q) => {
            Value::Rotation(concordia_anim::matrix_transform(m * Mat4::from_quat(q)).rotation)
        }
        other => other,
    }
}

/// The inverse of `m`, or `None` when it is singular or not finite.
pub(crate) fn inverse(m: Mat4) -> Option<Mat4> {
    let det = m.determinant();
    if !det.is_finite() || det.abs() < f32::EPSILON * f32::EPSILON {
        return None;
    }
    Some(m.inverse()).filter(|i| i.is_finite())
}
