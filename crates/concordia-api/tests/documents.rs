//! Text documents written by methods (recipes, garments, graphs): `Engine::read_text` and
//! `Engine::write_text` make one undoable edit by the caller's actor, and none for the same text.

mod common;

use std::sync::{Arc, Mutex};
use std::time::Instant;

use common::Harness;
use concordia_api::{ApiErrorKind, CallCtx, Engine, EngineModule};
use concordia_command::{DocumentChange, text_hash};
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

// M12 12.8 (R4): document edits through txn.undo / txn.redo / txn.abort, on disk.

/// Odd bytes on purpose: CRLF, trailing spaces, no final newline, non-ASCII.
const OLD: &str = "Rig(\r\n  units: [],   \n)\t ünïcode";
const NEW: &str = "Rig(\n    units: [\"aim\"],\n)\n";
const RIG: &str = "rigs/arm.thing.ron";

fn ctx(h: &Harness) -> CallCtx {
    CallCtx {
        session: h.session,
        actor: Some("agent:test".parse().unwrap()),
        now: Instant::now(),
    }
}

fn write(h: &mut Harness, path: &str, text: &str) {
    let ctx = ctx(h);
    assert!(
        h.engine
            .write_text(&ctx, "rig.apply", path, EXT, text)
            .unwrap()
    );
}

fn on_disk(h: &Harness, path: &str) -> Option<Vec<u8>> {
    std::fs::read(h.dir.path().join(path)).ok()
}

/// A rig file holding OLD, then NEW written by `agent:test`.
fn edited() -> Harness {
    let mut h = Harness::new().ready();
    std::fs::create_dir_all(h.dir.path().join("rigs")).unwrap();
    std::fs::write(h.dir.path().join(RIG), OLD).unwrap();
    write(&mut h, RIG, NEW);
    h
}

#[test]
fn undo_restores_the_document_byte_identical() {
    let mut h = edited();
    assert_eq!(on_disk(&h, RIG).unwrap(), NEW.as_bytes());
    h.ok("txn.undo", json!({}));
    assert_eq!(on_disk(&h, RIG).unwrap(), OLD.as_bytes(), "byte for byte");
}

#[test]
fn redo_reapplies_the_document_edit() {
    let mut h = edited();
    h.ok("txn.undo", json!({}));
    let redone = h.ok("txn.redo", json!({"actor": "human:dan"}));
    assert_eq!(redone["label"], "rig.apply");
    assert_eq!(redone["by"], "human:dan");
    assert_eq!(on_disk(&h, RIG).unwrap(), NEW.as_bytes());
}

#[test]
fn entity_and_document_edits_undo_together() {
    let mut h = Harness::new().ready();
    let txn = h.ok("txn.begin", json!({"label": "add a rig"}))["txn"].clone();
    let id = h.spawn("Arm", 0.0);
    write(&mut h, RIG, NEW);
    h.ok("txn.commit", json!({ "txn": txn }));
    let history = h.ok("txn.history", json!({}))["entries"].clone();
    assert_eq!(
        history.as_array().unwrap().len(),
        1,
        "one commit: {history}"
    );
    h.ok("txn.undo", json!({}));
    assert_eq!(on_disk(&h, RIG), None, "the rig file is gone");
    let got = h.call("entity.get", json!({"id": id}));
    assert!(got.is_err(), "and so is the entity: {got:?}");
    h.ok("txn.redo", json!({}));
    assert_eq!(on_disk(&h, RIG).unwrap(), NEW.as_bytes());
    h.ok("entity.get", json!({"id": id}));
}

#[test]
fn undo_after_an_external_change_is_refused_naming_the_file() {
    let mut h = edited();
    std::fs::write(h.dir.path().join(RIG), "edited in a text editor").unwrap();
    let err = h.err("txn.undo", json!({}));
    assert_eq!(err.kind, ApiErrorKind::TxnConflict, "{err:?}");
    assert!(err.message.contains(RIG), "{}", err.message);
    assert_eq!(
        on_disk(&h, RIG).unwrap(),
        b"edited in a text editor",
        "the outside edit is kept"
    );
    std::fs::write(h.dir.path().join(RIG), NEW).unwrap();
    h.ok("txn.undo", json!({}));
    assert_eq!(
        on_disk(&h, RIG).unwrap(),
        OLD.as_bytes(),
        "undoable once it is back"
    );
}

