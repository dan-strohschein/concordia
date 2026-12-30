//! Reading and writing numbers in a component's JSON form, shared by tweens and property tracks.

use serde_json::Value;

/// Every registered component's JSON codec, by name, so play systems can write fields by name.
pub use concordia_terra::ComponentCodecs as FieldCodecs;

/// A JSON number or array of numbers as floats.
pub(crate) fn numbers(value: &Value) -> Option<Vec<f32>> {
    match value {
        Value::Number(n) => Some(vec![n.as_f64()? as f32]),
        Value::Array(items) => items.iter().map(|v| Some(v.as_f64()? as f32)).collect(),
        _ => None,
    }
}

/// Writes `value` into `field`, keeping its shape (a number or an array); a field holding an
/// integer gets the nearest integer. Nothing is written for no numbers.
pub(crate) fn put(field: &mut Value, value: &[f32]) {
    if value.is_empty() {
        return;
    }
    let like = |old: &Value, v: f32| match old.is_i64() || old.is_u64() {
        true => Value::from(v.round() as i64),
        false => Value::from(f64::from(v)),
    };
    let new = match &*field {
        Value::Array(items) if items.len() == value.len() => {
            Value::Array(items.iter().zip(value).map(|(o, v)| like(o, *v)).collect())
        }
        Value::Array(_) => Value::Array(value.iter().map(|v| Value::from(f64::from(*v))).collect()),
        old => like(old, value[0]),
    };
    *field = new;
}

/// Scales a quaternion to unit length (a zero one is left alone).
pub(crate) fn normalize(q: &mut [f32]) {
    let n = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    if n > 0.0 {
        q.iter_mut().for_each(|v| *v /= n);
    }
}
