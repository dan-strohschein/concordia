//! M19 19.6: the player's saves and settings go in the platform's per-user folder (`[saves]
//! location = "user"`), through the Engine API's `save.*` and `settings.set`, and never in the
//! install folder. The next launch reads the settings back.
//!
//! The game is installed as a project folder: the pack-backed player is the integration pass's
//! (19.3/19.4), and the saves path doesn't depend on where assets come from.

use std::path::Path;

use concordia_api::Engine;
use concordia_player::Launch;
use concordia_runtime::Playback;
use concordia_save::{Os, PlatformEnv};
use serde_json::json;

const AGENT: &str = "agent:tester";

/// A small game asking for project-folder saves, which the player moves to the user folder.
fn install(dir: &Path) -> std::path::PathBuf {
    let root = dir.join("game");
    std::fs::create_dir_all(&root).unwrap();
    let manifest = "[project]\nname = \"saver\"\n\n[saves]\nlocation = \"project\"\ngame_id = \"saver-game\"\n";
    std::fs::write(root.join("concordia.toml"), manifest).unwrap();
    root
}

fn env_in(data: &Path) -> PlatformEnv {
    PlatformEnv {
        os: Os::Linux,
        home: Some(data.to_owned()),
        xdg_data_home: Some(data.to_owned()),
        appdata: None,
    }
}

/// Every path under `root`, sorted.
fn tree(root: &Path) -> Vec<std::path::PathBuf> {
    let mut paths = Vec::new();
    let mut stack = vec![root.to_owned()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path.clone());
            }
            paths.push(path);
        }
    }
    paths.sort();
    paths
}

#[test]
fn packaged_player_saves_in_the_per_user_folder() {
    let dir = tempfile::tempdir().unwrap();
    let root = install(dir.path());
    let data = dir.path().join("data");
    let before = tree(&root);

    let launch = Launch::prepare(&root, &env_in(&data)).unwrap();
    let folder = data.join("saver-game");
    assert_eq!(launch.user.root(), folder);
    let config = launch.engine_config(Playback::Headless).unwrap();
    let mut engine = Engine::new(config).unwrap();
    let s = engine.open_session();

    let write = json!({"slot": "slot1", "text": "{\"level\": 3}", "actor": AGENT});
    let written = engine.call(s, "save.write", write).unwrap();
    let file = std::path::PathBuf::from(written["file"].as_str().unwrap());
    assert_eq!(file, folder.join("saves/0/slot1.sav.ron"));
    assert!(file.is_file());

    let mut settings = engine.call(s, "settings.get", json!({})).unwrap()["settings"].clone();
    settings["master_volume"] = json!(0.25);
    let set = json!({"settings": settings, "actor": AGENT});
    let written = engine.call(s, "settings.set", set).unwrap();
    assert_eq!(
        written["file"],
        folder.join("settings.ron").display().to_string()
    );
    drop(engine);

    assert_eq!(tree(&root), before, "nothing written to the install folder");
    let next = Launch::prepare(&root, &env_in(&data)).unwrap();
    assert_eq!(
        next.settings.master_volume, 0.25,
        "the next launch reads them"
    );
}
