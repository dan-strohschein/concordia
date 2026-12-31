//! The player (M19 19.1b and the integration pass): it plays a packaged Lamplight as
//! `concordia run` plays the project, reads assets and shaders only from the pack, writes nothing
//! to its install folder, and serves the Engine API only when built with `dev` (ADR-0400 D8).
//!
//! Lamplight needs its fixtures: `just wasm` and `just native-fixtures`.

mod common;

use std::sync::Arc;

use common::{
    compiler, frame, lamplight, packaged, play_scripted, play_scripted_then, player_config,
    run_config, run_config_with, scratch, snapshot,
};
use concordia_player::{GAME_DIR, STATE_DIR};
use concordia_shaders::RecordingCompiler;
use serde_json::json;

/// A Lamplight replay from scripted input gives the same world hashes in the packaged player as
/// in `concordia run` on the project (each on its own copy of the game).
#[tokio::test(flavor = "multi_thread")]
async fn player_plays_a_project_like_run_does() {
    let dir = scratch();
    let run = lamplight(&dir.path().join("run"));
    let bundle = packaged(&dir.path().join("pkg")).dir;
    let ran = play_scripted(run_config(&run)).await;
    let data = dir.path().join("data");
    let player = play_scripted(player_config(&bundle, &data)).await;
    assert_eq!(
        player, ran,
        "the player's world hashes match concordia run's"
    );
    assert_eq!(ran, common::REPLAY_HASHES, "the same on every platform");
    assert!(
        ran.windows(2).any(|w| w[0] != w[1]),
        "the input changes the world: {ran:?}"
    );
}

/// The player reads assets only through the pack: with the project it was cooked from gone, the
/// bundle holds no source asset or sidecar, every asset the engine knows is a packed one, and an
/// import is refused naming the file.
#[tokio::test(flavor = "multi_thread")]
async fn player_reads_assets_only_through_the_pack() {
    let dir = scratch();
    let packaged = packaged(&dir.path().join("pkg"));
    let pack = std::fs::metadata(packaged.dir.join("base.cpak"))
        .unwrap()
        .len();
    println!(
        "Lamplight: {} assets, {} files, {} shaders, {} bytes raw, {pack} bytes packed",
        packaged.reach.assets.assets.len(),
        packaged.reach.files.len(),
        packaged.shaders,
        packaged.raw_bytes
    );
    assert!(
        packaged.shaders >= 165,
        "the fixed list ships: {}",
        packaged.shaders
    );
    std::fs::remove_dir_all(dir.path().join("pkg/src")).unwrap();
    let bundled: Vec<_> = snapshot(&packaged.dir).into_keys().collect();
    assert!(
        bundled.iter().all(|p| {
            let p = p.to_string_lossy();
            !p.ends_with(".import.ron") && !p.ends_with(".gltf") && !p.ends_with(".glb")
        }),
        "no source asset or sidecar ships: {bundled:?}"
    );
    let data = dir.path().join("data");
    let hashes = play_scripted_then(
        player_config(&packaged.dir, &data),
        |handle, s| async move {
            let listed = handle.call(s, "asset.list", json!({})).await.unwrap();
            let assets = listed["assets"].as_array().unwrap();
            assert_eq!(assets.len(), packaged.reach.assets.assets.len());
            assert!(
                assets
                    .iter()
                    .all(|a| a["importer"] == concordia_assets::PACKED_IMPORTER),
                "{listed}"
            );
            let path = assets[0]["path"].as_str().unwrap().to_owned();
            let refused = handle
                .call(s, "asset.import", json!({ "path": path }))
                .await
                .unwrap_err();
            assert!(
                refused.message.contains("not in the package"),
                "{}",
                refused.message
            );
        },
    )
    .await;
    assert_eq!(hashes.len(), 6);
    let game = data.join("m2-lamplight").join(GAME_DIR);
    assert!(
        game.join("scenes/town.scene.ron").is_file(),
        "scenes unpack"
    );
    let unpacked: Vec<_> = snapshot(&game).into_keys().collect();
    assert!(
        unpacked
            .iter()
            .all(|p| !p.to_string_lossy().ends_with(".import.ron")),
        "{unpacked:?}"
    );
}

