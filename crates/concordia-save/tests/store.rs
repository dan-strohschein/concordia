//! M21 21.26: slots and settings on disk. Round trips in every format, atomic writes (a crash
//! mid-write keeps the old save), listing, existence and deletion, names that can't escape the
//! folder, settings defaults and persistence, and the per-user folder on each platform.

use std::path::PathBuf;

use concordia_core::fs::{Visibility, write_temp_beside};
use concordia_save::{
    Os, PlatformEnv, SETTINGS_FILE, SaveData, SaveError, SaveFormat, SaveStore, UserFolder,
    UserSettings, WindowMode, decode_save, encode_save,
};
use serde::{Deserialize, Serialize};

fn store() -> (tempfile::TempDir, SaveStore) {
    let dir = tempfile::tempdir().unwrap();
    let store = SaveStore::new(UserFolder::at(dir.path()));
    (dir, store)
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct Progress {
    gold: i64,
    name: String,
    inventory: Vec<String>,
}

#[test]
fn save_round_trips_in_every_format() {
    let (_dir, store) = store();
    let progress = Progress {
        gold: 42,
        name: "Quote \" and\nnewline".into(),
        inventory: vec!["sword".into(), "shield".into()],
    };
    let cases = [
        ("json", SaveData::json(&progress).unwrap()),
        (
            "ron",
            SaveData::text(SaveFormat::Ron, "(gold: 42, tags: [\"a\"])"),
        ),
        (
            "text",
            SaveData::text(SaveFormat::Text, "line 1\nline 2 ✓\n"),
        ),
        ("bytes", SaveData::bytes((0..=255).collect())),
        ("empty", SaveData::bytes(Vec::new())),
    ];
    for (slot, data) in &cases {
        store.write(0, slot, data).unwrap();
        assert_eq!(store.read(0, slot).unwrap().as_ref(), Some(data), "{slot}");
    }
    let back: Progress = store.read(0, "json").unwrap().unwrap().read_json().unwrap();
    assert_eq!(back, progress);
    store
        .write(0, "json", &SaveData::text(SaveFormat::Text, "v2"))
        .unwrap();
    let replaced = store.read(0, "json").unwrap().unwrap();
    assert_eq!(replaced.as_text(), Some("v2"), "a write replaces the slot");
    assert_eq!(store.read(0, "missing").unwrap(), None);
}

#[test]
fn slot_files_are_canonical_versioned_ron() {
    let text = encode_save(&SaveData::text(SaveFormat::Json, "{\"gold\":1}")).unwrap();
    assert!(text.contains("version: 1"), "{text}");
    assert!(text.contains("format: Json"), "{text}");
    assert_eq!(
        encode_save(&decode_save(&text).unwrap()).unwrap(),
        text,
        "canonical"
    );
    let future = text.replace("version: 1", "version: 9");
    assert!(decode_save(&future).unwrap_err().contains("version 9"));
    let bytes = encode_save(&SaveData::bytes(vec![1, 2, 3])).unwrap();
    assert!(bytes.contains("AQID"), "bytes are base64: {bytes}");
}

#[test]
fn bad_payloads_are_refused_and_change_nothing() {
    let (_dir, store) = store();
    store
        .write(0, "slot", &SaveData::text(SaveFormat::Text, "old"))
        .unwrap();
    let bad_json = SaveData::text(SaveFormat::Json, "{not json");
    let not_utf8 = SaveData {
        format: SaveFormat::Text,
        bytes: vec![0xff, 0xfe],
    };
    for data in [bad_json, not_utf8] {
        match store.write(0, "slot", &data) {
            Err(SaveError::Invalid(m)) => assert!(m.contains("slot"), "{m}"),
            other => panic!("{other:?}"),
        }
    }
    let kept = store.read(0, "slot").unwrap().unwrap();
    assert_eq!(kept.as_text(), Some("old"));
}

#[test]
fn a_crash_mid_write_leaves_the_old_save() {
    let (_dir, store) = store();
    let old = SaveData::text(SaveFormat::Json, "{\"gold\":1}");
    store.write(0, "slot", &old).unwrap();
    let path = store.slot_path(0, "slot").unwrap();
    // The first half of an atomic write (the temp file) happened; the rename never did.
    let new = encode_save(&SaveData::text(SaveFormat::Json, "{\"gold\":2}")).unwrap();
    let half = &new.as_bytes()[..new.len() / 2];
    let temp = write_temp_beside(&path, half, Visibility::Default).unwrap();
    assert!(temp.exists());
    assert_eq!(store.read(0, "slot").unwrap(), Some(old.clone()));
    assert_eq!(
        store.list(0).unwrap(),
        ["slot"],
        "the temp file is not a slot"
    );
    // The next write still lands whole.
    store
        .write(0, "slot", &SaveData::text(SaveFormat::Json, "{\"gold\":3}"))
        .unwrap();
    let now = store.read(0, "slot").unwrap().unwrap();
    assert_eq!(now.as_text(), Some("{\"gold\":3}"));
}

#[test]
fn a_corrupt_slot_file_is_an_error_naming_it() {
    let (_dir, store) = store();
    let path = store.slot_path(0, "slot").unwrap();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "(version: 1, format: Json").unwrap();
    match store.read(0, "slot") {
        Err(SaveError::Corrupt { path: p, .. }) => assert_eq!(p, path),
        other => panic!("{other:?}"),
    }
}

