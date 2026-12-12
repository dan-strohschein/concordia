//! M21 21.32: the SDK reads a subsystem's one row and other entities' components from the
//! batch's side columns, sees its own subsystem write in the same run, records that write as the
//! `subsystem:<name>` column, and names the missing declaration in its errors.

use concordia_core::id::{DeterministicIdGen, EntityId, IdSource};
use concordia_reflect::Reflect;
use concordia_reflect::wire::ColumnWriter;
use concordia_script_guest::protocol::subsystem::pack_rows;
use concordia_script_guest::protocol::{
    Batch, Column, TickContext, lookup_access, subsystem_access,
};
use concordia_script_guest::{Phase, RunCtx, SubsystemDesc, SubsystemScope, processor};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "t.GameState", default)]
struct GameState {
    score: u32,
    level: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "t.Health", default)]
struct Health {
    hp: f32,
}

fn ids(n: usize) -> Vec<EntityId> {
    let mut source = DeterministicIdGen::new(11);
    (0..n).map(|_| source.next_id().unwrap()).collect()
}

/// `values` of `T` as a side column for `ids`.
fn side<T: Reflect + Serialize>(name: String, ids: &[EntityId], values: &[T]) -> Column {
    let mut writer = ColumnWriter::new(T::type_info(), values.len()).unwrap();
    for (row, v) in values.iter().enumerate() {
        writer.write(row, v).unwrap();
    }
    let data = writer.finish().unwrap().into_bytes();
    Column {
        name,
        data: pack_rows(ids, &data),
    }
}

fn batch() -> (Batch, Vec<EntityId>) {
    let ids = ids(4);
    let state = GameState {
        score: 3,
        level: "forest".into(),
    };
    let health = [Health { hp: 10.0 }, Health { hp: 0.5 }];
    let batch = Batch {
        columns: vec![
            side(subsystem_access("t.GameState"), &ids[..1], &[state]),
            side(lookup_access("t.Health"), &ids[1..3], &health),
        ],
        ..Batch::default()
    };
    (batch, ids)
}

#[test]
fn the_builder_declares_side_access_by_name() {
    let p = processor("t.p", Phase::PostPhysics)
        .reads_subsystem::<GameState>()
        .looks_up::<Health>()
        .writes_subsystem::<Health>()
        .build();
    assert_eq!(p.reads, ["subsystem:t.GameState", "lookup:t.Health"]);
    assert_eq!(p.writes, ["subsystem:t.Health"]);
    let d = SubsystemDesc::game_instance::<GameState>();
    assert_eq!(d.component, "t.GameState");
    assert_eq!(d.scope, SubsystemScope::GameInstance);
    assert_eq!(
        SubsystemDesc::world::<Health>().scope,
        SubsystemScope::World
    );
}

#[test]
fn a_subsystem_reads_at_once_and_sees_this_runs_write() {
    let (batch, ids) = batch();
    let mut sink = |_: &str| {};
    let mut ctx = RunCtx::new(TickContext::default(), &batch, &mut sink);
    let mut state: GameState = ctx.subsystem().unwrap();
    assert_eq!(state.score, 3);
    assert_eq!(ctx.subsystem_id::<GameState>().unwrap(), ids[0]);
    state.score += 1;
    ctx.set_subsystem(&state).unwrap();
    state.score += 1;
    ctx.set_subsystem(&state).unwrap();
    assert_eq!(
        ctx.subsystem::<GameState>().unwrap().score,
        5,
        "its own write"
    );
    let out = ctx.finish();
    assert_eq!(out.writes.len(), 1, "one column, the last write");
    assert_eq!(out.writes[0].name, "subsystem:t.GameState");
}

#[test]
fn lookups_find_other_entities_by_id_read_only() {
    let (batch, ids) = batch();
    let mut sink = |_: &str| {};
    let ctx = RunCtx::new(TickContext::default(), &batch, &mut sink);
    assert_eq!(
        ctx.find_component::<Health>(ids[2]).unwrap(),
        Some(Health { hp: 0.5 })
    );
    assert_eq!(ctx.find_component::<Health>(ids[3]).unwrap(), None);
    let all = ctx.lookup::<Health>().unwrap();
    assert_eq!(all.len(), 2);
    assert!(all.contains(ids[1]) && !all.contains(ids[0]));
    assert_eq!(all.ids(), &ids[1..3]);
}

#[test]
fn missing_declarations_fail_with_a_hint() {
    let batch = Batch::default();
    let mut sink = |_: &str| {};
    let mut ctx = RunCtx::new(TickContext::default(), &batch, &mut sink);
    let err = ctx.subsystem::<GameState>().unwrap_err();
    assert!(err.contains("reads_subsystem"), "{err}");
    let err = ctx.set_subsystem(&GameState::default()).unwrap_err();
    assert!(err.contains("writes_subsystem"), "{err}");
    let err = ctx.find_component::<Health>(ids(1)[0]).unwrap_err();
    assert!(err.contains("looks_up"), "{err}");
}

#[test]
fn a_subsystem_column_without_exactly_one_row_is_an_error() {
    let two = ids(2);
    let batch = Batch {
        columns: vec![side(
            subsystem_access("t.GameState"),
            &two,
            &[GameState::default(), GameState::default()],
        )],
        ..Batch::default()
    };
    let mut sink = |_: &str| {};
    let ctx = RunCtx::new(TickContext::default(), &batch, &mut sink);
    let err = ctx.subsystem::<GameState>().unwrap_err();
    assert!(err.contains("not one"), "{err}");
}
