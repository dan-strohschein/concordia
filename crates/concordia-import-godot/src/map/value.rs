//! Godot values in interchange terms: ids, transforms, colours and raw values for provenance.

use concordia_interchange::{IxAsset, IxAssetKind, IxId, IxTextureFilter, IxTrs};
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
        sample_rate: None,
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

/// A value as JSON for provenance and script fields: its plain form ([`plain_json`]) if it has
/// one, else `{"godot": "<its text>"}`.
pub fn raw_json(value: &GodotVariant) -> serde_json::Value {
    plain_json(value)
        .unwrap_or_else(|| serde_json::json!({ "godot": emit_variant(value, Format::V4) }))
}

/// A value's plain JSON form (M21 21.72): scalars and strings natively; vectors (`Vector2`..`4`,
/// their `i` forms) and `Quaternion` (x, y, z, w) as arrays of their components; `Color` as raw
/// RGBA as authored (not linearized: script fields keep Godot's values); `Rect2`/`Rect2i` as
/// `[x, y, width, height]` (position, then size); and arrays and packed arrays whose items all
/// have one. `None` for the rest (objects, callables, transforms, non-finite floats, ...).
pub fn plain_json(value: &GodotVariant) -> Option<serde_json::Value> {
    use serde_json::Value;
    let floats = |v: &[f64]| v.iter().map(|f| float_json(*f)).collect::<Option<Vec<_>>>();
    let ints = |v: &[i32]| Value::from(v.to_vec());
    match value {
        GodotVariant::Nil => Some(Value::Null),
        GodotVariant::Bool(b) => Some(Value::Bool(*b)),
        GodotVariant::Int(i) => Some(Value::from(*i)),
        GodotVariant::Float(f) => float_json(*f),
        GodotVariant::String(s) => Some(Value::String(s.clone())),
        GodotVariant::Vector2(v) => floats(v).map(Value::Array),
        GodotVariant::Vector3(v) => floats(v).map(Value::Array),
        GodotVariant::Vector4(v)
        | GodotVariant::Quaternion(v)
        | GodotVariant::Color(v)
        | GodotVariant::Rect2(v) => floats(v).map(Value::Array),
        GodotVariant::Vector2i(v) => Some(ints(v)),
        GodotVariant::Vector3i(v) => Some(ints(v)),
        GodotVariant::Vector4i(v) | GodotVariant::Rect2i(v) => Some(ints(v)),
        GodotVariant::Array(items) | GodotVariant::TypedArray { items, .. } => items
            .iter()
            .map(plain_json)
            .collect::<Option<_>>()
            .map(Value::Array),
        GodotVariant::PackedByteArray(v) => Some(Value::from(v.clone())),
        GodotVariant::PackedInt32Array(v) => Some(ints(v)),
        GodotVariant::PackedInt64Array(v) => Some(Value::from(v.clone())),
        GodotVariant::PackedFloat32Array(v) => v
            .iter()
            .map(|f| float_json(f64::from(*f)))
            .collect::<Option<_>>()
            .map(Value::Array),
        GodotVariant::PackedFloat64Array(v) => floats(v).map(Value::Array),
        GodotVariant::PackedStringArray(v) => Some(Value::from(v.clone())),
        GodotVariant::PackedVector2Array(v) => nested(v, |i| floats(i)),
        GodotVariant::PackedVector3Array(v) => nested(v, |i| floats(i)),
        GodotVariant::PackedVector4Array(v) | GodotVariant::PackedColorArray(v) => {
            nested(v, |i| floats(i))
        }
        _ => None,
    }
}

/// A finite float as a JSON number.
fn float_json(f: f64) -> Option<serde_json::Value> {
    serde_json::Number::from_f64(f).map(serde_json::Value::Number)
}

/// Fixed-size items as an array of arrays, `None` if any item has no plain form.
fn nested<T>(
    items: &[T],
    item: impl Fn(&T) -> Option<Vec<serde_json::Value>>,
) -> Option<serde_json::Value> {
    items
        .iter()
        .map(|i| item(i).map(serde_json::Value::Array))
        .collect::<Option<_>>()
        .map(serde_json::Value::Array)
}

/// A number, from a float or an int.
pub fn number(value: &GodotVariant) -> Option<f64> {
    match value {
        GodotVariant::Float(f) if f.is_finite() => Some(*f),
        GodotVariant::Int(i) => Some(*i as f64),
        _ => None,
    }
}

/// `TextureFilter`'s default, `TEXTURE_FILTER_LINEAR_WITH_MIPMAPS` (Godot's class reference).
pub(crate) const FILTER_LINEAR_MIPMAPS: i64 = 3;

/// Godot's `texture_filter` (`BaseMaterial3D`, `SpriteBase3D`) as the engine's filter (M21 21.81):
/// nearest (0, 2, 4) nearest, linear without mipmaps (1) linear, the rest the default.
pub(crate) fn texture_filter(godot: i64) -> IxTextureFilter {
    match godot {
        0 | 2 | 4 => IxTextureFilter::Nearest,
        1 => IxTextureFilter::Linear,
        _ => IxTextureFilter::Default,
    }
}

/// What the engine's filter for `godot` doesn't keep, if anything: mipmaps off (0, 1: the engine
/// reads mips when minified) and anisotropy on nearest (4).
pub(crate) fn texture_filter_note(godot: i64) -> Option<String> {
    match godot {
        0 | 1 => Some(format!(
            "texture_filter {godot} has no mipmaps; the engine's filter reads the nearest mip \
             when the image is minified (the same when magnified)"
        )),
        4 => Some(
            "texture_filter 4 (nearest, anisotropic) reads nearest without anisotropy".to_owned(),
        ),
        _ => None,
    }
}
