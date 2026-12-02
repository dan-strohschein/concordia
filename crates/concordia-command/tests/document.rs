//! Document edits (M4 4.10c, J17, D9): a text file changed as an undoable op with a byte-exact
//! undo, journaled with both texts, refused when the file changed behind the log's back.

mod common;

use std::sync::Arc;

use common::{Fixture, author};
use concordia_command::{
    CommandError, Documents, EditOp, Journal, JournalConfig, MemoryDocuments, ProjectDocuments,
    replay_journal, text_hash,
};

const PATH: &str = "graphs/enemy.graph.ron";
/// Odd bytes on purpose: CRLF, trailing spaces, no final newline, non-ASCII.
const OLD: &str = "Graph(\r\n  id: \"a\",   \n)\t ünïcode";
const NEW: &str = "Graph(\n    id: \"b\",\n)\n";

fn edit(before: Option<&str>, after: Option<&str>) -> EditOp {
    EditOp::Document {
        path: PATH.into(),
        before: before.map(str::to_owned),
        after: after.map(str::to_owned),
    }
}

fn fixture(docs: &Arc<MemoryDocuments>) -> Fixture {
    let mut fx = Fixture::new();
    fx.log.attach_documents(docs.clone());
    fx
}

#[test]
fn graph_apply_is_a_transaction_with_actor_and_undoable() {
    let docs = Arc::new(MemoryDocuments::default());
    docs.write(PATH, Some(OLD)).unwrap();
    let mut fx = fixture(&docs);
    let hash = fx.hash();
    fx.one("agent:graphs", edit(Some(OLD), Some(NEW)));
    assert_eq!(docs.read(PATH).unwrap().as_deref(), Some(NEW));
    assert_eq!(fx.hash(), hash, "documents don't change the world");
    let history = fx.log.history(10);
    assert_eq!(history.last().unwrap().actor.to_string(), "agent:graphs");
    fx.log
        .undo(&mut fx.world, &mut fx.reg, author("agent:graphs"))
        .unwrap();
    assert_eq!(
        docs.read(PATH).unwrap().as_deref(),
        Some(OLD),
        "byte for byte"
    );
    fx.log
        .redo(&mut fx.world, &mut fx.reg, author("agent:graphs"))
        .unwrap();
    assert_eq!(docs.read(PATH).unwrap().as_deref(), Some(NEW));
}

#[test]
fn creating_a_document_undoes_to_absent() {
    let docs = Arc::new(MemoryDocuments::default());
    let mut fx = fixture(&docs);
    fx.one("agent:graphs", edit(None, Some(NEW)));
    assert_eq!(docs.read(PATH).unwrap().as_deref(), Some(NEW));
    fx.log
        .undo(&mut fx.world, &mut fx.reg, author("agent:graphs"))
        .unwrap();
    assert_eq!(docs.read(PATH).unwrap(), None);
}

#[test]
fn an_edit_behind_the_logs_back_is_a_conflict() {
    let docs = Arc::new(MemoryDocuments::default());
    docs.write(PATH, Some("someone else's text")).unwrap();
    let mut fx = fixture(&docs);
    let err = fx
        .log
        .apply_one(
            &mut fx.world,
            &mut fx.reg,
            author("agent:graphs"),
            "document",
            edit(Some(OLD), Some(NEW)),
            &mut fx.ids,
        )
        .unwrap_err();
    assert!(matches!(err, CommandError::Document { .. }), "{err}");
    assert!(err.to_string().contains("changed"), "{err}");
    assert_eq!(
        docs.read(PATH).unwrap().as_deref(),
        Some("someone else's text")
    );
    assert!(fx.log.history(10).is_empty(), "a failed op leaves no trace");
}

#[test]
fn document_paths_stay_inside_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let docs = ProjectDocuments::new(dir.path());
    for bad in [
        "",
        "../outside.txt",
        "/etc/passwd",
        "graphs/../../x",
        "a\\b",
    ] {
        assert!(docs.read(bad).is_err(), "{bad:?} must be refused");
        assert!(
            docs.write(bad, Some("x")).is_err(),
            "{bad:?} must be refused"
        );
    }
    docs.write("graphs/new/enemy.graph.ron", Some(NEW)).unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("graphs/new/enemy.graph.ron")).unwrap(),
        NEW
    );
    docs.write("graphs/new/enemy.graph.ron", None).unwrap();
    assert!(!dir.path().join("graphs/new/enemy.graph.ron").exists());
}

