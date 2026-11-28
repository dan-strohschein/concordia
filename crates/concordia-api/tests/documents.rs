//! Text documents written by methods (recipes, garments, graphs): `Engine::read_text` and
//! `Engine::write_text` make one undoable edit by the caller's actor, and none for the same text.

mod common;

use std::time::Instant;

use common::Harness;
use concordia_api::CallCtx;
use serde_json::json;

const PATH: &str = "things/a.thing.ron";
const EXT: &str = ".thing.ron";

#[test]
fn write_text_is_one_undoable_edit_and_skips_unchanged_text() {
    let mut h = Harness::new().ready();
    let ctx = CallCtx {
        session: h.session,
        actor: Some("agent:test".parse().unwrap()),
        now: Instant::now(),
    };
    assert_eq!(
        h.engine.read_text(PATH, EXT).unwrap(),
        None,
        "not there yet"
    );
    assert!(
        h.engine
            .write_text(&ctx, "thing.make", PATH, EXT, "(a: 1)\n")
            .unwrap()
    );
    assert_eq!(
        h.engine.read_text(PATH, EXT).unwrap().as_deref(),
        Some("(a: 1)\n")
    );
    assert!(
        !h.engine
            .write_text(&ctx, "thing.make", PATH, EXT, "(a: 1)\n")
            .unwrap(),
        "the same text is no edit"
    );
    assert!(
        h.engine
            .write_text(&ctx, "thing.make", PATH, EXT, "(a: 2)\n")
            .unwrap()
    );
    h.ok("txn.undo", json!({}));
    assert_eq!(
        h.engine.read_text(PATH, EXT).unwrap().as_deref(),
        Some("(a: 1)\n"),
        "one step back"
    );
    assert!(
        h.engine.read_text("../out.thing.ron", EXT).is_err(),
        "inside the project only"
    );
    assert!(
        h.engine.read_text("things/a.ron", EXT).is_err(),
        "its extension only"
    );
}
