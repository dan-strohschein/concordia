//! The physics mirrors read engine data that leaves defaulted fields out (scene text since
//! M21 21.117), and leave the same fields out when they write.

use concordia_script_guest::physics::{AxisLocks, BodyKind, Collider, RigidBody};
use serde_json::json;

fn collider() -> Collider {
    serde_json::from_value(json!({
        "shape": { "Sphere": { "radius": 0.5 } },
        "layer": 0,
        "is_sensor": true,
        "offset": [0.0, 0.0, 0.0],
    }))
    .expect("a collider without rotation or groups reads")
}

fn body() -> RigidBody {
    serde_json::from_value(json!({
        "kind": "Kinematic", "mass": null, "friction": 0.5, "restitution": 0.0,
        "linear_damping": 0.0, "angular_damping": 0.0, "gravity_scale": 1.0, "ccd": false,
    }))
    .expect("a body without locks or inertia reads")
}

#[test]
fn a_collider_without_rotation_or_groups_reads_as_identity_and_every_group() {
    let c = collider();
    assert_eq!(c.rotation, Default::default());
    assert!(c.groups.is_none());
    assert!(c.is_sensor);
}

#[test]
fn a_body_without_locks_or_inertia_reads_as_free_and_from_the_shape() {
    let b = body();
    assert_eq!(b.kind, BodyKind::Kinematic);
    assert_eq!(b.locks, AxisLocks::default());
    assert!(b.inertia.is_none());
}

#[test]
fn defaulted_fields_are_left_out_when_written() {
    let text = format!(
        "{}{}",
        serde_json::to_string(&collider()).expect("writes"),
        serde_json::to_string(&body()).expect("writes")
    );
    for field in ["rotation", "groups", "locks", "inertia"] {
        assert!(
            !text.contains(field),
            "{field} written at its default: {text}"
        );
    }
}

#[test]
fn changed_values_are_still_written() {
    let mut b = body();
    b.locks.rotation_y = true;
    let text = serde_json::to_string(&b).expect("writes");
    assert!(text.contains("\"rotation_y\":true"), "{text}");
}
