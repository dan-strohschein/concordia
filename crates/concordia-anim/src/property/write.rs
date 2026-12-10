//! Writing sampled property values into the play world through each component's reflected JSON
//! codec: numbers keep the field's shape, Euler angles become the field's quaternion, held values
//! are written as they are, and a bool on a whole component adds or removes it. Every failure is
//! a [`PropertyWriteError`]; nothing panics.

use concordia_assets::{TrackKind, TrackValue};
use concordia_core::id::EntityId;
use concordia_core::math::Quat;
use concordia_terra::World;
use serde_json::Value;

use super::bound::PropertyTarget;
use super::field::{FieldCodecs, normalize, numbers, put};

/// Why a property value couldn't be written.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum PropertyWriteError {
    /// The path names no entity below the animated one or any of its ancestors.
    #[error("no entity at path {path:?} from the animated entity or its ancestors")]
    NoEntity {
        /// The track's path.
        path: String,
    },
    /// The component type isn't registered.
    #[error("no component type is named {component}")]
    Unregistered {
        /// The component.
        component: String,
    },
    /// The entity lacks the component.
    #[error("the entity has no {component}")]
    NoComponent {
        /// The component.
        component: String,
    },
    /// The component has no such field.
    #[error("{component} has no field {field}")]
    NoField {
        /// The component.
        component: String,
        /// The field's pointer.
        field: String,
    },
    /// The field can't hold the value.
    #[error("{component}{field}: {reason}")]
    Shape {
        /// The component.
        component: String,
        /// The field's pointer.
        field: String,
        /// What doesn't fit.
        reason: String,
    },
    /// The component refused the changed value (its schema or ranges).
    #[error("{component} refused the value: {reason}")]
    Rejected {
        /// The component.
        component: String,
        /// Why.
        reason: String,
    },
}

/// Writes `value` (sampled from a track with `target`) to `entity`.
pub fn write_sample(
    world: &mut World,
    codecs: &FieldCodecs,
    entity: EntityId,
    target: &PropertyTarget,
    value: &TrackValue,
) -> Result<(), PropertyWriteError> {
    if target.field.is_empty() {
        return set_presence(world, codecs, entity, &target.component, value);
    }
    let mut json = component_json(world, codecs, entity, &target.component)?;
    apply_field(&mut json, target, value)?;
    store(world, codecs, entity, &target.component, json)
}

/// `entity`'s component as JSON, checking the type is known.
pub(crate) fn component_json(
    world: &World,
    codecs: &FieldCodecs,
    entity: EntityId,
    component: &str,
) -> Result<Value, PropertyWriteError> {
    if codecs.get(component).is_none() {
        return Err(PropertyWriteError::Unregistered {
            component: component.to_owned(),
        });
    }
    world
        .get_json(entity, component)
        .map_err(|_| PropertyWriteError::NoComponent {
            component: component.to_owned(),
        })
}

/// Validates `json` and stores it as `entity`'s component.
pub(crate) fn store(
    world: &mut World,
    codecs: &FieldCodecs,
    entity: EntityId,
    component: &str,
    json: Value,
) -> Result<(), PropertyWriteError> {
    let codec = codecs
        .get(component)
        .ok_or_else(|| PropertyWriteError::Unregistered {
            component: component.to_owned(),
        })?;
    codec
        .set(world, entity, json)
        .map(drop)
        .map_err(|e| PropertyWriteError::Rejected {
            component: component.to_owned(),
            reason: e.to_string(),
        })
}

/// Writes `value` into `target`'s field of a component's JSON form.
pub(crate) fn apply_field(
    json: &mut Value,
    target: &PropertyTarget,
    value: &TrackValue,
) -> Result<(), PropertyWriteError> {
    let shape = |reason: String| PropertyWriteError::Shape {
        component: target.component.clone(),
        field: target.field.clone(),
        reason,
    };
    let field = json
        .pointer_mut(&target.field)
        .ok_or_else(|| PropertyWriteError::NoField {
            component: target.component.clone(),
            field: target.field.clone(),
        })?;
    if let (TrackValue::Numbers(v), Some(w)) = (value, target.kind.width())
        && v.len() != w
    {
        return Err(shape(format!(
            "a {:?} value has {w} numbers, not {}",
            target.kind,
            v.len()
        )));
    }
    match (value, target.kind) {
        (TrackValue::Bool(b), _) => *field = Value::Bool(*b),
        (TrackValue::Text(t), _) => *field = Value::String(t.clone()),
        (TrackValue::Numbers(v), TrackKind::Euler(order)) => {
            let degrees = [v[0], v[1], v[2]];
            put_quaternion(field, order.quat(degrees)).map_err(shape)?;
        }
        (TrackValue::Numbers(v), TrackKind::EulerAngle(order, axis)) => {
            let current = quaternion_in(field).map_err(shape)?;
            let mut degrees = order.degrees(current);
            degrees[axis.index()] = v[0];
            put_quaternion(field, order.quat(degrees)).map_err(shape)?;
        }
        (TrackValue::Numbers(v), TrackKind::Quaternion) => {
            put_quaternion(field, Quat::from_slice(v).normalize()).map_err(shape)?;
        }
        (TrackValue::Numbers(v), TrackKind::Numbers | TrackKind::Discrete) => {
            let width = numbers(field)
                .ok_or_else(|| shape("the field is not a number or an array of numbers".into()))?
                .len();
            if width != v.len() {
                return Err(shape(format!(
                    "the field holds {width} numbers, the track {}",
                    v.len()
                )));
            }
            put(field, v);
        }
    }
    Ok(())
}

/// The unit quaternion a field holds (four numbers `x, y, z, w`).
fn quaternion_in(field: &Value) -> Result<Quat, String> {
    match numbers(field) {
        Some(mut q) if q.len() == 4 => {
            normalize(&mut q);
            Ok(Quat::from_slice(&q))
        }
        _ => Err("the field is not a quaternion (four numbers)".to_owned()),
    }
}

/// Writes `q` into a quaternion field.
fn put_quaternion(field: &mut Value, q: Quat) -> Result<(), String> {
    quaternion_in(field)?;
    put(field, &q.to_array());
    Ok(())
}

/// A bool on a whole component: adds it with its defaults when true, removes it when false.
fn set_presence(
    world: &mut World,
    codecs: &FieldCodecs,
    entity: EntityId,
    component: &str,
    value: &TrackValue,
) -> Result<(), PropertyWriteError> {
    let TrackValue::Bool(present) = value else {
        return Err(PropertyWriteError::Shape {
            component: component.to_owned(),
            field: String::new(),
            reason: "a whole component takes bool keys (present or not)".to_owned(),
        });
    };
    let has = world.get_json(entity, component).is_ok();
    match (*present, has) {
        (true, false) => store(
            world,
            codecs,
            entity,
            component,
            Value::Object(Default::default()),
        ),
        (false, true) => world.remove_dyn(entity, component).map(drop).map_err(|e| {
            PropertyWriteError::Rejected {
                component: component.to_owned(),
                reason: e.to_string(),
            }
        }),
        _ => Ok(()),
    }
}
