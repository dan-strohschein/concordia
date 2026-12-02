//! When the journal can't be written, commit, undo and redo put documents back and report them
//! (M12 12.8). The file-size limit is per process, so this binary holds a single test.
#![cfg(unix)]

mod common;

use std::sync::Arc;

use common::{Fixture, author};
use concordia_command::{CommandError, Documents, EditOp, Journal, JournalConfig, MemoryDocuments};

const PATH: &str = "rigs/arm.rig.ron";

fn edit(before: Option<&str>, after: Option<&str>) -> EditOp {
    EditOp::Document {
        path: PATH.into(),
        before: before.map(str::to_owned),
        after: after.map(str::to_owned),
    }
}

/// Limits this process's file writes to `bytes` (`None`: unlimited again); writes past it fail.
fn limit_file_size(bytes: Option<u64>) {
    // SAFETY: plain libc calls with valid arguments; ignoring SIGXFSZ makes writes return EFBIG.
    unsafe {
        libc::signal(libc::SIGXFSZ, libc::SIG_IGN);
        let mut limit = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        assert_eq!(libc::getrlimit(libc::RLIMIT_FSIZE, &mut limit), 0);
        limit.rlim_cur = bytes.map_or(limit.rlim_max, |b| b as libc::rlim_t);
        assert_eq!(libc::setrlimit(libc::RLIMIT_FSIZE, &limit), 0);
    }
}

fn changed(fx: &mut Fixture) -> Vec<String> {
    fx.log
        .take_changed_documents()
        .into_iter()
        .map(|c| c.path)
        .collect()
}

#[test]
fn journal_write_failures_put_documents_back_and_report_them() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scene.cmdlog.jsonl");
    let docs = Arc::new(MemoryDocuments::default());
    let mut fx = Fixture::new();
    fx.log.attach_documents(docs.clone());
    let (journal, _) = Journal::open(&path, JournalConfig { sync: false }).unwrap();
    fx.log.attach_journal(journal);

    // Commit: the edit is written, the journal refuses, the file goes back.
    fx.log
        .begin(&fx.world, author("agent:rigger"), "rig", &mut fx.ids)
        .unwrap();
    fx.log
        .apply(&mut fx.world, &mut fx.reg, edit(None, Some("Rig()\n")))
        .unwrap();
    changed(&mut fx);
    let len = std::fs::metadata(&path).unwrap().len();
    limit_file_size(Some(len));
    let err = fx.log.commit(&mut fx.world, &mut fx.reg).unwrap_err();
    limit_file_size(None);
    assert!(matches!(err, CommandError::Journal(_)), "{err:?}");
    assert_eq!(
        docs.read(PATH).unwrap(),
        None,
        "the commit's edit was put back"
    );
    assert_eq!(changed(&mut fx), [PATH], "and the revert is reported");

    // Undo: reverted, journal refuses, re-applied; nothing to report.
    fx.one("agent:rigger", edit(None, Some("Rig()\n")));
    changed(&mut fx);
    let len = std::fs::metadata(&path).unwrap().len();
    limit_file_size(Some(len));
    let err = fx
        .log
        .undo(&mut fx.world, &mut fx.reg, author("human:dan"))
        .unwrap_err();
    limit_file_size(None);
    assert!(matches!(err, CommandError::Journal(_)), "{err:?}");
    assert_eq!(docs.read(PATH).unwrap().as_deref(), Some("Rig()\n"));
    assert!(fx.log.can_undo(), "the transaction stays undoable");
}