#[test]
fn slots_are_listed_checked_and_deleted_per_user() {
    let (dir, store) = store();
    let data = SaveData::text(SaveFormat::Text, "x");
    for slot in ["b", "a", "c.auto"] {
        store.write(0, slot, &data).unwrap();
    }
    store.write(1, "other", &data).unwrap();
    std::fs::write(dir.path().join("saves/0/notes.txt"), "not a slot").unwrap();
    assert_eq!(store.list(0).unwrap(), ["a", "b", "c.auto"]);
    assert_eq!(store.list(1).unwrap(), ["other"]);
    assert_eq!(
        store.list(7).unwrap(),
        Vec::<String>::new(),
        "no folder yet"
    );
    assert!(store.exists(0, "a").unwrap());
    assert!(!store.exists(1, "a").unwrap(), "users are apart");
    assert!(store.delete(0, "a").unwrap());
    assert!(!store.delete(0, "a").unwrap(), "deleting twice is fine");
    assert!(!store.exists(0, "a").unwrap());
    assert_eq!(store.list(0).unwrap(), ["b", "c.auto"]);
}

#[test]
fn save_names_cannot_escape_the_user_folder() {
    let (_dir, store) = store();
    let data = SaveData::text(SaveFormat::Text, "x");
    let long = "x".repeat(65);
    for bad in [
        "", "..", ".hidden", "../up", "a/b", "a\\b", "/abs", "C:", "sp ace", "é", &long,
    ] {
        match store.write(0, bad, &data) {
            Err(SaveError::Invalid(m)) => assert!(m.contains("slot"), "{bad:?}: {m}"),
            other => panic!("{bad:?}: {other:?}"),
        }
        assert!(store.read(0, bad).is_err(), "{bad:?}");
        assert!(store.delete(0, bad).is_err(), "{bad:?}");
    }
}

#[test]
fn settings_default_until_written_then_persist() {
    let (dir, store) = store();
    let defaults = store.read_settings().unwrap();
    assert_eq!(defaults, UserSettings::default());
    assert_eq!(defaults.quality, 3);
    assert!(defaults.vsync);
    assert!(
        !dir.path().join(SETTINGS_FILE).exists(),
        "reading writes nothing"
    );

    let mut settings = defaults;
    settings.window_mode = WindowMode::WindowedFullscreen;
    settings.resolution = [1920, 1080];
    settings.master_volume = 0.25;
    settings.set("audio", "music", serde_json::json!(0.5));
    settings.set("controls", "invert_y", serde_json::json!(true));
    settings.set("ui", "language", serde_json::json!("fr"));
    store.write_settings(&settings).unwrap();

    // A later run reads the same settings from a fresh store over the same folder.
    let again = SaveStore::new(UserFolder::at(dir.path()));
    assert_eq!(again.read_settings().unwrap(), settings);
    let text = std::fs::read_to_string(dir.path().join(SETTINGS_FILE)).unwrap();
    assert!(text.contains("WindowedFullscreen"), "{text}");
}

#[test]
fn settings_fill_missing_fields_and_refuse_bad_values() {
    let (dir, store) = store();
    std::fs::write(dir.path().join(SETTINGS_FILE), "(master_volume: 0.5)").unwrap();
    let read = store.read_settings().unwrap();
    assert_eq!(read.master_volume, 0.5);
    assert_eq!(read.quality, UserSettings::default().quality);

    let bad = [
        UserSettings {
            master_volume: 2.0,
            ..UserSettings::default()
        },
        UserSettings {
            resolution_scale: f32::NAN,
            ..UserSettings::default()
        },
        UserSettings {
            quality: 9,
            ..UserSettings::default()
        },
        UserSettings {
            resolution: [1920, 0],
            ..UserSettings::default()
        },
    ];
    for settings in bad {
        assert!(
            matches!(store.write_settings(&settings), Err(SaveError::Invalid(_))),
            "{settings:?}"
        );
    }
    assert_eq!(store.read_settings().unwrap().master_volume, 0.5, "kept");
    std::fs::write(dir.path().join(SETTINGS_FILE), "(master_volume: 3.0)").unwrap();
    assert!(matches!(
        store.read_settings(),
        Err(SaveError::Corrupt { .. })
    ));
}

#[test]
fn per_user_folders_follow_each_platform() {
    let env = |os, home: Option<&str>, xdg: Option<&str>, appdata: Option<&str>| PlatformEnv {
        os,
        home: home.map(PathBuf::from),
        xdg_data_home: xdg.map(PathBuf::from),
        appdata: appdata.map(PathBuf::from),
    };
    let root = |e: &PlatformEnv| {
        UserFolder::for_game("lamplight", e)
            .unwrap()
            .root()
            .to_path_buf()
    };
    assert_eq!(
        root(&env(Os::MacOs, Some("/Users/p"), None, None)),
        PathBuf::from("/Users/p/Library/Application Support/lamplight")
    );
    assert_eq!(
        root(&env(Os::Linux, Some("/home/p"), Some("/data"), None)),
        PathBuf::from("/data/lamplight")
    );
    assert_eq!(
        root(&env(Os::Linux, Some("/home/p"), Some("relative"), None)),
        PathBuf::from("/home/p/.local/share/lamplight"),
        "a relative XDG_DATA_HOME is ignored"
    );
    assert_eq!(
        root(&env(
            Os::Windows,
            None,
            None,
            Some("C:/Users/p/AppData/Roaming")
        )),
        PathBuf::from("C:/Users/p/AppData/Roaming/lamplight")
    );
    assert!(matches!(
        UserFolder::for_game("lamplight", &env(Os::Windows, Some("/h"), None, None)),
        Err(SaveError::NoUserFolder(_))
    ));
    assert!(matches!(
        UserFolder::for_game("../x", &env(Os::Linux, Some("/h"), None, None)),
        Err(SaveError::Invalid(_))
    ));
    let dev = UserFolder::dev(std::path::Path::new("/proj"));
    assert_eq!(dev.root(), std::path::Path::new("/proj/.concordia/user"));
    assert_eq!(dev.saves(2), PathBuf::from("/proj/.concordia/user/saves/2"));
}
