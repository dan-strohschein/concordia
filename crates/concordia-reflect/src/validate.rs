//! Shape validation of JSON against `TypeInfo`, with JSON Pointer errors for agents.

use serde_json::{Map, Value};

use crate::error::ReflectError;
use crate::info::{
    FieldInfo, Primitive, Range, Shape, TypeInfo, TypeRef, VariantInfo, VariantShape,
};

/// Checks that `value` has the shape `info` describes and respects declared ranges.
///
/// Patterns are checked only as strings; the owning type's parser enforces them.
pub fn validate_json(value: &Value, info: &TypeInfo) -> Result<(), ReflectError> {
    match validate_json_all(value, info).into_iter().next() {
        Some(first) => Err(first),
        None => Ok(()),
    }
}

/// Every shape and range error in `value`, in document order (empty when it is valid).
pub fn validate_json_all(value: &Value, info: &TypeInfo) -> Vec<ReflectError> {
    let mut errors = Vec::new();
    check_shape(value, &info.shape, "", &mut errors);
    errors
}

type Errors = Vec<ReflectError>;

fn check_shape(value: &Value, shape: &Shape, at: &str, out: &mut Errors) {
    match shape {
        Shape::Primitive(p) => push(check_primitive(value, *p, at), out),
        Shape::Struct { fields, .. } => check_fields(value, fields, at, out),
        Shape::TupleStruct { fields } | Shape::Tuple(fields) => check_tuple(value, fields, at, out),
        Shape::Newtype { inner, .. } => check_ref(value, inner, at, out),
        Shape::Unit => push(expect(value.is_null(), "null", value, at), out),
        Shape::Enum { variants } => check_enum(value, variants, at, out),
        Shape::Option(_) if value.is_null() => {}
        Shape::Option(inner) => check_ref(value, inner, at, out),
        Shape::List(elem) => check_list(value, elem, at, out),
        Shape::Map { value: elem } => check_map(value, elem, at, out),
        Shape::Array { elem, len } => check_array(value, elem, *len, at, out),
        Shape::Any => {}
    }
}

fn push(result: Result<(), ReflectError>, out: &mut Errors) {
    if let Err(e) = result {
        out.push(e);
    }
}

fn check_ref(value: &Value, ty: &TypeRef, at: &str, out: &mut Errors) {
    check_shape(value, &ty.info().shape, at, out);
}

fn check_primitive(value: &Value, p: Primitive, at: &str) -> Result<(), ReflectError> {
    match p {
        Primitive::Bool => expect(value.is_boolean(), "boolean", value, at),
        Primitive::F32 | Primitive::F64 => expect(value.is_number(), "number", value, at),
        Primitive::String | Primitive::Uuid | Primitive::Pattern(_) => {
            expect(value.is_string(), "string", value, at)
        }
        Primitive::Char => {
            let ok = value.as_str().is_some_and(|s| s.chars().count() == 1);
            expect(ok, "a one-character string", value, at)
        }
        _ => check_integer(value, p, at),
    }
}

fn check_integer(value: &Value, p: Primitive, at: &str) -> Result<(), ReflectError> {
    let Some((min, max)) = p.int_bounds() else {
        return Ok(());
    };
    let as_int = value
        .as_i64()
        .map(i128::from)
        .or_else(|| value.as_u64().map(i128::from));
    match as_int {
        Some(n) if (min..=max).contains(&n) => Ok(()),
        Some(n) => Err(out_of_range(n as f64, min as f64, max as f64, at)),
        None => Err(invalid("integer", value, at)),
    }
}

fn check_fields(value: &Value, fields: &[FieldInfo], at: &str, out: &mut Errors) {
    let object = match as_object(value, at) {
        Ok(object) => object,
        Err(e) => return out.push(e),
    };
    for extra in object
        .keys()
        .filter(|k| !fields.iter().any(|f| f.name == *k))
    {
        out.push(ReflectError::UnknownField {
            pointer: at.to_owned(),
            field: extra.clone(),
            expected: fields.iter().map(|f| f.name).collect(),
        });
    }
    for field in fields {
        check_field(object, field, at, out);
    }
}

fn check_field(object: &Map<String, Value>, field: &FieldInfo, at: &str, out: &mut Errors) {
    let Some(value) = object.get(field.name) else {
        if !field.optional {
            out.push(ReflectError::MissingField {
                pointer: at.to_owned(),
                field: field.name.to_owned(),
            });
        }
        return;
    };
    let here = child(at, field.name);
    let before = out.len();
    check_ref(value, &field.ty, &here, out);
    if let (true, Some(range), Some(n)) = (out.len() == before, field.range, value.as_f64()) {
        push(check_range(n, range, is_f32(&field.ty), &here), out);
    }
}

/// Checks `n` against `range` in the field's own precision: an `f32` field compares against the
/// bounds rounded to `f32`, so a bound written in the text (`0.000001`) is itself in range.
fn check_range(n: f64, range: Range, single: bool, at: &str) -> Result<(), ReflectError> {
    let inside = match single {
        true => (range.min as f32..=range.max as f32).contains(&(n as f32)),
        false => (range.min..=range.max).contains(&n),
    };
    match inside {
        true => Ok(()),
        false => Err(out_of_range(n, range.min, range.max, at)),
    }
}