#[test]
fn document_ops_need_documents_attached() {
    let mut fx = Fixture::new();
    let err = fx
        .log
        .apply_one(
            &mut fx.world,
            &mut fx.reg,
            author("agent:graphs"),
            "document",
            edit(None, Some(NEW)),
            &mut fx.ids,
        )
        .unwrap_err();
    assert!(matches!(err, CommandError::Document { .. }), "{err}");
}

#[test]
fn document_edits_journal_both_texts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".concordia/journal/scene.cmdlog.jsonl");
    let docs = Arc::new(MemoryDocuments::default());
    docs.write(PATH, Some(OLD)).unwrap();
    let mut fx = fixture(&docs);
    let (journal, _) = Journal::open(&path, JournalConfig::default()).unwrap();
    fx.log.attach_journal(journal);
    fx.one("agent:graphs", edit(Some(OLD), Some(NEW)));
    let text = std::fs::read_to_string(&path).unwrap();
    let line: serde_json::Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
    let flat = line.to_string();
    assert!(
        flat.contains(&serde_json::to_string(OLD).unwrap()),
        "{flat}"
    );
    assert!(
        flat.contains(&serde_json::to_string(NEW).unwrap()),
        "{flat}"
    );
    // Replay rebuilds the world without touching files (they already hold the final text).
    let (_, loaded) = Journal::open(&path, JournalConfig::default()).unwrap();
    let mut fresh = Fixture::new();
    replay_journal(&loaded.entries, &mut fresh.world, &mut fresh.reg).unwrap();
    assert_eq!(fresh.hash(), fx.hash());
}

// M12 12.8 (R4): journaling, all-or-nothing undo/redo/abort, and changes reported to the engine.

const OTHER: &str = "rigs/arm.rig.ron";

fn edit_at(path: &str, before: Option<&str>, after: Option<&str>) -> EditOp {
    EditOp::Document {
        path: path.into(),
        before: before.map(str::to_owned),
        after: after.map(str::to_owned),
    }
}

/// Commits "spawn an entity, edit two documents" as one transaction; returns the entity.
fn mixed_commit(fx: &mut Fixture) -> concordia_core::id::EntityId {
    let id = fx.entity_id();
    fx.log
        .begin(&fx.world, author("agent:rigger"), "rig setup", &mut fx.ids)
        .unwrap();
    for op in [
        common::spawn(id, "arm", 1.0),
        edit_at(PATH, Some(OLD), Some(NEW)),
        edit_at(OTHER, None, Some("Rig()\n")),
    ] {
        fx.log.apply(&mut fx.world, &mut fx.reg, op).unwrap();
    }
    fx.log.commit(&mut fx.world, &mut fx.reg).unwrap();
    id
}

fn conflict_path(err: &CommandError) -> &str {
    match err {
        CommandError::Document {
            path,
            conflict: Some(_),
            ..
        } => path,
        other => panic!("expected a document conflict, got {other:?}"),
    }
}

#[test]
fn document_edit_is_journaled_with_its_actor() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".concordia/journal/scene.cmdlog.jsonl");
    let docs = Arc::new(MemoryDocuments::default());
    docs.write(PATH, Some(OLD)).unwrap();
    let mut fx = fixture(&docs);
    let (journal, _) = Journal::open(&path, JournalConfig::default()).unwrap();
    fx.log.attach_journal(journal);
    fx.one("agent:rigger#2", edit(Some(OLD), Some(NEW)));
    let (_, loaded) = Journal::open(&path, JournalConfig::default()).unwrap();
    let entry = loaded.entries.last().unwrap();
    let concordia_command::Event::Commit { actor, ops, .. } = &entry.event else {
        panic!("expected a commit, got {:?}", entry.event);
    };
    assert_eq!(actor.to_string(), "agent:rigger#2");
    assert_eq!(ops.len(), 1);
    assert_eq!(ops[0].op, edit(Some(OLD), Some(NEW)));
    assert_eq!(ops[0].inverse, vec![edit(Some(NEW), Some(OLD))]);
}

