//! `EditOp::Opaque`: a missing plugin's component values beside the world (M6 6.5a, ADR-0142).

mod common;

use common::{Fixture, author, spawn};
use concordia_command::{CommandError, EditOp, OpaqueTable};
use serde_json::{Value, json};

fn opaque(id: concordia_core::id::EntityId, component: &str, value: Option<Value>) -> EditOp {
    EditOp::Opaque {
        id,
        component: component.to_owned(),
        value,
    }
}

fn stored(fx: &Fixture, id: concordia_core::id::EntityId, component: &str) -> Option<Value> {
    fx.world
        .resource::<OpaqueTable>()
        .and_then(|t| t.get(id, component))
        .cloned()
}

#[test]
fn opaque_op_stores_a_value_and_undo_clears_it() {
    let mut fx = Fixture::new();
    let a = fx.entity_id();
    fx.one("agent:x", spawn(a, "A", 1.0));
    assert!(fx.world.resource::<OpaqueTable>().is_none());
    fx.one(
        "agent:x",
        opaque(a, "acme.hello.Spin", Some(json!({"Num": "1"}))),
    );
    assert_eq!(stored(&fx, a, "acme.hello.Spin"), Some(json!({"Num": "1"})));
    fx.one(
        "agent:x",
        opaque(a, "acme.hello.Spin", Some(json!({"Num": "2"}))),
    );
    fx.log
        .undo(&mut fx.world, &mut fx.reg, author("agent:x"))
        .unwrap();
    assert_eq!(stored(&fx, a, "acme.hello.Spin"), Some(json!({"Num": "1"})));
    fx.log
        .undo(&mut fx.world, &mut fx.reg, author("agent:x"))
        .unwrap();
    assert_eq!(stored(&fx, a, "acme.hello.Spin"), None);
}

#[test]
fn despawn_takes_opaque_values_and_undo_restores_them() {
    let mut fx = Fixture::new();
    let a = fx.entity_id();
    fx.one("agent:x", spawn(a, "A", 1.0));
    fx.one("agent:x", opaque(a, "acme.hello.Spin", Some(json!("x"))));
    let before = fx.hash();
    fx.one("agent:x", EditOp::Despawn { id: a });
    assert_eq!(stored(&fx, a, "acme.hello.Spin"), None);
    assert!(fx.world.resource::<OpaqueTable>().unwrap().of(a).is_none());
    fx.log
        .undo(&mut fx.world, &mut fx.reg, author("agent:x"))
        .unwrap();
    assert_eq!(stored(&fx, a, "acme.hello.Spin"), Some(json!("x")));
    assert_eq!(fx.hash(), before);
    fx.log
        .redo(&mut fx.world, &mut fx.reg, author("agent:x"))
        .unwrap();
    assert!(!fx.world.contains(a));
    assert_eq!(stored(&fx, a, "acme.hello.Spin"), None);
}

#[test]
fn opaque_op_is_refused_for_a_missing_entity_or_a_registered_component() {
    let mut fx = Fixture::new();
    let a = fx.entity_id();
    let missing = fx.log.apply_one(
        &mut fx.world,
        &mut fx.reg,
        author("agent:x"),
        "opaque",
        opaque(a, "acme.hello.Spin", Some(json!(1))),
        &mut fx.ids,
    );
    assert!(
        matches!(missing, Err(CommandError::OpFailed { .. })),
        "{missing:?}"
    );
    fx.one("agent:x", spawn(a, "A", 1.0));
    let typed = fx.log.apply_one(
        &mut fx.world,
        &mut fx.reg,
        author("agent:x"),
        "opaque",
        opaque(a, "Pos", Some(json!(1))),
        &mut fx.ids,
    );
    assert!(
        matches!(typed, Err(CommandError::OpFailed { .. })),
        "{typed:?}"
    );
    assert!(fx.world.resource::<OpaqueTable>().is_none());
}

#[test]
fn empty_opaque_table_leaves_state_hash_unchanged() {
    let mut fx = Fixture::new();
    let a = fx.entity_id();
    fx.one("agent:x", spawn(a, "A", 1.0));
    let plain = fx.world.state_digest().unwrap();
    fx.world.insert_resource(OpaqueTable::default());
    assert_eq!(
        fx.world.state_digest().unwrap(),
        plain,
        "an empty table is not hashed"
    );

    fx.one("agent:x", opaque(a, "acme.hello.Spin", Some(json!("x"))));
    let with = fx.world.state_digest().unwrap();
    assert_ne!(with.world, plain.world, "opaque values feed the hash");
    assert!(
        with.parts.contains_key("@opaque"),
        "{:?}",
        with.parts.keys()
    );
    fx.one("agent:x", opaque(a, "acme.hello.Spin", Some(json!("y"))));
    assert_ne!(
        fx.hash(),
        with.world,
        "a changed opaque value changes the hash"
    );
    fx.log
        .undo(&mut fx.world, &mut fx.reg, author("agent:x"))
        .unwrap();
    assert_eq!(fx.hash(), with.world);
    fx.log
        .undo(&mut fx.world, &mut fx.reg, author("agent:x"))
        .unwrap();
    assert_eq!(
        fx.world.state_digest().unwrap(),
        plain,
        "emptied again: as before"
    );
}