/// A player writes only to its per-user folder: playing a packaged game leaves every file and
/// folder of the bundle as it was, and the scene journal lands in the per-user folder.
#[tokio::test(flavor = "multi_thread")]
async fn player_never_writes_to_its_install_folder() {
    let dir = scratch();
    let install = packaged(&dir.path().join("pkg")).dir;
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

/// The packaged player renders with no shader compiler: with `SLANG_DIR` pointing nowhere, its
/// frame of the replay's end matches `concordia run`'s within the gate's golden tolerance.
#[tokio::test(flavor = "multi_thread")]
async fn player_renders_with_no_slangc() {
    let backend = concordia_rhi_select::resolve(concordia_rhi_select::BackendChoice::Auto);
    if concordia_rhi_select::new_headless(backend).is_err() {
        assert!(!concordia_testkit::device_required(backend), "no GPU");
        return;
    }
    let dir = scratch();
    let run = lamplight(&dir.path().join("run"));
    let bundle = packaged(&dir.path().join("pkg")).dir;
    let (tx, rx) = tokio::sync::oneshot::channel();
    play_scripted_then(run_config(&run), |h, s| async move {
        let _ = tx.send(frame(h, s).await);
    })
    .await;
    let ran = rx.await.unwrap();
    // SAFETY: no other thread reads the environment now; the run engine has stopped and the
    // player's isn't built yet. The tests' compiler located `slangc` before this.
    unsafe { std::env::set_var("SLANG_DIR", dir.path().join("no-slang-here")) };
    let (tx, rx) = tokio::sync::oneshot::channel();
    play_scripted_then(
        player_config(&bundle, &dir.path().join("data")),
        |h, s| async move {
            let _ = tx.send(frame(h, s).await);
        },
    )
    .await;
    let played = rx.await.unwrap();
    let image = |png: &[u8]| concordia_testkit::golden::RgbaImage::from_png(png).unwrap();
    let score = concordia_testkit::golden::flip_score(&image(&ran), &image(&played)).unwrap();
    let tolerance = concordia_testkit::golden::Golden::from_env()
        .tolerance("gates", "m2_lamplight_dawn")
        .unwrap();
    println!("player vs run: {score:?}");
    assert!(
        tolerance.accepts(&score),
        "the player's frame differs from concordia run's: {score:?} over {tolerance:?}"
    );
}

/// Every shader `concordia run` compiles while it plays and renders the replay is one the cook
/// ships: the static list lacks nothing the game asks for, and nothing has no key.
#[tokio::test(flavor = "multi_thread")]
async fn replays_request_nothing_the_static_list_lacks() {
    let backend = concordia_rhi_select::resolve(concordia_rhi_select::BackendChoice::Auto);
    if concordia_rhi_select::new_headless(backend).is_err() {
        assert!(!concordia_testkit::device_required(backend), "no GPU");
        return;
    }
    let dir = scratch();
    let run = lamplight(&dir.path().join("run"));
    let bundle = packaged(&dir.path().join("pkg")).dir;
    let roots = concordia_runtime::shader_roots(&run.join(".concordia/ddc")).unwrap();
    let recording = Arc::new(RecordingCompiler::new(compiler(), roots));
    let (tx, rx) = tokio::sync::oneshot::channel();
    let config = run_config_with(&run, recording.clone());
    play_scripted_then(config, |h, s| async move {
        let _ = tx.send(frame(h, s).await);
    })
    .await;
    assert!(!rx.await.unwrap().is_empty(), "a frame rendered");
    let recorded = recording.recorded();
    assert!(recorded.unkeyed.is_empty(), "{:?}", recorded.unkeyed);
    assert!(!recorded.keys.is_empty(), "the replay compiles shaders");
    let (_, packs) = concordia_package::open_package(&bundle).unwrap();
    let shipped: std::collections::BTreeSet<String> = packs.names().into_iter().collect();
    let lacking: Vec<String> = recorded
        .keys
        .iter()
        .filter(|k| !shipped.contains(&concordia_package::shader_entry(k)))
        .map(ToString::to_string)
        .collect();
    assert!(lacking.is_empty(), "the pack lacks {lacking:#?}");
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