#[test]
fn mixed_transaction_reverts_all_or_nothing() {
    let docs = Arc::new(MemoryDocuments::default());
    docs.write(PATH, Some(OLD)).unwrap();
    let mut fx = fixture(&docs);
    let empty = fx.hash();
    let id = mixed_commit(&mut fx);
    let full = fx.hash();
    // Undo reverts OTHER first, then fails on PATH: OTHER must come back.
    docs.write(PATH, Some("edited outside")).unwrap();
    let err = fx
        .log
        .undo(&mut fx.world, &mut fx.reg, author("human:dan"))
        .unwrap_err();
    assert_eq!(conflict_path(&err), PATH, "{err}");
    assert_eq!(docs.read(OTHER).unwrap().as_deref(), Some("Rig()\n"));
    assert_eq!(fx.hash(), full, "the entity is still there");
    assert!(fx.world.contains(id));
    assert!(fx.log.can_undo(), "the transaction stays undoable");
    assert_eq!(
        fx.log.history(10).len(),
        1,
        "a refused undo records nothing"
    );
    // Put the file back: the whole transaction undoes.
    docs.write(PATH, Some(NEW)).unwrap();
    fx.log
        .undo(&mut fx.world, &mut fx.reg, author("human:dan"))
        .unwrap();
    assert_eq!(fx.hash(), empty);
    assert_eq!(docs.read(PATH).unwrap().as_deref(), Some(OLD));
    assert_eq!(docs.read(OTHER).unwrap(), None);
    // Redo applies the entity and PATH, then fails on OTHER: both must go back.
    docs.write(OTHER, Some("made outside")).unwrap();
    let err = fx
        .log
        .redo(&mut fx.world, &mut fx.reg, author("human:dan"))
        .unwrap_err();
    assert_eq!(conflict_path(&err), OTHER, "{err}");
    assert_eq!(docs.read(PATH).unwrap().as_deref(), Some(OLD));
    assert_eq!(fx.hash(), empty, "the entity is not back");
    assert!(fx.log.can_redo(), "the transaction stays redoable");
    docs.write(OTHER, None).unwrap();
    fx.log
        .redo(&mut fx.world, &mut fx.reg, author("human:dan"))
        .unwrap();
    assert_eq!(fx.hash(), full);
    assert_eq!(docs.read(PATH).unwrap().as_deref(), Some(NEW));
}

#[test]
fn a_refused_abort_keeps_the_transaction_open_and_whole() {
    let docs = Arc::new(MemoryDocuments::default());
    let mut fx = fixture(&docs);
    let empty = fx.hash();
    let id = fx.entity_id();
    fx.log
        .begin(&fx.world, author("agent:rigger"), "rig setup", &mut fx.ids)
        .unwrap();
    fx.log
        .apply(
            &mut fx.world,
            &mut fx.reg,
            edit_at(OTHER, None, Some("Rig()\n")),
        )
        .unwrap();
    fx.log
        .apply(&mut fx.world, &mut fx.reg, common::spawn(id, "arm", 1.0))
        .unwrap();
    docs.write(OTHER, Some("made outside")).unwrap();
    let err = fx
        .log
        .abort(&mut fx.world, &mut fx.reg, "aborted")
        .unwrap_err();
    assert_eq!(conflict_path(&err), OTHER, "{err}");
    assert!(fx.world.contains(id), "the entity was put back");
    assert!(
        fx.log.open_txn().is_some(),
        "still open, so it can be aborted again"
    );
    docs.write(OTHER, Some("Rig()\n")).unwrap();
    fx.log.abort(&mut fx.world, &mut fx.reg, "aborted").unwrap();
    assert_eq!(fx.hash(), empty);
    assert_eq!(docs.read(OTHER).unwrap(), None);
}

