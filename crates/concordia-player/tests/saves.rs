//! M19 19.6: the player's saves and settings go in the platform's per-user folder (`[saves]
//! location = "user"`), through the Engine API's `save.*` and `settings.set`, and never in the
//! install folder. The next launch reads the save and the settings back.
//!
//! The game is a cooked package without shaders or a player binary, which saving doesn't need.

use std::path::Path;

use concordia_api::Engine;
use concordia_assets::AssetDb;
use concordia_core::id::SystemIdGen;
use concordia_package::{
    ENGINE_VERSION, Layout, PACKAGE_FORMAT, PackageManifest, cook, write_package,
};
use concordia_player::Launch;
use concordia_runtime::Playback;
use concordia_save::{Os, PlatformEnv};
use serde_json::json;

const AGENT: &str = "agent:tester";

/// The game's manifest: it asks for project-folder saves, which the player moves to the user
/// folder.
const MANIFEST: &str = "[project]\nname = \"saver\"\n\n[scene]\nmain = \"scenes/main.scene.ron\"\n\n[saves]\nlocation = \"project\"\ngame_id = \"saver-game\"\n";

const SCENE: &str = "Scene(format: 1, id: \"0193a1c2-7e40-7000-8000-000000000001\", name: \"Main\", entities: [])\n";

/// The small game cooked and packaged in `dir/game`.
fn install(dir: &Path) -> std::path::PathBuf {
    install_with(dir, MANIFEST)
}

/// [`install`] with its own `concordia.toml`.
fn install_with(dir: &Path, manifest: &str) -> std::path::PathBuf {
    let src = dir.join("src");
    std::fs::create_dir_all(src.join("scenes")).unwrap();
    std::fs::write(src.join("concordia.toml"), manifest).unwrap();
    std::fs::write(src.join("scenes/main.scene.ron"), SCENE).unwrap();
    let mut db = AssetDb::new(&src, Box::new(SystemIdGen)).unwrap();
    let cooked = cook(&src, &mut db, &[]).unwrap();
    let manifest = PackageManifest {
        format: PACKAGE_FORMAT,
        game: cooked.game.clone(),
        version: "1.0.0".into(),
        engine_version: ENGINE_VERSION.to_owned(),
        backend: "vulkan".into(),
        entry_scene: cooked.entry_scene.clone(),
        packs: Vec::new(),
    };
    let root = dir.join("game");
    write_package(&root, manifest, &cooked.entries, Layout::Packed).unwrap();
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
    let mut engine = Engine::new(next.engine_config(Playback::Headless).unwrap()).unwrap();
    let s = engine.open_session();
    let read = engine
        .call(s, "save.read", json!({"slot": "slot1"}))
        .unwrap();
    assert_eq!(read["text"], "{\"level\": 3}", "and the save");
}

/// A game without `[saves]` still plays with the player's saved settings, and can change them.
#[test]
fn a_game_without_saves_still_applies_the_players_settings() {
    let dir = tempfile::tempdir().unwrap();
    let manifest =
        "[project]\nname = \"saver-game\"\n\n[scene]\nmain = \"scenes/main.scene.ron\"\n";
    let root = install_with(dir.path(), manifest);
    let env = env_in(&dir.path().join("data"));
    let first = Launch::prepare(&root, &env).unwrap();
    let saved = concordia_script_protocol::save::UserSettings {
        quality: 0,
        ..Default::default()
    };
    concordia_save::SaveStore::new(first.user)
        .write_settings(&saved)
        .unwrap();

    let launch = Launch::prepare(&root, &env).unwrap();
    assert_eq!(launch.settings, saved);
    let mut engine = Engine::new(launch.engine_config(Playback::Headless).unwrap()).unwrap();
    let s = engine.open_session();
    engine
        .call(s, "scene.open", json!({"path": "scenes/main.scene.ron"}))
        .unwrap();
    engine.call(s, "sim.step", json!({"ticks": 1})).unwrap();
    let play = engine.world(concordia_api::WorldSel::play).unwrap();
    let applied = play
        .resource::<concordia_script_protocol::save::AppliedSettings>()
        .expect("the play world has the player's settings");
    assert_eq!(applied.settings, saved);
}
