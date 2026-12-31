//! Helpers for the packaged-game tests: Lamplight packaged and played by script.

#![allow(dead_code)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use concordia_api::{Engine, EngineConfig};
use concordia_package::{
    Layout, NativeCode, PackageOptions, Packaged, PlayerBuild, StockPlayer, package_project,
};
use concordia_player::{GameCode, Launch};
use concordia_runtime::Playback;
use concordia_save::{Os, PlatformEnv};
use concordia_shaders::ShaderCompiler;
use serde_json::{Value, json};

/// Lamplight's main scene.
pub const TOWN: &str = "scenes/town.scene.ron";

/// Scripted input: the title screen's keys, then a walk (tick, key, pressed).
pub const INPUTS: [(u64, &str, bool); 8] = [
    (5, "ArrowDown", true),
    (6, "ArrowDown", false),
    (20, "Enter", true),
    (21, "Enter", false),
    (40, "W", true),
    (100, "W", false),
    (110, "D", true),
    (150, "D", false),
];

/// [`play_scripted`]'s world hashes for Lamplight, the same on every platform.
pub const REPLAY_HASHES: [&str; 6] = [
    "221f217aefb77250fdda62470fe1a78fb6dbcc9aed3308f08467a88989aec86a",
    "d6315758ad97ab12a67019ffbebc7a8600027a50a4519fdde99531004a8d641f",
    "038467897d002fb3517423a3d7bdeda292309befb608cbabec5824bd24959e08",
    "02359cf9db57b75a9b130d0f0826ba527d242fd1a3a60cd74ea43d7551f5ca0d",
    "0f50ee2de9fc19c97ef4b9709d1686a4ccd4a8fd041ac1f2d09b0ac1f85683a0",
    "2b0bae1c42fa4849ddf7f0be7b168be4d8b6168c30cb55e64ab9674949f72dc5",
];