#[test]
fn conflict_names_both_hashes() {
    let mut h = edited();
    std::fs::write(h.dir.path().join(RIG), "edited in a text editor").unwrap();
    let err = h.err("txn.undo", json!({}));
    assert_eq!(err.kind, ApiErrorKind::TxnConflict);
    assert_eq!(err.code(), -32005, "no new error code");
    let data = &err.data.extra;
    assert_eq!(data["path"], RIG);
    assert_eq!(data["expected"], text_hash(NEW));
    assert_eq!(data["found"], text_hash("edited in a text editor"));
}

#[test]
fn aborted_transaction_leaves_no_file_written() {
    let mut h = Harness::new().ready();
    let txn = h.ok("txn.begin", json!({"label": "try a rig"}))["txn"].clone();
    write(&mut h, RIG, NEW);
    assert!(on_disk(&h, RIG).is_some(), "written while open");
    h.ok("txn.abort", json!({ "txn": txn }));
    assert_eq!(on_disk(&h, RIG), None);
}

#[test]
fn a_refused_abort_keeps_the_transaction_with_its_session() {
    let mut h = Harness::new().ready();
    let txn = h.ok("txn.begin", json!({"label": "try a rig"}))["txn"].clone();
    write(&mut h, RIG, NEW);
    std::fs::write(h.dir.path().join(RIG), "edited in a text editor").unwrap();
    let err = h.err("txn.abort", json!({ "txn": txn }));
    assert_eq!(err.kind, ApiErrorKind::TxnConflict, "{err:?}");
    assert_eq!(err.data.extra["path"], RIG);
    std::fs::write(h.dir.path().join(RIG), NEW).unwrap();
    h.ok("txn.abort", json!({ "txn": txn }));
    assert_eq!(on_disk(&h, RIG), None);
}

#[test]
fn journal_replay_on_open_restores_document_history() {
    let mut h = edited();
    h.ok("scene.save", json!({}));
    let dir = std::mem::replace(&mut h.dir, tempfile::tempdir().unwrap());
    drop(h);
    let mut again = Harness::with_config(dir, |_| {});
    again.ok(
        "session.open",
        json!({"client": "test", "actor": "human:dan"}),
    );
    let opened = again.ok("scene.open", json!({"path": "scenes/test.scene.ron"}));
    assert_eq!(opened["history"], "restored");
    let history = again.ok("txn.history", json!({}))["entries"].clone();
    let commit = history
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "commit")
        .unwrap();
    assert_eq!(commit["actor"], "agent:test", "{commit}");
    assert_eq!(commit["label"], "rig.apply");
    again.ok("txn.undo", json!({}));
    assert_eq!(
        on_disk(&again, RIG).unwrap(),
        OLD.as_bytes(),
        "byte for byte"
    );
    again.ok("txn.redo", json!({}));
    assert_eq!(on_disk(&again, RIG).unwrap(), NEW.as_bytes());
}

/// Records the document changes the engine reports.
#[derive(Debug, Default)]
struct Watcher(Mutex<Vec<(String, String)>>);

impl EngineModule for Watcher {
    fn name(&self) -> &'static str {
        "watcher"
    }

    fn documents_changed(&self, _: &mut Engine, changes: &[DocumentChange]) {
        let mut seen = self.0.lock().unwrap();
        seen.extend(
            changes
                .iter()
                .map(|c| (c.path.clone(), c.actor.to_string())),
        );
    }
}

#[test]
fn document_changes_reach_modules_after_commit_undo_redo_and_abort() {
    let watcher = Arc::new(Watcher::default());
    let dir = tempfile::tempdir().unwrap();
    let module = watcher.clone();
    let mut h = Harness::with_config(dir, move |c| c.modules = vec![module]).ready();
    let take = || std::mem::take(&mut *watcher.0.lock().unwrap());
    let seen = |actor: &str| vec![(RIG.to_owned(), actor.to_owned())];
    write(&mut h, RIG, NEW);
    assert_eq!(take(), seen("agent:test"), "a commit");
    h.ok("txn.undo", json!({"actor": "human:dan"}));
    assert_eq!(take(), seen("human:dan"), "an undo");
    h.ok("txn.redo", json!({}));
    assert_eq!(take(), seen("agent:test"), "a redo");
    let txn = h.ok("txn.begin", json!({"label": "try"}))["txn"].clone();
    write(&mut h, RIG, OLD);
    assert_eq!(
        take(),
        seen("agent:test"),
        "an edit inside a transaction, when it is written"
    );
    h.ok("txn.abort", json!({ "txn": txn }));
    assert_eq!(take(), seen("agent:test"), "an abort");
    h.spawn("Arm", 0.0);
    assert!(take().is_empty(), "entity edits change no document");
}

