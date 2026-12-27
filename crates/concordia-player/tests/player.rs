//! The player (M19 19.1b and the integration pass): it plays a packaged Lamplight as
//! `concordia run` plays the project, reads assets and shaders only from the pack, writes nothing
//! to its install folder, and serves the Engine API only when built with `dev` (ADR-0400 D8).
//!
//! Lamplight needs its fixtures: `just wasm` and `just native-fixtures`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use concordia_api::{Engine, EngineConfig};
use concordia_package::{Layout, PackageOptions, Packaged, package_project};
use concordia_player::{GAME_DIR, Launch, STATE_DIR};
use concordia_runtime::Playback;
use concordia_save::{Os, PlatformEnv};
use concordia_shaders::{RecordingCompiler, ShaderCompiler};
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

/// A scratch folder on disk (not `/tmp`, which is RAM).
fn scratch() -> tempfile::TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap()
}

/// The tests' shared, cached `slangc`.
fn compiler() -> Arc<dyn ShaderCompiler> {
    Arc::new(concordia_testkit::shaders::shader_compiler())
}

/// Lamplight packaged for the host from a copy in `dir/src` into the bundle `dir/bundle`.
fn packaged(dir: &Path) -> Packaged {
    let src = lamplight(&dir.join("src"));
    let project = concordia_app::Project::load(&src).unwrap();
    let mut db = project.asset_db().unwrap().expect("[assets] is on");
    let options = PackageOptions {
        player: PathBuf::from(env!("CARGO_BIN_EXE_concordia-player")),
        backend: None,
        version: "1.0.0".into(),
        layout: Layout::Packed,
        compiler: Some(compiler()),
    };
    package_project(&src, &mut db, &dir.join("bundle"), &options).unwrap()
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
    run_config_with(root, compiler())
}

/// [`run_config`], compiling shaders with `compiler`.
fn run_config_with(root: &Path, compiler: Arc<dyn ShaderCompiler>) -> EngineConfig {
    let project = concordia_app::Project::load(root)
        .unwrap()
        .with_file_watching(true)
        .with_shader_compiler(compiler);
    reproducible(project.engine_config_for(Playback::Headless).unwrap())
}

/// What the player builds for the package installed at `install`, its per-user folders in
/// `data`, headless.
fn player_config(install: &Path, data: &Path) -> EngineConfig {
    let launch = Launch::prepare(install, &env_in(data)).unwrap();
    reproducible(launch.engine_config(Playback::Headless).unwrap())
}

/// Opens the town, plays the scripted input and returns the world hash every 30 ticks.
async fn play_scripted(config: EngineConfig) -> Vec<String> {
    play_scripted_then(config, |_, _| async {}).await
}

/// [`play_scripted`], then `after` with the engine and session before the engine stops.
async fn play_scripted_then<F, Fut>(config: EngineConfig, after: F) -> Vec<String>
where
    F: FnOnce(concordia_api::EngineHandle, concordia_core::id::SessionId) -> Fut,
    Fut: std::future::Future<Output = ()>,
{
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
    after(handle, session).await;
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

/// The play world rendered at the end of the scripted replay, as RGBA.
async fn frame(handle: concordia_api::EngineHandle, s: concordia_core::id::SessionId) -> Vec<u8> {
    use base64::Engine as _;
    let shot = handle
        .call(
            s,
            "capture.screenshot",
            json!({"world": "play", "width": 320, "height": 180}),
        )
        .await
        .unwrap_or_else(|e| panic!("capture.screenshot: {}", e.message));
    base64::engine::general_purpose::STANDARD
        .decode(shot["image"]["data_base64"].as_str().unwrap())
        .unwrap()
}

/// The packaged player renders with no shader compiler: with `SLANG_DIR` pointing nowhere, its
/// frame of the replay's end matches `concordia run`'s within the gate's golden tolerance.
#[tokio::test(flavor = "multi_thread")]
async fn player_renders_with_no_slangc() {
    let backend = concordia_rhi_select::BackendChoice::Auto.resolve();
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
    let backend = concordia_rhi_select::BackendChoice::Auto.resolve();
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
