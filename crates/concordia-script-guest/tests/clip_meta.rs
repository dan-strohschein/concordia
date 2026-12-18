//! M21 21.68: a script reads a rig's clip length by name (gap 99) and a dictionary metadata
//! value as an object (gap 98), both from other entities' components.

use concordia_core::id::{DeterministicIdGen, EntityId, IdSource};
use concordia_reflect::Reflect;
use concordia_reflect::wire::ColumnWriter;
use concordia_script_guest::protocol::meta::NodeMeta;
use concordia_script_guest::protocol::subsystem::pack_rows;
use concordia_script_guest::protocol::{Batch, Column, TickContext, lookup_access};
use concordia_script_guest::{ClipLibrary, RunCtx};
use serde::Serialize;
use serde_json::json;

fn ids(n: usize) -> Vec<EntityId> {
    let mut source = DeterministicIdGen::new(7);
    (0..n).map(|_| source.next_id().unwrap()).collect()
}

/// `value` of `T` as the lookup column for `id`.
fn side<T: Reflect + Serialize>(id: EntityId, value: &T) -> Column {
    let mut writer = ColumnWriter::new(T::type_info(), 1).unwrap();
    writer.write(0, value).unwrap();
    let data = writer.finish().unwrap().into_bytes();
    Column {
        name: lookup_access(T::type_info().name),
        data: pack_rows(&[id], &data),
    }
}

#[test]
fn clip_length_reads_a_named_clips_length() {
    let ids = ids(2);
    let library = ClipLibrary {
        clips: [("attack".to_owned(), "builtin:clip/attack".parse().unwrap())].into(),
        lengths: [("attack".to_owned(), 1.25)].into(),
    };
    let batch = Batch {
        columns: vec![side(ids[0], &library)],
        ..Batch::default()
    };
    let mut sink = |_: &str| {};
    let ctx = RunCtx::new(TickContext::default(), &batch, &mut sink);
    assert_eq!(ctx.clip_length(ids[0], "attack").unwrap(), Some(1.25));
    assert_eq!(ctx.clip_length(ids[0], "nope").unwrap(), None);
    let err = ctx.clip_length(ids[1], "attack").unwrap_err();
    assert!(err.contains("no ClipLibrary"), "{err}");
}

#[test]
fn get_meta_returns_a_dictionary_value() {
    let ids = ids(1);
    let mut meta = NodeMeta::default();
    let strikes = json!({"clip": 0.4, "swing": 0.55});
    meta.set("attack_strikes", strikes.clone()).unwrap();
    let batch = Batch {
        columns: vec![side(ids[0], &meta)],
        ..Batch::default()
    };
    let mut sink = |_: &str| {};
    let ctx = RunCtx::new(TickContext::default(), &batch, &mut sink);
    let got = ctx.get_meta(ids[0], "attack_strikes").unwrap().unwrap();
    assert_eq!(got, strikes);
    assert_eq!(got["clip"].as_f64(), Some(0.4));
}