/// A harness whose engine reports document changes to the returned watcher.
fn watched() -> (Harness, Arc<Watcher>) {
    let watcher = Arc::new(Watcher::default());
    let module = watcher.clone();
    let dir = tempfile::tempdir().unwrap();
    let h = Harness::with_config(dir, move |c| c.modules = vec![module]).ready();
    (h, watcher)
}

fn taken(watcher: &Watcher) -> Vec<(String, String)> {
    std::mem::take(&mut *watcher.0.lock().unwrap())
}

#[test]
fn closing_a_session_reports_the_documents_its_abort_restored() {
    let (mut h, watcher) = watched();
    let other = h.engine.open_session();
    h.engine
        .call(
            other,
            "session.open",
            json!({"client": "b", "actor": "agent:b"}),
        )
        .unwrap();
    h.engine
        .call(other, "txn.begin", json!({"label": "try"}))
        .unwrap();
    let ctx = CallCtx {
        session: other,
        actor: Some("agent:b".parse().unwrap()),
        now: Instant::now(),
    };
    h.engine
        .write_text(&ctx, "rig.apply", RIG, EXT, NEW)
        .unwrap();
    taken(&watcher);
    h.engine.close_session(other);
    assert_eq!(on_disk(&h, RIG), None, "aborted");
    assert_eq!(taken(&watcher), [(RIG.to_owned(), "agent:b".to_owned())]);
}

#[test]
fn a_timed_out_transaction_reports_the_documents_its_abort_restored() {
    let (mut h, watcher) = watched();
    h.ok("txn.begin", json!({"label": "try"}));
    write(&mut h, RIG, NEW);
    taken(&watcher);
    h.engine
        .poll(Instant::now() + std::time::Duration::from_secs(1000));
    assert_eq!(on_disk(&h, RIG), None, "aborted");
    assert_eq!(taken(&watcher), [(RIG.to_owned(), "agent:test".to_owned())]);
}

#[test]
fn a_refused_timeout_abort_is_retried_one_timeout_later() {
    let mut h = Harness::new().ready();
    h.ok("txn.begin", json!({"label": "try"}));
    write(&mut h, RIG, NEW);
    std::fs::write(h.dir.path().join(RIG), "edited in a text editor").unwrap();
    let timeout = std::time::Duration::from_secs(120);
    let first = Instant::now() + timeout + std::time::Duration::from_secs(1);
    h.engine.poll(first);
    assert!(on_disk(&h, RIG).is_some(), "refused: nothing reverted");
    std::fs::write(h.dir.path().join(RIG), NEW).unwrap();
    h.engine.poll(first + std::time::Duration::from_secs(1));
    assert!(
        on_disk(&h, RIG).is_some(),
        "not retried before another timeout"
    );
    h.engine
        .poll(first + timeout + std::time::Duration::from_secs(1));
    assert_eq!(
        on_disk(&h, RIG),
        None,
        "retried a timeout later, held all along"
    );
}

#[test]
fn a_rolled_back_transaction_frees_the_scene_for_other_sessions() {
    let mut h = Harness::new().ready();
    h.ok("txn.begin", json!({"label": "try"}));
    let ctx = ctx(&h);
    let missing = "0193b0f2-0000-7000-8000-00000000abcd".parse().unwrap();
    let failed = h.engine.commit_edits(
        &ctx,
        "despawn",
        vec![concordia_command::EditOp::Despawn { id: missing }],
    );
    assert!(failed.is_err(), "the op fails inside the log");
    let other = h.engine.open_session();
    h.engine
        .call(
            other,
            "session.open",
            json!({"client": "b", "actor": "agent:b"}),
        )
        .unwrap();
    let spawned = h
        .engine
        .call(other, "entity.spawn", json!({"components": {"Name": "B"}}));
    assert!(spawned.is_ok(), "no stale hold: {spawned:?}");
}
