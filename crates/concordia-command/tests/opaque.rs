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
fn opaque_op_is_refused_for_a_missing_entity_or_a_component_it_holds_typed() {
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

    // A registered type the entity doesn't hold (a plugin disabled live) is stored (review C1).
    let b = fx.entity_id();
    let name_only = EditOp::Spawn {
        id: b,
        components: [("Name".to_owned(), json!("B"))].into(),
    };
    fx.one("agent:x", name_only);
    fx.one("agent:x", opaque(b, "Pos", Some(json!(1))));
    assert_eq!(stored(&fx, b, "Pos"), Some(json!(1)));
    assert_eq!(stored(&fx, a, "Pos"), None);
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

fn ids(n: u64) -> Vec<concordia_core::id::EntityId> {
    use concordia_core::id::IdSource;
    let mut source = concordia_core::id::DeterministicIdGen::new(n);
    (0..2).map(|_| source.next_id().unwrap()).collect()
}

/// A world with entities `ids` and the opaque `values` stored in the given order.
fn world_with(
    ids: &[concordia_core::id::EntityId],
    values: &[(usize, &str, Value)],
) -> concordia_terra::World {
    let mut world = concordia_terra::World::new();
    for id in ids {
        world.spawn_with_id(*id).unwrap();
    }
    for (at, name, value) in values {
        OpaqueTable::in_world(&mut world).set(ids[*at], name, Some(value.clone()));
    }
    world
}

#[test]
fn opaque_hash_is_independent_of_insertion_order_and_names_the_value() {
    let e = ids(3);
    let entries = [
        (0, "acme.hello.B", json!("x")),
        (0, "acme.hello.A", json!(1)),
        (1, "acme.hello.A", json!([true])),
    ];
    let forward = world_with(&e, &entries);
    let mut reversed_entries = entries.clone();
    reversed_entries.reverse();
    let reversed = world_with(&e, &reversed_entries);
    assert_eq!(
        forward.state_digest().unwrap(),
        reversed.state_digest().unwrap(),
        "sorted by entity, then name"
    );
    let renamed = world_with(
        &e,
        &[
            (0, "acme.hello.C", json!("x")),
            (0, "acme.hello.A", json!(1)),
            (1, "acme.hello.A", json!([true])),
        ],
    );
    assert_ne!(
        forward.state_hash().unwrap(),
        renamed.state_hash().unwrap(),
        "the same bytes under another name hash differently"
    );
    let moved = world_with(
        &e,
        &[
            (1, "acme.hello.B", json!("x")),
            (0, "acme.hello.A", json!(1)),
            (1, "acme.hello.A", json!([true])),
        ],
    );
    assert_ne!(
        forward.state_hash().unwrap(),
        moved.state_hash().unwrap(),
        "the same value on another entity hashes differently"
    );
}

#[test]
fn opaque_table_reads_by_entity_and_name() {
    let e = ids(4);
    let mut table = OpaqueTable::default();
    assert!(table.is_empty());
    table.set(e[0], "acme.hello.A", Some(json!(1)));
    table.set(e[0], "acme.hello.B", Some(json!(2)));
    table.set(e[1], "acme.hello.A", Some(json!(3)));
    assert_eq!(table.get(e[0], "acme.hello.B"), Some(&json!(2)));
    assert_eq!(table.get(e[1], "acme.hello.A"), Some(&json!(3)));
    assert_eq!(table.get(e[1], "acme.hello.B"), None);
    assert_eq!(table.of(e[0]).unwrap().len(), 2);
    assert_eq!(table.of(e[1]).unwrap().len(), 1);
    assert_eq!(
        table.set(e[0], "acme.hello.A", None),
        Some(json!(1)),
        "clearing returns the old value"
    );
    assert_eq!(table.set(e[1], "acme.hello.A", None), Some(json!(3)));
    assert!(table.of(e[1]).is_none(), "an emptied entity is dropped");
    assert_eq!(table.take(e[0]).len(), 1);
    assert!(table.is_empty());
}

#[test]
fn opaque_op_names_its_entity_and_labels_its_transaction() {
    let mut fx = Fixture::new();
    let a = fx.entity_id();
    fx.one("agent:x", spawn(a, "A", 1.0));
    let op = opaque(a, "acme.hello.Spin", Some(json!(1)));
    assert_eq!(op.entity(), Some(a), "events list the touched entity");
    assert_eq!(op.default_label(), "opaque");
    fx.one("agent:x", op);
    let last = fx.log.history(1).pop().unwrap();
    assert_eq!(last.label, "opaque", "history shows the implicit label");
}
