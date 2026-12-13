//! M21 21.26 acceptance: a WASM gameplay module reads saves synchronously from the `SaveCache` it
//! declares and writes them through the `save` imports. On its first tick it reads slot `slot1`
//! (a file the test wrote before play), overwrites it and the settings and reads both straight
//! back; a later processor sees the slot the same tick; on its third tick it deletes the slot and
//! reads it as gone at once. The files sit in the project's dev user folder. A recorded session
//! replays to the same world hashes with the folder deleted, because the saves come from the
//! recording, and the replay writes nothing.

use concordia_api::Engine;
use concordia_app::Project;
use serde_json::{Value, json};

const ACTOR: &str = "agent:test";
const REPLAY: &str = "tests/replays/saves.replay.ron";

struct Stage {
    dir: tempfile::TempDir,
    engine: Engine,
    session: concordia_core::id::SessionId,
    book: String,
}

impl Stage {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let guest =
            concordia_tests::wasm_fixture_path("save_guest").unwrap_or_else(|e| panic!("{e}"));
        std::fs::create_dir_all(root.join("scripts")).unwrap();
        std::fs::copy(guest, root.join("scripts/save_guest.wasm")).unwrap();
        let manifest = "[project]\nname = \"saves\"\n\n[saves]\n\n[replay]\n\n[scripts]\n[[scripts.module]]\nkind = \"wasm\"\npath = \"scripts/save_guest.wasm\"\n";
        std::fs::write(root.join("concordia.toml"), manifest).unwrap();
        let project = Project::load(root).unwrap();
        let mut config = project.engine_config().unwrap();
        config.deterministic_ids = Some(26);
        let mut engine = Engine::new(config).unwrap();
        let session = engine.open_session();
        let mut stage = Self {
            dir,
            engine,
            session,
            book: String::new(),
        };
        let store =
            concordia_save::SaveStore::new(concordia_save::UserFolder::dev(stage.dir.path()));
        let old = concordia_save::SaveData::json(&json!({"gold": 7, "level": 1})).unwrap();
        store.write(0, "slot1", &old).unwrap();
        stage.ok(
            "scene.new",
            json!({"path": "scenes/saves.scene.ron", "name": "Saves", "actor": ACTOR}),
        );
        stage.book = stage.ok(
            "entity.spawn",
            json!({"components": {"saver.Book": {"step": 0, "before": -2, "gold": -2, "slots": [], "volume": -1.0, "seen": false}}, "actor": ACTOR}),
        )["id"]
            .as_str()
            .unwrap()
            .to_owned();
        stage
    }

    fn ok(&mut self, method: &str, params: Value) -> Value {
        self.engine
            .call(self.session, method, params)
            .unwrap_or_else(|e| panic!("{method}: {e:?}"))
    }

    fn step(&mut self, ticks: u32) {
        self.ok("sim.step", json!({"ticks": ticks}));
    }

    fn book(&mut self) -> Value {
        let book = self.book.clone();
        self.ok(
            "component.get",
            json!({"entity": book, "component": "saver.Book", "world": "play"}),
        )["value"]
            .clone()
    }

    fn user_folder(&self) -> std::path::PathBuf {
        self.dir.path().join(".concordia/user")
    }
}

#[test]
fn a_wasm_module_reads_saves_at_once_and_writes_through_the_save_imports() {
    let mut stage = Stage::new();
    stage.step(1);
    let book = stage.book();
    assert_eq!(book["before"], 7, "the file written before play: {book}");
    assert_eq!(
        book["gold"], 42,
        "its own write, read straight back: {book}"
    );
    assert_eq!(book["slots"], json!(["slot1"]), "{book}");
    assert_eq!(
        book["volume"], 0.5,
        "the settings read straight back: {book}"
    );
    assert_eq!(book["seen"], true, "a later phase sees the write: {book}");
    let slot = stage.user_folder().join("saves/0/slot1.sav.ron");
    let text = std::fs::read_to_string(&slot).unwrap();
    assert!(text.contains("format: Json"), "{text}");
    assert!(
        text.contains("42"),
        "written by the end of the phase: {text}"
    );
    let settings = std::fs::read_to_string(stage.user_folder().join("settings.ron")).unwrap();
    assert!(settings.contains("volume"), "{settings}");

    stage.step(1);
    assert_eq!(
        stage.book()["gold"],
        42,
        "the next tick reads the world's cache"
    );
    stage.step(1);
    let book = stage.book();
    assert_eq!(
        book["gold"], -1,
        "read after the delete: gone at once: {book}"
    );
    assert_eq!(book["slots"], json!([]), "{book}");
    assert_eq!(book["seen"], false, "{book}");
    assert!(!slot.exists(), "deleted");
    let saves = stage.engine.world(concordia_api::WorldSel::play).unwrap();
    let log = saves
        .resource::<concordia_core::external::ExternalInputs>()
        .unwrap();
    // Other external inputs (the session's wall clock, M21 21.37) may be logged too.
    let loads = log
        .applied
        .iter()
        .filter(|r| r.source == concordia_save::SNAPSHOT_SOURCE)
        .count();
    assert_eq!(loads, 1, "loaded once");
}

#[test]
fn a_session_with_saves_replays_without_the_folder() {
    let mut stage = Stage::new();
    stage.ok(
        "replay.record",
        json!({"action": "start", "path": REPLAY, "checkpoint_every": 2, "actor": ACTOR}),
    );
    stage.step(4);
    stage.ok("replay.record", json!({"action": "stop", "actor": ACTOR}));
    let recorded = std::fs::read_to_string(stage.dir.path().join(REPLAY)).unwrap();
    assert!(recorded.contains("save:snapshot"), "the saves recorded");

    std::fs::remove_dir_all(stage.user_folder()).unwrap();
    let run = stage.ok("replay.run", json!({"path": REPLAY, "actor": ACTOR}));
    assert_eq!(run["ok"], true, "{run}");
    assert!(
        !stage.user_folder().exists(),
        "the replay wrote nothing: {:?}",
        std::fs::read_dir(stage.user_folder()).map(|d| d.count())
    );
    let book = stage.book();
    assert_eq!(
        book["before"], 7,
        "the recorded slot, not the missing file: {book}"
    );
    assert_eq!(book["gold"], -1, "replayed to the end: {book}");
    assert_eq!(book["volume"], 0.5, "{book}");
}
