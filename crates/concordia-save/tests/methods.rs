//! M19 19.6: the Engine API's `save.*` and `settings.*` over the game's store. Writes need an
//! actor, names stay inside the user folder, a running game's cache sees API writes, and
//! `settings.set` applies through `AppliedSettings`.

use std::sync::Arc;

use concordia_api::{Engine, EngineConfig, EngineModule};
use concordia_save::{SaveStore, SavesModule, UserFolder, UserSettings};
use concordia_script::PlaySaveCache;
use concordia_script_protocol::save::AppliedSettings;
use serde_json::{Value, json};

const AGENT: &str = "agent:tester";

/// An engine over an empty project whose saves live in `user`.
fn engine(project: &std::path::Path, user: &std::path::Path) -> Engine {
    let store = SaveStore::new(UserFolder::at(user));
    let mut config = EngineConfig::new(project);
    config.modules = vec![Arc::new(SavesModule::new(store)) as Arc<dyn EngineModule>];
    Engine::new(config).unwrap()
}

fn error_kind(result: Result<Value, concordia_api::ApiError>) -> String {
    result.unwrap_err().data.kind.to_owned()
}

#[test]
fn save_methods_take_an_actor_and_stay_in_the_user_folder() {
    let project = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    let mut engine = engine(project.path(), user.path());
    let s = engine.open_session();

    let write = json!({"slot": "slot1", "text": "{\"gold\": 42}"});
    assert_eq!(
        error_kind(engine.call(s, "save.write", write.clone())),
        "ActorRequired"
    );
    let mut with_actor = write;
    with_actor["actor"] = json!(AGENT);
    let written = engine.call(s, "save.write", with_actor).unwrap();
    let file = std::path::PathBuf::from(written["file"].as_str().unwrap());
    assert!(
        file.starts_with(user.path()),
        "{file:?} is in the user folder"
    );
    assert!(file.is_file());

    for slot in ["../escape", ".hidden", "a/b", ""] {
        let params = json!({"slot": slot, "text": "{}", "actor": AGENT});
        let error = engine.call(s, "save.write", params).unwrap_err();
        assert_eq!(error.data.kind, "InvalidParams", "{slot:?}");
        assert_eq!(error.data.pointer.as_deref(), Some("/slot"), "{slot:?}");
    }
    let bad = json!({"slot": "../escape"});
    assert_eq!(
        error_kind(engine.call(s, "save.read", bad)),
        "InvalidParams"
    );
    assert!(!project.path().join("escape.sav.ron").exists());
    assert!(!user.path().join("escape.sav.ron").exists());

    let bytes =
        json!({"slot": "blob", "user": 2, "format": "Bytes", "base64": "AQID", "actor": AGENT});
    engine.call(s, "save.write", bytes).unwrap();
    let read = engine
        .call(s, "save.read", json!({"slot": "blob", "user": 2}))
        .unwrap();
    assert_eq!(read["exists"], true);
    assert_eq!(read["base64"], "AQID");
    let read = engine
        .call(s, "save.read", json!({"slot": "slot1"}))
        .unwrap();
    assert_eq!(read["format"], "Json");
    assert_eq!(read["text"], "{\"gold\": 42}");
    let not_json = json!({"slot": "x", "text": "nope", "actor": AGENT});
    assert_eq!(
        error_kind(engine.call(s, "save.write", not_json)),
        "InvalidParams"
    );

    let list = engine.call(s, "save.list", json!({})).unwrap();
    assert_eq!(list["slots"], json!(["slot1"]));
    assert_eq!(list["users"], json!([0, 2]));

    assert_eq!(
        error_kind(engine.call(s, "save.delete", json!({"slot": "slot1"}))),
        "ActorRequired"
    );
    let deleted = engine
        .call(s, "save.delete", json!({"slot": "slot1", "actor": AGENT}))
        .unwrap();
    assert_eq!(deleted["deleted"], true);
    assert!(!file.exists());
    let again = engine
        .call(s, "save.delete", json!({"slot": "slot1", "actor": AGENT}))
        .unwrap();
    assert_eq!(again["deleted"], false);
}

#[test]
fn settings_set_persists_and_applies_through_applied_settings() {
    let project = tempfile::tempdir().unwrap();
    let user = tempfile::tempdir().unwrap();
    let mut engine = engine(project.path(), user.path());
    let s = engine.open_session();

    let got = engine.call(s, "settings.get", json!({})).unwrap();
    assert_eq!(got["applied"], Value::Null, "nothing plays yet");
    let mut settings = got["settings"].clone();
    settings["master_volume"] = json!(0.25);
    assert_eq!(
        error_kind(engine.call(s, "settings.set", json!({"settings": settings.clone()}))),
        "ActorRequired"
    );
    let mut bad = settings.clone();
    bad["resolution_scale"] = json!(9.0);
    let error = engine
        .call(s, "settings.set", json!({"settings": bad, "actor": AGENT}))
        .unwrap_err();
    assert_eq!(error.data.kind, "InvalidParams");

    engine
        .call(
            s,
            "settings.set",
            json!({"settings": settings.clone(), "actor": AGENT}),
        )
        .unwrap();
    let saved = SaveStore::new(UserFolder::at(user.path()))
        .read_settings()
        .unwrap();
    assert_eq!(saved.master_volume, 0.25);

    // A running game: its cache is seeded on the first tick; API writes reach it, and the
    // settings go into effect through `AppliedSettings`.
    engine
        .call(
            s,
            "scene.new",
            json!({"path": "scenes/t.scene.ron", "name": "t", "actor": AGENT}),
        )
        .unwrap();
    engine.call(s, "sim.step", json!({"ticks": 1})).unwrap();
    let generation = applied(&engine).generation;
    let write = json!({"slot": "live", "text": "[1]", "actor": AGENT});
    engine.call(s, "save.write", write).unwrap();
    let cache = engine
        .world(concordia_api::WorldSel::play)
        .unwrap()
        .resource::<PlaySaveCache>()
        .unwrap()
        .cache()
        .clone();
    assert!(
        cache.exists(0, "live"),
        "the running game sees the API write"
    );

    settings["resolution_scale"] = json!(0.5);
    engine
        .call(
            s,
            "settings.set",
            json!({"settings": settings, "actor": AGENT}),
        )
        .unwrap();
    let now = applied(&engine);
    assert_eq!(now.generation, generation + 1);
    assert_eq!(now.settings.resolution_scale, 0.5);
    let got = engine.call(s, "settings.get", json!({})).unwrap();
    assert_eq!(got["applied"]["resolution_scale"], 0.5);
    let want = UserSettings {
        master_volume: 0.25,
        resolution_scale: 0.5,
        ..UserSettings::default()
    };
    assert_eq!(now.settings, want);
}

fn applied(engine: &Engine) -> AppliedSettings {
    engine
        .world(concordia_api::WorldSel::play)
        .unwrap()
        .resource::<AppliedSettings>()
        .cloned()
        .unwrap()
}
