//! Binary file edits (M5 5.1): a project file's bytes changed as an undoable op that names
//! content hashes; the bytes live in the documents' blob store, so the journal stays small.

mod common;

use std::sync::Arc;

use common::{Fixture, author};
use concordia_command::{CommandError, Documents, EditOp, MemoryDocuments, ProjectDocuments};

const PATH: &str = "imported/assets/crate.png";
const BYTES: &[u8] = &[0x89, b'P', b'N', b'G', 0, 1, 2, 255];

fn copy(before: Option<String>, after: Option<String>) -> EditOp {
    EditOp::File {
        path: PATH.into(),
        before,
        after,
    }
}

fn fixture(docs: &Arc<MemoryDocuments>) -> Fixture {
    let mut fx = Fixture::new();
    fx.log.attach_documents(docs.clone());
    fx
}

#[test]
fn binary_file_copy_is_undoable_and_redoable_from_its_blob() {
    let docs = Arc::new(MemoryDocuments::default());
    let key = docs.put_blob(BYTES).unwrap();
    let mut fx = fixture(&docs);
    fx.one("agent:porter#1", copy(None, Some(key)));
    assert_eq!(docs.read_bytes(PATH).unwrap().as_deref(), Some(BYTES));
    fx.log
        .undo(&mut fx.world, &mut fx.reg, author("agent:porter#1"))
        .unwrap();
    assert_eq!(docs.read_bytes(PATH).unwrap(), None, "undo removes it");
    fx.log
        .redo(&mut fx.world, &mut fx.reg, author("agent:porter#1"))
        .unwrap();
    assert_eq!(docs.read_bytes(PATH).unwrap().as_deref(), Some(BYTES));
    let changes = fx.log.take_changed_documents();
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert_eq!(changes[0].path, PATH);
}

#[test]
fn binary_file_changed_behind_the_logs_back_is_a_conflict() {
    let docs = Arc::new(MemoryDocuments::default());
    docs.write_bytes(PATH, Some(b"theirs")).unwrap();
    let key = docs.put_blob(BYTES).unwrap();
    let mut fx = fixture(&docs);
    let err = fx
        .log
        .apply_one(
            &mut fx.world,
            &mut fx.reg,
            author("agent:porter"),
            "file",
            copy(None, Some(key)),
            &mut fx.ids,
        )
        .unwrap_err();
    let CommandError::Document { conflict, .. } = &err else {
        panic!("{err}");
    };
    assert!(conflict.is_some(), "{err}");
    assert_eq!(
        docs.read_bytes(PATH).unwrap().as_deref(),
        Some(&b"theirs"[..])
    );
}

#[test]
fn binary_file_needs_its_blob() {
    let docs = Arc::new(MemoryDocuments::default());
    let mut fx = fixture(&docs);
    let missing = "0".repeat(64);
    let err = fx
        .log
        .apply_one(
            &mut fx.world,
            &mut fx.reg,
            author("agent:porter"),
            "file",
            copy(None, Some(missing)),
            &mut fx.ids,
        )
        .unwrap_err();
    assert!(err.to_string().contains("blob"), "{err}");
    assert_eq!(docs.read_bytes(PATH).unwrap(), None);
}

#[test]
fn project_documents_keep_blobs_in_the_ddc() {
    let dir = tempfile::tempdir().unwrap();
    let docs = ProjectDocuments::new(dir.path());
    let key = docs.put_blob(BYTES).unwrap();
    assert_eq!(key, concordia_command::bytes_hash(BYTES));
    let stored = dir.path().join(".concordia/ddc").join(&key[..2]).join(&key);
    assert_eq!(std::fs::read(stored).unwrap(), BYTES);
    assert_eq!(docs.get_blob(&key).unwrap().as_deref(), Some(BYTES));
    docs.write_bytes(PATH, Some(BYTES)).unwrap();
    assert_eq!(std::fs::read(dir.path().join(PATH)).unwrap(), BYTES);
    docs.write_bytes(PATH, None).unwrap();
    assert!(!dir.path().join(PATH).exists());
}

#[test]
fn binary_file_edited_with_the_same_first_byte_is_still_a_conflict() {
    assert_ne!(
        concordia_command::bytes_hash(b"ab"),
        concordia_command::bytes_hash(b"ac"),
        "the hash covers every byte"
    );
    let docs = Arc::new(MemoryDocuments::default());
    let ours = docs.put_blob(BYTES).unwrap();
    let mut edited = BYTES.to_vec();
    *edited.last_mut().unwrap() = 0;
    docs.write_bytes(PATH, Some(&edited)).unwrap();
    let mut fx = fixture(&docs);
    let before = Some(concordia_command::bytes_hash(BYTES));
    let err = fx
        .log
        .apply_one(
            &mut fx.world,
            &mut fx.reg,
            author("agent:porter"),
            "file",
            copy(before, Some(ours)),
            &mut fx.ids,
        )
        .unwrap_err();
    assert!(
        matches!(
            err,
            CommandError::Document {
                conflict: Some(_),
                ..
            }
        ),
        "{err}"
    );
    assert_eq!(docs.read_bytes(PATH).unwrap(), Some(edited));
}
