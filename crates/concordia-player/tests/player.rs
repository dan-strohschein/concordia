//! The player (M19 19.1b): it plays Lamplight as `concordia run` does, writes nothing to its
//! install folder, and serves the Engine API only when built with `dev` (ADR-0400 D8).
//!
//! Lamplight needs its fixtures: `just wasm` and `just native-fixtures`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use concordia_api::{Engine, EngineConfig};
use concordia_player::{Launch, STATE_DIR};
use concordia_runtime::Playback;
use concordia_save::{Os, PlatformEnv};
use serde_json::{Value, json};

/// Lamplight's main scene.
const TOWN: &str = "scenes/town.scene.ron";

/// Scripted input: the title screen's keys, then a walk (tick, key, pressed).
const INPUTS: [(u64, &str, bool); 8] = [
    (5, "ArrowDown", true),
    (6, "ArrowDown", false),
    (20, "Enter", true),
    (21, "Enter", false),
    (40, "W", true),
    (100, "W", false),
    (110, "D", true),
    (150, "D", false),
];

/// Lamplight in `dir/game`, with its rules and fog modules built in.
fn lamplight(dir: &Path) -> PathBuf {
    let root = dir.join("game");
    concordia_tests::copy_example("m2-lamplight", &root).unwrap();
    std::fs::create_dir_all(root.join("build")).unwrap();
    let rules =
        concordia_tests::wasm_fixture_path("lamplight_rules").unwrap_or_else(|e| panic!("{e}"));
    std::fs::copy(rules, root.join("build/lamplight_rules.wasm")).unwrap();
    let fog =
        concordia_tests::native_fixture_path("lamplight_fog").unwrap_or_else(|e| panic!("{e}"));
    let file = format!("build/lamplight_fog.{}", std::env::consts::DLL_EXTENSION);
    std::fs::copy(fog, root.join(file)).unwrap();
    root
}

/// A Linux-style platform whose per-user folders sit in `data`.
fn env_in(data: &Path) -> PlatformEnv {
    PlatformEnv {
        os: Os::Linux,
        home: Some(data.to_owned()),
        xdg_data_home: Some(data.to_owned()),
        appdata: None,
    }
}

/// `config`, reproducible: fixed ids and one job thread.
fn reproducible(mut config: EngineConfig) -> EngineConfig {
    config.deterministic_ids = Some(5);
    config.threads = std::num::NonZeroUsize::MIN;
    config.journal.sync = false;
    config
}

/// What `concordia run` builds for `root` (file watching on), headless.
fn run_config(root: &Path) -> EngineConfig {
    let project = concordia_app::Project::load(root)
        .unwrap()
        .with_file_watching(true);
    reproducible(project.engine_config_for(Playback::Headless).unwrap())
}

/// What the player builds for `root`, its per-user folders in `data`, headless.
fn player_config(root: &Path, data: &Path) -> EngineConfig {
    let launch = Launch::prepare(root, &env_in(data)).unwrap();
    reproducible(launch.engine_config(Playback::Headless).unwrap())
}

/// Opens the town, plays the scripted input and returns the world hash every 30 ticks.
async fn play_scripted(config: EngineConfig) -> Vec<String> {
    let handle = Engine::new(config).unwrap().spawn();
    let session = handle.open_session().await.unwrap();
    let call = |method: &'static str, params: Value| {
        let handle = handle.clone();
        async move {
            handle
                .call(session, method, params)
                .await
                .unwrap_or_else(|e| panic!("{method}: {}", e.message))
        }
    };
    call("scene.open", json!({ "path": TOWN })).await;
    let events: Vec<Value> = INPUTS
        .iter()
        .map(|(tick, key, pressed)| {
            json!({"tick": tick, "event": {"Key": {"key": key, "pressed": pressed}}})
        })
        .collect();
    call("input.inject", json!({ "events": events })).await;
    let mut hashes = Vec::new();
    for _ in 0..6 {
        let stepped = call("sim.step", json!({"ticks": 30})).await;
        hashes.push(stepped["world_hash"].as_str().unwrap().to_owned());
    }
    hashes
}