#[test]
fn changed_documents_are_reported_with_their_actor() {
    let docs = Arc::new(MemoryDocuments::default());
    docs.write(PATH, Some(OLD)).unwrap();
    let mut fx = fixture(&docs);
    let paths = |fx: &mut Fixture| -> Vec<(String, String)> {
        fx.log
            .take_changed_documents()
            .into_iter()
            .map(|c| (c.path, c.actor.to_string()))
            .collect()
    };
    fx.one("agent:rigger", edit(Some(OLD), Some(NEW)));
    assert_eq!(
        paths(&mut fx),
        [(PATH.to_owned(), "agent:rigger".to_owned())]
    );
    assert!(paths(&mut fx).is_empty(), "taken once");
    fx.log
        .undo(&mut fx.world, &mut fx.reg, author("human:dan"))
        .unwrap();
    assert_eq!(paths(&mut fx), [(PATH.to_owned(), "human:dan".to_owned())]);
    fx.log
        .redo(&mut fx.world, &mut fx.reg, author("agent:other"))
        .unwrap();
    assert_eq!(
        paths(&mut fx),
        [(PATH.to_owned(), "agent:other".to_owned())]
    );
    let id = fx.entity_id();
    fx.one("agent:rigger", common::spawn(id, "arm", 1.0));
    assert!(paths(&mut fx).is_empty(), "entity edits change no document");
    // Inside an explicit transaction: reported when written, and again when aborted.
    fx.log
        .begin(&fx.world, author("agent:txn"), "try", &mut fx.ids)
        .unwrap();
    fx.log
        .apply(
            &mut fx.world,
            &mut fx.reg,
            edit_at(OTHER, None, Some("Rig()\n")),
        )
        .unwrap();
    assert_eq!(paths(&mut fx), [(OTHER.to_owned(), "agent:txn".to_owned())]);
    fx.log.abort(&mut fx.world, &mut fx.reg, "aborted").unwrap();
    assert_eq!(paths(&mut fx), [(OTHER.to_owned(), "agent:txn".to_owned())]);
}

#[test]
fn a_path_changed_twice_is_reported_once_with_the_latest_actor() {
    let docs = Arc::new(MemoryDocuments::default());
    docs.write(PATH, Some(OLD)).unwrap();
    let mut fx = fixture(&docs);
    fx.one("agent:rigger", edit(Some(OLD), Some(NEW)));
    fx.log
        .undo(&mut fx.world, &mut fx.reg, author("human:dan"))
        .unwrap();
    let changes = fx.log.take_changed_documents();
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!(changes[0].path, PATH);
    assert_eq!(changes[0].actor.to_string(), "human:dan");
}

#[test]
fn conflict_names_both_hashes() {
    let docs = Arc::new(MemoryDocuments::default());
    docs.write(PATH, Some(OLD)).unwrap();
    let mut fx = fixture(&docs);
    fx.one("agent:rigger", edit(Some(OLD), Some(NEW)));
    docs.write(PATH, Some("edited outside")).unwrap();
    let err = fx
        .log
        .undo(&mut fx.world, &mut fx.reg, author("human:dan"))
        .unwrap_err();
    let CommandError::Document {
        conflict: Some(conflict),
        ..
    } = &err
    else {
        panic!("{err:?}");
    };
    assert_eq!(conflict.expected.as_deref(), Some(text_hash(NEW).as_str()));
    assert_eq!(
        conflict.found.as_deref(),
        Some(text_hash("edited outside").as_str())
    );
    assert_eq!(text_hash("a").len(), 64, "BLAKE3 as hex");
    docs.write(PATH, None).unwrap();
    let err = fx
        .log
        .undo(&mut fx.world, &mut fx.reg, author("human:dan"))
        .unwrap_err();
    let CommandError::Document {
        conflict: Some(conflict),
        ..
    } = &err
    else {
        panic!("{err:?}");
    };
    assert_eq!(conflict.found, None, "absent: no hash");
}

#[test]
fn redo_refusal_unwinds_dependent_ops_newest_first() {
    let docs = Arc::new(MemoryDocuments::default());
    let mut fx = fixture(&docs);
    let empty = fx.hash();
    let id = fx.entity_id();
    fx.log
        .begin(&fx.world, author("agent:rigger"), "rig setup", &mut fx.ids)
        .unwrap();
    for op in [
        common::spawn(id, "arm", 1.0),
        common::set_pos(id, 2.0),
        edit_at(OTHER, None, Some("Rig()\n")),
    ] {
        fx.log.apply(&mut fx.world, &mut fx.reg, op).unwrap();
    }
    fx.log.commit(&mut fx.world, &mut fx.reg).unwrap();
    fx.log
        .undo(&mut fx.world, &mut fx.reg, author("human:dan"))
        .unwrap();
    docs.write(OTHER, Some("made outside")).unwrap();
    // Redo spawns, sets, then is refused on OTHER: the set must go back before the spawn.
    let err = fx
        .log
        .redo(&mut fx.world, &mut fx.reg, author("human:dan"))
        .unwrap_err();
    assert_eq!(conflict_path(&err), OTHER, "{err}");
    assert_eq!(fx.hash(), empty);
    assert!(fx.log.can_redo());
}

