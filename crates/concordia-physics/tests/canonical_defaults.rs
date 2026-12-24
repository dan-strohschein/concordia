//! M21 21.117: canonical text omits the body, collider and character fields added in M21 while
//! they are at their default, and the omitted text reads back as the value.

use concordia_physics::{CharacterController, Collider, RigidBody};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::fmt::Debug;

/// `value`'s text has none of `omitted` and reads back as `value`.
fn omits<T: Serialize + DeserializeOwned + PartialEq + Debug>(value: &T, omitted: &[&str]) {
    let json = serde_json::to_value(value).unwrap();
    let object = json.as_object().unwrap();
    for field in omitted {
        assert!(
            !object.contains_key(*field),
            "{field} written at its default: {json}"
        );
    }
    assert_eq!(&serde_json::from_value::<T>(json).unwrap(), value);
}

#[test]
fn default_bodies_omit_their_defaulted_fields() {
    omits(&RigidBody::default(), &["locks", "inertia"]);
    omits(&Collider::default(), &["rotation", "groups"]);
    omits(&CharacterController::default(), &["offset", "groups"]);
}

#[test]
fn a_locked_axis_is_written_and_read_back() {
    let mut body = RigidBody::default();
    body.locks.rotation_y = true;
    let json = serde_json::to_value(&body).unwrap();
    assert_eq!(json["locks"]["rotation_y"], true);
    assert_eq!(serde_json::from_value::<RigidBody>(json).unwrap(), body);
}
