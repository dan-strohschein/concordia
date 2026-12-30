//! Property values: a field's `concordia_reflect` canonical wire bytes, read from and written to
//! a Terra component, alike for Rust and runtime-described (script) components.

use bytes::Bytes;
use concordia_core::id::EntityId;
use concordia_reflect::{DynReflect, DynamicValue, wire};
use concordia_terra::World;
use serde_json::Value;

use super::table::{ComponentEntry, Property};
use crate::NetEngineError;

/// Each of `props`' values in `entity`'s component (`None` if it lacks the component).
pub(crate) fn read_fields(
    world: &World,
    entity: EntityId,
    entry: &ComponentEntry,
    props: &[Property],
) -> Option<Result<Vec<Bytes>, NetEngineError>> {
    let value = world.get_dyn(entity, entry.info.name).ok()?;
    Some(encode_fields(value, entry, props))
}

/// Each of `props`' values in a component `value`.
pub(crate) fn encode_fields(
    value: &dyn DynReflect,
    entry: &ComponentEntry,
    props: &[Property],
) -> Result<Vec<Bytes>, NetEngineError> {
    match &entry.slices {
        Some(slices) if std::ptr::eq(value.info(), entry.info) => {
            let whole =
                wire::encode(value.as_serialize(), entry.info).map_err(|e| wire_err(e, entry))?;
            props
                .iter()
                .map(|p| {
                    let (at, len) = usize::from(p.id.0)
                        .checked_sub(entry.first)
                        .and_then(|i| slices.get(i))
                        .copied()
                        .ok_or_else(|| foreign(p, entry))?;
                    slice(&whole, at, len, entry)
                })
                .collect()
        }
        _ => {
            let json = to_json(value)?;
            props.iter().map(|p| encode_field(&json, p)).collect()
        }
    }
}

fn slice(
    whole: &[u8],
    at: usize,
    len: usize,
    entry: &ComponentEntry,
) -> Result<Bytes, NetEngineError> {
    whole
        .get(at..at + len)
        .map(Bytes::copy_from_slice)
        .ok_or_else(|| {
            NetEngineError::World(format!(
                "{} encoded shorter than its layout",
                entry.info.name
            ))
        })
}

/// One field of a component's JSON, as wire bytes of the field's type.
fn encode_field(json: &Value, p: &Property) -> Result<Bytes, NetEngineError> {
    let field = json.get(p.field).ok_or_else(|| {
        NetEngineError::World(format!("{} has no field {}", p.component, p.field))
    })?;
    let bytes = wire::encode(field, p.ty)
        .map_err(|e| NetEngineError::World(format!("{}.{}: {e}", p.component, p.field)))?;
    Ok(Bytes::from(bytes))
}

/// Writes `values` (property, wire bytes) into `entity`'s component, inserting it at its default
/// first if missing; writes nothing when every value is already current. True if it wrote.
pub(crate) fn write_fields(
    world: &mut World,
    entity: EntityId,
    entry: &ComponentEntry,
    values: &[(Property, Bytes)],
) -> Result<bool, NetEngineError> {
    let json = match world.get_dyn(entity, entry.info.name).ok() {
        Some(value) => {
            if is_current(value, entry, values)? {
                return Ok(false);
            }
            to_json(value)?
        }
        None => default_json(entry),
    };
    let json = with_fields(json, values)?;
    let value = entry.builder.from_json(json).map_err(|e| {
        NetEngineError::World(format!(
            "can't build {} from replicated fields (does it have a default?): {e}",
            entry.info.name
        ))
    })?;
    entry
        .reflect
        .insert(world, entity, value)
        .map_err(|e| NetEngineError::World(format!("insert {}: {e}", entry.info.name)))?;
    Ok(true)
}

fn is_current(
    value: &dyn DynReflect,
    entry: &ComponentEntry,
    values: &[(Property, Bytes)],
) -> Result<bool, NetEngineError> {
    let props: Vec<Property> = values.iter().map(|(p, _)| *p).collect();
    let now = encode_fields(value, entry, &props)?;
    Ok(now.iter().zip(values).all(|(a, (_, b))| a == b))
}

/// `json` (a struct object) with each value's field replaced by the decoded value.
fn with_fields(mut json: Value, values: &[(Property, Bytes)]) -> Result<Value, NetEngineError> {
    let Value::Object(object) = &mut json else {
        return Err(NetEngineError::World(
            "a replicated component is not a struct".into(),
        ));
    };
    for (p, bytes) in values {
        object.insert(p.field.to_owned(), decode_field(p, bytes)?);
    }
    Ok(json)
}

/// Validates one property's wire bytes and returns its JSON.
pub(crate) fn decode_field(p: &Property, bytes: &[u8]) -> Result<Value, NetEngineError> {
    let invalid = |e: String| NetEngineError::World(format!("{}.{}: {e}", p.component, p.field));
    let value = DynamicValue::from_wire(p.ty, bytes).map_err(|e| invalid(e.to_string()))?;
    serde_json::to_value(&value).map_err(|e| invalid(e.to_string()))
}

/// The component's declared default as JSON (an empty object without one).
fn default_json(entry: &ComponentEntry) -> Value {
    entry
        .info
        .default
        .map_or_else(|| Value::Object(serde_json::Map::new()), |d| d.get())
}

fn to_json(value: &dyn DynReflect) -> Result<Value, NetEngineError> {
    value
        .to_json()
        .map_err(|e| NetEngineError::World(format!("{}: {e}", value.info().name)))
}

fn foreign(p: &Property, entry: &ComponentEntry) -> NetEngineError {
    NetEngineError::World(format!(
        "{}.{} is not a property of {}",
        p.component, p.field, entry.info.name
    ))
}

fn wire_err(e: wire::WireError, entry: &ComponentEntry) -> NetEngineError {
    NetEngineError::World(format!("{}: {e}", entry.info.name))
}