#[test]
fn a_failed_op_whose_rollback_is_refused_reports_the_file() {
    let docs = Arc::new(MemoryDocuments::default());
    let mut fx = fixture(&docs);
    fx.log
        .begin(&fx.world, author("agent:rigger"), "rig setup", &mut fx.ids)
        .unwrap();
    fx.log
        .apply(
            &mut fx.world,
            &mut fx.reg,
            edit_at(OTHER, None, Some("Rig()\n")),
        )
        .unwrap();
    docs.write(OTHER, Some("made outside")).unwrap();
    let missing = fx.entity_id();
    let err = fx
        .log
        .apply(&mut fx.world, &mut fx.reg, common::set_pos(missing, 1.0))
        .unwrap_err();
    assert_eq!(
        conflict_path(&err),
        OTHER,
        "the refused rollback, not the op: {err}"
    );
    assert!(fx.log.open_txn().is_some(), "still open and whole");
}

#[test]
fn creating_over_an_existing_file_names_no_expected_hash() {
    let docs = Arc::new(MemoryDocuments::default());
    docs.write(PATH, Some("already here")).unwrap();
    let mut fx = fixture(&docs);
    let err = fx
        .log
        .apply_one(
            &mut fx.world,
            &mut fx.reg,
            author("agent:rigger"),
            "document",
            edit(None, Some(NEW)),
            &mut fx.ids,
        )
        .unwrap_err();
    let CommandError::Document {
        conflict: Some(conflict),
        ..
    } = &err
    else {
        panic!("{err:?}");
    };
    assert_eq!(conflict.expected, None, "expected absent: no hash");
    assert_eq!(conflict.found, Some(text_hash("already here")));
}

/// Memory documents that refuse every write after the first `allowed`.
#[derive(Debug)]
struct FailingWrites {
    inner: MemoryDocuments,
    allowed: std::sync::atomic::AtomicUsize,
}

impl Documents for FailingWrites {
    fn read(&self, path: &str) -> Result<Option<String>, String> {
        self.inner.read(path)
    }

    fn write(&self, path: &str, text: Option<&str>) -> Result<(), String> {
        use std::sync::atomic::Ordering;
        let left = self.allowed.load(Ordering::SeqCst);
        if left == 0 {
            return Err("disk refused the write".into());
        }
        self.allowed.store(left - 1, Ordering::SeqCst);
        self.inner.write(path, text)
    }
}

#[test]
fn a_restore_that_also_fails_is_reported_as_inconsistent() {
    let docs = Arc::new(FailingWrites {
        inner: MemoryDocuments::default(),
        allowed: usize::MAX.into(),
    });
    docs.write(PATH, Some(OLD)).unwrap();
    let mut fx = Fixture::new();
    fx.log.attach_documents(docs.clone());
    fx.log
        .begin(&fx.world, author("agent:rigger"), "two files", &mut fx.ids)
        .unwrap();
    for op in [
        edit_at(PATH, Some(OLD), Some(NEW)),
        edit_at(OTHER, None, Some("Rig()\n")),
    ] {
        fx.log.apply(&mut fx.world, &mut fx.reg, op).unwrap();
    }
    fx.log.commit(&mut fx.world, &mut fx.reg).unwrap();
    docs.inner.write(PATH, Some("edited outside")).unwrap();
    // Undo reverts OTHER (one write allowed), is refused on PATH, and can't put OTHER back.
    docs.allowed.store(1, std::sync::atomic::Ordering::SeqCst);
    let err = fx
        .log
        .undo(&mut fx.world, &mut fx.reg, author("human:dan"))
        .unwrap_err();
    assert!(
        err.to_string().contains("rollback failed"),
        "a broken restore is not a plain refusal: {err}"
    );
}
