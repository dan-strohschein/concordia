//! M21 21.26: a play world's save cache is seeded once from the folder and logged as one external
//! input; script saves are written out. Played back, the cache comes from the log, even with the
//! folder gone, and nothing is written.

use concordia_core::external::{ExternalInputs, ExternalRecord};
use concordia_save::{
    PlaySaves, SNAPSHOT_SOURCE, SaveData, SaveFormat, SaveStore, UserFolder, UserSettings,
};
use concordia_script::{PlaySaveCache, SaveHandler};
use concordia_script_protocol::QueuedSave;
use concordia_script_protocol::save::SaveOp;
use concordia_terra::World;

fn queued(tick: u64, op: SaveOp) -> QueuedSave {
    QueuedSave {
        actor: "script:t".into(),
        tick,
        op,
    }
}

fn world(log: ExternalInputs) -> World {
    let mut world = World::new();
    world.insert_resource(log);
    world.insert_resource(PlaySaveCache::new());
    world
}

/// A store holding slot `old` of user 2 and a quieter volume.
fn filled(dir: &std::path::Path) -> SaveStore {
    let store = SaveStore::new(UserFolder::at(dir));
    let data = SaveData::text(SaveFormat::Json, "{\"gold\":42}");
    store.write(2, "old", &data).unwrap();
    let settings = UserSettings {
        master_volume: 0.5,
        ..UserSettings::default()
    };
    store.write_settings(&settings).unwrap();
    store
}

fn write(slot: &str) -> SaveOp {
    SaveOp::Write {
        slot: slot.into(),
        user: 0,
        data: SaveData::bytes(vec![1, 2]),
    }
}

#[test]
fn the_first_tick_seeds_the_cache_from_the_folder_once_and_logs_it() {
    let dir = tempfile::tempdir().unwrap();
    let saves = PlaySaves::new(filled(dir.path()));
    let mut world = world(ExternalInputs::default());
    saves.seed(&mut world, 0);
    saves.seed(&mut world, 1);
    let cache = world.resource::<PlaySaveCache>().unwrap().cache().clone();
    assert!(cache.exists(2, "old"));
    assert_eq!(cache.list(0), Vec::<String>::new());
    assert_eq!(cache.settings.master_volume, 0.5);
    let log = &world.resource::<ExternalInputs>().unwrap().applied;
    let sources: Vec<(u64, &str)> = log.iter().map(|r| (r.tick, r.source.as_str())).collect();
    assert_eq!(sources, [(0, SNAPSHOT_SOURCE)], "seeded once");

    saves.apply(&mut world, queued(1, write("slot1")));
    let store = saves.store();
    assert_eq!(store.read(0, "slot1").unwrap().unwrap().bytes, [1, 2]);
    let delete = SaveOp::Delete {
        slot: "old".into(),
        user: 2,
    };
    saves.apply(&mut world, queued(2, delete));
    assert!(!store.exists(2, "old").unwrap(), "deleted on disk");
}

#[test]
fn a_replay_seeds_from_the_recording_and_writes_nothing() {
    let recorded_dir = tempfile::tempdir().unwrap();
    let live = PlaySaves::new(filled(recorded_dir.path()));
    let mut recorded = world(ExternalInputs::default());
    live.seed(&mut recorded, 0);
    let records: Vec<ExternalRecord> = recorded
        .resource::<ExternalInputs>()
        .unwrap()
        .applied
        .clone();

    // The replay's folder is empty, and stays so.
    let replay_dir = tempfile::tempdir().unwrap();
    let replay = PlaySaves::new(SaveStore::new(UserFolder::at(replay_dir.path())));
    let mut world = world(ExternalInputs::playing(records));
    replay.seed(&mut world, 0);
    assert_eq!(
        world.resource::<PlaySaveCache>().unwrap().cache(),
        recorded.resource::<PlaySaveCache>().unwrap().cache(),
        "the recorded saves, not the folder's"
    );
    replay.apply(&mut world, queued(1, write("slot1")));
    let files: Vec<_> = std::fs::read_dir(replay_dir.path()).unwrap().collect();
    assert!(files.is_empty(), "a replay writes nothing: {files:?}");
}

#[test]
fn a_replay_without_a_snapshot_starts_empty() {
    let dir = tempfile::tempdir().unwrap();
    let saves = PlaySaves::new(filled(dir.path()));
    let mut world = world(ExternalInputs::playing(Vec::new()));
    saves.seed(&mut world, 0);
    let play = world.resource::<PlaySaveCache>().unwrap();
    assert!(play.is_seeded());
    assert!(!play.cache().exists(2, "old"), "the folder is never read");
}

#[test]
fn an_unreadable_save_is_left_out_of_the_snapshot_and_reported() {
    let dir = tempfile::tempdir().unwrap();
    let store = filled(dir.path());
    std::fs::write(store.slot_path(2, "broken").unwrap(), "not ron").unwrap();
    std::fs::create_dir_all(dir.path().join("saves/not-a-user")).unwrap();
    let (cache, problems) = store.snapshot();
    assert_eq!(cache.list(2), ["old"]);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].to_string().contains("broken"), "{problems:?}");
}