/// Every file and folder under `root`: its size and modification time.
fn snapshot(root: &Path) -> BTreeMap<PathBuf, (u64, Option<SystemTime>)> {
    let mut out = BTreeMap::new();
    let mut stack = vec![root.to_owned()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).unwrap().map(Result::unwrap) {
            let meta = entry.metadata().unwrap();
            let path = entry.path();
            out.insert(
                path.strip_prefix(root).unwrap().to_owned(),
                (meta.len(), meta.modified().ok()),
            );
            if meta.is_dir() {
                stack.push(path);
            }
        }
    }
    out
}

/// A Lamplight replay from scripted input gives the same world hashes in the player as in
/// `concordia run` (each on its own copy of the game). Until the cooked pack, the player has no
/// model importer, so Lamplight's skeletons don't load from the project folder and its
/// `AnimGraphState` and `Pose` differ from tick 0: this runs in the integration pass, with the
/// pack-backed source in `PlayerTools`.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the cooked pack (19.3/19.4): the player imports no models"]
async fn player_plays_a_project_like_run_does() {
    let dir = tempfile::tempdir().unwrap();
    let run = lamplight(&dir.path().join("run"));
    let played = lamplight(&dir.path().join("player"));
    let ran = play_scripted(run_config(&run)).await;
    let data = dir.path().join("data");
    let player = play_scripted(player_config(&played, &data)).await;
    assert_eq!(
        player, ran,
        "the player's world hashes match concordia run's"
    );
    assert!(
        ran.windows(2).any(|w| w[0] != w[1]),
        "the input changes the world: {ran:?}"
    );
}

/// A player writes only to its per-user folder: playing a game whose derived data is already
/// there (what the cooked pack will hold) leaves every file and folder of the install as it was,
/// and the scene journal lands in the per-user folder.
#[tokio::test(flavor = "multi_thread")]
async fn player_never_writes_to_its_install_folder() {
    let dir = tempfile::tempdir().unwrap();
    let install = lamplight(dir.path());
    // Until the pack (19.3/19.4), a run with the tools fills the install's derived data.
    play_scripted(run_config(&install)).await;
    std::fs::remove_dir_all(install.join(".concordia/journal")).unwrap();
    let before = snapshot(&install);
    let data = dir.path().join("data");
    play_scripted(player_config(&install, &data)).await;
    let after = snapshot(&install);
    let changed: Vec<_> = after
        .iter()
        .filter(|(path, stamp)| before.get(*path) != Some(stamp))
        .map(|(path, _)| path)
        .chain(before.keys().filter(|path| !after.contains_key(*path)))
        .collect();
    assert!(changed.is_empty(), "the player wrote {changed:?}");
    let user = data.join("m2-lamplight");
    assert!(
        user.join(STATE_DIR).join("journal").is_dir(),
        "the journal is in the per-user folder"
    );
}

/// The player has no Engine API unless built with `dev` (ADR-0400 D8): only a dev build takes
/// `--engine-api-port`.
#[test]
fn player_has_no_engine_api_unless_dev() {
    let player = env!("CARGO_BIN_EXE_concordia-player");
    let help = std::process::Command::new(player)
        .arg("--help")
        .output()
        .unwrap();
    assert!(help.status.success());
    let help = String::from_utf8_lossy(&help.stdout);
    assert_eq!(
        help.contains("--engine-api-port"),
        cfg!(feature = "dev"),
        "{help}"
    );
    assert_eq!(concordia_player::ENGINE_API, cfg!(feature = "dev"));
    if !cfg!(feature = "dev") {
        let asked = std::process::Command::new(player)
            .args(["--engine-api-port", "0"])
            .output()
            .unwrap();
        assert_eq!(asked.status.code(), Some(2), "a release build refuses it");
        assert!(String::from_utf8_lossy(&asked.stderr).contains("--engine-api-port"));
    }
}