/// Lamplight in `dir/game`, with its rules and fog modules built in.
pub fn lamplight(dir: &Path) -> PathBuf {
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
pub fn scratch() -> tempfile::TempDir {
    tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap()
}

/// The tests' shared, cached `slangc`.
pub fn compiler() -> Arc<dyn ShaderCompiler> {
    Arc::new(concordia_testkit::shaders::shader_compiler())
}

/// Lamplight's native code, linked into this test as its own player links it.
pub fn lamplight_code() -> GameCode {
    GameCode::new().module::<lamplight_fog::ConcordiaModule>("build/lamplight_fog")
}

/// Lamplight packaged for the host from a copy in `dir/src` into the bundle `dir/bundle`, to be
/// played in this process with [`lamplight_code`] (so its own player isn't built).
pub fn packaged(dir: &Path) -> Packaged {
    package(
        &lamplight(&dir.join("src")),
        &dir.join("bundle"),
        linked_code(),
    )
}

/// Lamplight's native code as already linked: its own player isn't built.
pub fn linked_code() -> NativeCode {
    NativeCode::Linked(lamplight_code().descriptions().unwrap())
}

/// How the tests build a game's own player: unoptimized, with the Engine API, in a target folder
/// kept between runs.
pub fn player_build() -> NativeCode {
    NativeCode::Build(PlayerBuild {
        target_dir: Some(Path::new(env!("CARGO_TARGET_TMPDIR")).join("game-player-build")),
        release: false,
        dev: true,
        ..PlayerBuild::default()
    })
}

/// The project at `src` packaged for the host into `bundle`.
pub fn package(src: &Path, bundle: &Path, native: NativeCode) -> Packaged {
    let project = concordia_app::Project::load(src).unwrap();
    let mut db = project.asset_db().unwrap().expect("[assets] is on");
    package_project(src, &mut db, bundle, &package_options(native)).unwrap()
}

/// The tests' package options: this build's player and the shared compiler.
pub fn package_options(native: NativeCode) -> PackageOptions {
    PackageOptions {
        program: concordia_package::Program::Player,
        player: StockPlayer::Given(env!("CARGO_BIN_EXE_concordia-player").into()),
        native,
        backend: None,
        version: "1.0.0".into(),
        layout: Layout::Packed,
        compiler: Some(compiler()),
    }
}

/// A Linux-style platform whose per-user folders sit in `data`.
pub fn env_in(data: &Path) -> PlatformEnv {
    PlatformEnv {
        os: Os::Linux,
        home: Some(data.to_owned()),
        xdg_data_home: Some(data.to_owned()),
        appdata: None,
    }
}

/// `config`, reproducible: fixed ids and one job thread.
pub fn reproducible(mut config: EngineConfig) -> EngineConfig {
    config.deterministic_ids = Some(5);
    config.threads = std::num::NonZeroUsize::MIN;
    config.journal.sync = false;
    config
}

/// What `concordia run` builds for `root` (file watching on), headless.
pub fn run_config(root: &Path) -> EngineConfig {
    run_config_with(root, compiler())
}

/// [`run_config`], compiling shaders with `compiler`.
pub fn run_config_with(root: &Path, compiler: Arc<dyn ShaderCompiler>) -> EngineConfig {
    let project = concordia_app::Project::load(root)
        .unwrap()
        .with_file_watching(true)
        .with_shader_compiler(compiler);
    reproducible(project.engine_config_for(Playback::Headless).unwrap())
}

/// What the player builds for the package installed at `install`, its per-user folders in
/// `data`, headless.
pub fn player_config(install: &Path, data: &Path) -> EngineConfig {
    player_config_with(install, data, lamplight_code())
}

/// [`player_config`] for a game whose native code is `code`.
pub fn player_config_with(install: &Path, data: &Path, code: GameCode) -> EngineConfig {
    let launch = Launch::prepare_with(install, &env_in(data), code).unwrap();
    reproducible(launch.engine_config(Playback::Headless).unwrap())
}

/// Opens the town, plays the scripted input and returns the world hash every 30 ticks.
pub async fn play_scripted(config: EngineConfig) -> Vec<String> {
    play_scripted_then(config, |_, _| async {}).await
}

/// [`play_scripted`], then `after` with the engine and session before the engine stops.
pub async fn play_scripted_then<F, Fut>(config: EngineConfig, after: F) -> Vec<String>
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
pub fn snapshot(root: &Path) -> BTreeMap<PathBuf, (u64, Option<SystemTime>)> {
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

/// The play world rendered at the end of the scripted replay, as RGBA.
pub async fn frame(
    handle: concordia_api::EngineHandle,
    s: concordia_core::id::SessionId,
) -> Vec<u8> {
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

/// A command that runs the program given as its next argument in a virtual display on software
/// Vulkan, with nothing else in its environment and its per-user folders in `data` (made).
/// `None`, said on stderr, on a machine without xvfb or lavapipe that isn't required to have them.
#[cfg(target_os = "linux")]
pub fn on_a_virtual_display(data: &Path) -> Option<std::process::Command> {
    let backend = concordia_rhi_select::resolve(concordia_rhi_select::BackendChoice::Auto);
    let driver = std::fs::read_dir("/usr/share/vulkan/icd.d")
        .into_iter()
        .flatten()
        .filter_map(|e| Some(e.ok()?.path()))
        .find(|p| p.to_string_lossy().contains("lvp_icd"));
    let (Some(driver), true) = (driver, Path::new("/usr/bin/xvfb-run").is_file()) else {
        let required = concordia_testkit::device_required(backend);
        assert!(!required, "needs xvfb and Mesa's lavapipe");
        eprintln!("skipped: needs xvfb and Mesa's lavapipe");
        return None;
    };
    std::fs::create_dir_all(data).unwrap();
    let mut command = std::process::Command::new("/usr/bin/xvfb-run");
    command
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", data)
        .env("XDG_DATA_HOME", data)
        .env("VK_DRIVER_FILES", driver)
        .args(["-a", "-s", "-screen 0 1280x720x24"]);
    Some(command)
}
