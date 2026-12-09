//! Godot values in interchange terms: ids, transforms, colours and raw values for provenance.

use concordia_interchange::{IxAsset, IxAssetKind, IxId, IxTrs};
use glam::{DMat3, DMat4, DQuat, DVec3};

use crate::res_path::ResPath;
use crate::text::{Format, GodotVariant, emit_variant};

/// The interchange id of a project file: `godot:res://...`.
pub fn file_id(path: &ResPath) -> IxId {
    IxId::new(format!("godot:{path}"))
}

/// A project file as a document asset (its id is [`file_id`]).
pub fn file_asset(path: &ResPath, kind: IxAssetKind) -> IxAsset {
    IxAsset {
        id: file_id(path),
        path: path.relative().to_owned(),
        kind,
        generate_lods: None,
        generate_uv1: None,
    }
}

/// A `Transform3D`'s twelve values (basis rows, then origin) as translation, rotation and
/// scale; `None` if they aren't finite or the basis is degenerate.
pub fn trs(values: &[f64; 12]) -> Option<IxTrs> {
    if !values.iter().all(|v| v.is_finite()) {
        return None;
    }
    let basis = basis(values);
    let det = basis.determinant();
    if det.abs() < 1e-12 {
        return None;
    }
    let sign = det.signum();
    let scale = DVec3::new(
        basis.x_axis.length() * sign,
        basis.y_axis.length(),
        basis.z_axis.length(),
    );
    let unscaled = DMat3::from_cols(
        basis.x_axis / scale.x,
        basis.y_axis / scale.y,
        basis.z_axis / scale.z,
    );
    let rotation = DQuat::from_mat3(&unscaled).normalize();
    Some(IxTrs {
        translation: [values[9], values[10], values[11]],
        rotation: rotation.to_array(),
        scale: scale.to_array(),
    })
}

/// A `Transform3D`'s basis (its first nine values are the rows).
fn basis(values: &[f64; 12]) -> DMat3 {
    let rows = |r: usize| DVec3::new(values[3 * r], values[3 * r + 1], values[3 * r + 2]);
    DMat3::from_cols(rows(0), rows(1), rows(2)).transpose()
}

/// A `Transform3D`'s twelve values as a column-major 4 × 4 matrix; `None` if they aren't finite.
pub fn matrix(values: &[f64; 12]) -> Option<[f64; 16]> {
    if !values.iter().all(|v| v.is_finite()) {
        return None;
    }
    let b = basis(values);
    let origin = DVec3::new(values[9], values[10], values[11]);
    let m = DMat4::from_cols(
        b.x_axis.extend(0.0),
        b.y_axis.extend(0.0),
        b.z_axis.extend(0.0),
        origin.extend(1.0),
    );
    Some(m.to_cols_array())
}

/// A nonlinear sRGB channel as linear (IEC 61966-2-1).
pub fn srgb_to_linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// A value as JSON for provenance and script fields: scalars and strings natively, anything
/// else as `{"godot": "<its text>"}`.
pub fn raw_json(value: &GodotVariant) -> serde_json::Value {
    use serde_json::Value;
    match value {
        GodotVariant::Nil => Value::Null,
        GodotVariant::Bool(b) => Value::Bool(*b),
        GodotVariant::Int(i) => Value::from(*i),
        GodotVariant::Float(f) => serde_json::Number::from_f64(*f).map_or_else(
            || serde_json::json!({ "godot": emit_variant(value, Format::V4) }),
            Value::Number,
        ),
        GodotVariant::String(s) => Value::String(s.clone()),
        _ => serde_json::json!({ "godot": emit_variant(value, Format::V4) }),
    }
}

/// A number, from a float or an int.
pub fn number(value: &GodotVariant) -> Option<f64> {
    match value {
        GodotVariant::Float(f) if f.is_finite() => Some(*f),
        GodotVariant::Int(i) => Some(*i as f64),
        _ => None,
    }
}