/// Whether a field holds an `f32` (directly or optionally).
fn is_f32(ty: &TypeRef) -> bool {
    match &ty.info().shape {
        Shape::Primitive(Primitive::F32) => true,
        Shape::Option(inner) => is_f32(inner),
        _ => false,
    }
}

fn check_tuple(value: &Value, items: &[TypeRef], at: &str, out: &mut Errors) {
    match as_array_of_len(value, items.len(), at) {
        Ok(array) => {
            for (i, (v, ty)) in array.iter().zip(items).enumerate() {
                check_ref(v, ty, &child(at, &i.to_string()), out);
            }
        }
        Err(e) => out.push(e),
    }
}

fn check_list(value: &Value, elem: &TypeRef, at: &str, out: &mut Errors) {
    match value.as_array() {
        Some(array) => {
            for (i, v) in array.iter().enumerate() {
                check_ref(v, elem, &child(at, &i.to_string()), out);
            }
        }
        None => out.push(invalid("array", value, at)),
    }
}

fn check_array(value: &Value, elem: &TypeRef, len: usize, at: &str, out: &mut Errors) {
    match as_array_of_len(value, len, at) {
        Ok(array) => {
            for (i, v) in array.iter().enumerate() {
                check_ref(v, elem, &child(at, &i.to_string()), out);
            }
        }
        Err(e) => out.push(e),
    }
}

fn check_map(value: &Value, elem: &TypeRef, at: &str, out: &mut Errors) {
    match as_object(value, at) {
        Ok(object) => {
            for (k, v) in object {
                check_ref(v, elem, &child(at, k), out);
            }
        }
        Err(e) => out.push(e),
    }
}

fn check_enum(value: &Value, variants: &[VariantInfo], at: &str, out: &mut Errors) {
    let names = || variant_list(variants);
    let (name, payload) = match value {
        Value::String(name) => (name.as_str(), None),
        Value::Object(map) if map.len() == 1 => {
            let (name, payload) = map.iter().next().expect("len checked");
            (name.as_str(), Some(payload))
        }
        _ => return out.push(invalid(&names(), value, at)),
    };
    match variants.iter().find(|v| v.name == name) {
        Some(variant) => check_variant(variant, payload, &child(at, name), value, at, out),
        None => out.push(invalid(&names(), value, at)),
    }
}

fn check_variant(
    variant: &VariantInfo,
    payload: Option<&Value>,
    here: &str,
    whole: &Value,
    at: &str,
    out: &mut Errors,
) {
    match (&variant.shape, payload) {
        (VariantShape::Unit, None) => {}
        (VariantShape::Newtype(ty), Some(p)) => check_ref(p, ty, here, out),
        (VariantShape::Tuple(items), Some(p)) => check_tuple(p, items, here, out),
        (VariantShape::Struct(fields), Some(p)) => check_fields(p, fields, here, out),
        (VariantShape::Unit, Some(_)) => {
            out.push(invalid(&format!("\"{}\"", variant.name), whole, at));
        }
        (_, None) => out.push(invalid(
            &format!("{{\"{}\": ...}}", variant.name),
            whole,
            at,
        )),
    }
}

fn variant_list(variants: &[VariantInfo]) -> String {
    let names: Vec<&str> = variants.iter().map(|v| v.name).collect();
    format!("one of the variants {}", names.join(", "))
}

fn as_object<'v>(value: &'v Value, at: &str) -> Result<&'v Map<String, Value>, ReflectError> {
    value
        .as_object()
        .ok_or_else(|| invalid("object", value, at))
}

fn as_array_of_len<'v>(
    value: &'v Value,
    len: usize,
    at: &str,
) -> Result<&'v Vec<Value>, ReflectError> {
    match value.as_array() {
        Some(array) if array.len() == len => Ok(array),
        Some(array) => Err(ReflectError::Invalid {
            pointer: at.to_owned(),
            expected: format!("array of {len}"),
            found: format!("array of {}", array.len()),
        }),
        None => Err(invalid(&format!("array of {len}"), value, at)),
    }
}

fn expect(ok: bool, expected: &str, value: &Value, at: &str) -> Result<(), ReflectError> {
    if ok {
        Ok(())
    } else {
        Err(invalid(expected, value, at))
    }
}

fn invalid(expected: &str, value: &Value, at: &str) -> ReflectError {
    ReflectError::Invalid {
        pointer: at.to_owned(),
        expected: expected.to_owned(),
        found: json_kind(value).to_owned(),
    }
}

fn out_of_range(value: f64, min: f64, max: f64, at: &str) -> ReflectError {
    ReflectError::OutOfRange {
        pointer: at.to_owned(),
        value,
        min,
        max,
    }
}

/// JSON type name of a value.
pub fn json_kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// Appends an escaped RFC 6901 token to a pointer.
pub(crate) fn child(at: &str, token: &str) -> String {
    format!("{at}/{}", token.replace('~', "~0").replace('/', "~1"))
}
