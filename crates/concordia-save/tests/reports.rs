//! M21 21.58: a script's report files in the user folder: folders, writes and copies land under
//! `reports/`, escapes are refused, the snapshot lists the folder, captures are queued for the
//! renderer, and a replay writes nothing.

use concordia_core::external::ExternalInputs;
use concordia_save::{PendingCaptures, PlaySaves, SaveData, SaveFormat, SaveStore, UserFolder};
use concordia_script::{PlaySaveCache, SaveHandler};
use concordia_script_protocol::QueuedSave;
use concordia_script_protocol::report::ReportOp;
use concordia_script_protocol::save::SaveOp;
use concordia_terra::World;

fn store(dir: &std::path::Path) -> SaveStore {
    SaveStore::new(UserFolder::at(dir))
}

fn queued(tick: u64, op: ReportOp) -> QueuedSave {
    QueuedSave {
        actor: "script:t".into(),
        tick,
        op: SaveOp::Report(op),
    }
}

fn world(log: ExternalInputs) -> World {
    let mut world = World::new();
    world.insert_resource(log);
    world.insert_resource(PlaySaveCache::new());
    world
}

#[test]
fn folders_writes_and_copies_land_under_reports() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    store
        .write(0, "slot1", &SaveData::text(SaveFormat::Json, "{}"))
        .unwrap();
    let ops = [
        ReportOp::MakeDir {
            path: "reports/run-1".into(),
        },
        ReportOp::Write {
            path: "reports/run-1/info.txt".into(),
            bytes: b"os: Linux".to_vec(),
        },
        ReportOp::Write {
            path: "reports/run-2/deep/notes.txt".into(),
            bytes: b"made its folders".to_vec(),
        },
        ReportOp::Copy {
            from: "saves/0/slot1.sav.ron".into(),
            to: "reports/run-1/slot1.sav.ron".into(),
        },
    ];
    for op in &ops {
        store.apply_report(op).unwrap();
    }
    let root = dir.path().join("reports");
    assert!(root.join("run-1").is_dir());
    let info = std::fs::read_to_string(root.join("run-1/info.txt")).unwrap();
    assert_eq!(info, "os: Linux");
    assert!(root.join("run-2/deep/notes.txt").is_file());
    let copied = std::fs::read(root.join("run-1/slot1.sav.ron")).unwrap();
    let original = std::fs::read(store.slot_path(0, "slot1").unwrap()).unwrap();
    assert_eq!(copied, original);
}

#[test]
fn escapes_and_writes_outside_reports_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    let bad = [
        "../outside.txt",
        "/etc/passwd",
        "reports/../x.txt",
        "reports\\x.txt",
        "C:/x.txt",
        "saves/0/x.sav.ron",
        "reports//x",
        "reports/.hidden",
        "",
    ];
    for path in bad {
        let op = ReportOp::Write {
            path: path.into(),
            bytes: vec![1],
        };
        let e = store.apply_report(&op).unwrap_err().to_string();
        assert!(e.contains("path"), "{path:?}: {e}");
    }
    let escape = ReportOp::Copy {
        from: "../../etc/passwd".into(),
        to: "reports/p".into(),
    };
    assert!(store.apply_report(&escape).is_err());
    let missing = ReportOp::Copy {
        from: "logs/none.log".into(),
        to: "reports/none.log".into(),
    };
    assert!(store.apply_report(&missing).is_err());
    let entries: Vec<_> = std::fs::read_dir(dir.path()).unwrap().collect();
    assert!(entries.is_empty(), "nothing written: {entries:?}");
}

#[test]
fn the_snapshot_lists_the_user_folder() {
    let dir = tempfile::tempdir().unwrap();
    let store = store(dir.path());
    std::fs::create_dir_all(dir.path().join("logs")).unwrap();
    std::fs::write(dir.path().join("logs/game.log"), "hi").unwrap();
    std::fs::write(dir.path().join(".tmp-skipped"), "x").unwrap();
    store.write_report("reports/a/b.txt", b"b").unwrap();
    let (cache, problems) = store.snapshot();
    assert!(problems.is_empty(), "{problems:?}");
    let files = &cache.files;
    assert_eq!(files.root, dir.path().display().to_string());
    let names = |dir: &str| -> Vec<(String, bool)> {
        files
            .list(dir)
            .unwrap()
            .into_iter()
            .map(|e| (e.name, e.dir))
            .collect()
    };
    assert_eq!(
        names(""),
        [("logs".to_owned(), true), ("reports".to_owned(), true)]
    );
    assert_eq!(names("logs"), [("game.log".to_owned(), false)]);
    assert_eq!(names("reports/a"), [("b.txt".to_owned(), false)]);
    assert!(files.list("nope").is_err());
}

#[test]
fn a_capture_is_queued_for_the_renderer_and_a_replay_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let saves = PlaySaves::new(store(dir.path()));
    let mut live = world(ExternalInputs::default());
    saves.seed(&mut live, 0);
    let capture = ReportOp::Capture {
        path: "reports/run/screenshot.png".into(),
    };
    saves.apply(&mut live, queued(1, capture.clone()));
    let pending = live.resource::<PendingCaptures>().unwrap();
    assert_eq!(pending.0, ["reports/run/screenshot.png"]);

    let replay_dir = tempfile::tempdir().unwrap();
    let replay = PlaySaves::new(store(replay_dir.path()));
    let mut played = world(ExternalInputs::playing(Vec::new()));
    replay.seed(&mut played, 0);
    replay.apply(&mut played, queued(1, capture));
    let write = ReportOp::Write {
        path: "reports/x.txt".into(),
        bytes: vec![1],
    };
    replay.apply(&mut played, queued(2, write));
    assert!(played.resource::<PendingCaptures>().is_none());
    let entries: Vec<_> = std::fs::read_dir(replay_dir.path()).unwrap().collect();
    assert!(entries.is_empty(), "a replay writes nothing: {entries:?}");
}
