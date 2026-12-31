//! A game's code in its package (M19 19.5): native modules linked into its own player, WASM
//! precompiled, the enabled plugins, and the effects scripts describe.
//!
//! Needs the fixtures (`just wasm`, `just native-fixtures`) and, for the native test, cargo.

mod common;
mod effect_script;

use std::collections::{BTreeMap, BTreeSet};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use common::{
    INPUTS, TOWN, frame, lamplight, package, packaged, play_scripted, player_build, player_config,
    player_config_with, run_config, scratch, snapshot,
};
use concordia_api::Engine;
use concordia_evolve::{Capability, LockEntry, Lockfile, PluginDir, PluginSource, Scope};
use concordia_package::{NativeCode, Packaged, PackedCode, open_package};
use concordia_player::{GAME_DIR, GameCode, Launch};
use serde_json::{Value, json};

const HELLO_WASM: &str = "concordia.hello-wasm";
const HELLO_NATIVE: &str = "concordia.hello-native";

/// The names in the package's packs.
fn entries(packaged: &Packaged) -> BTreeSet<String> {
    let (_, packs) = open_package(&packaged.dir).unwrap();
    packs.names().into_iter().collect()
}

/// The bundle's files, and the packs' entries, that are dynamic libraries.
fn libraries(packaged: &Packaged) -> Vec<String> {
    let files = snapshot(&packaged.dir).into_keys();
    files
        .map(|p| p.to_string_lossy().into_owned())
        .chain(entries(packaged))
        .filter(|n| [".so", ".dylib", ".dll"].iter().any(|e| n.ends_with(e)))
        .collect()
}

fn write(root: &Path, rel: &str, text: impl AsRef<[u8]>) {
    let path = root.join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The packaged player binary run without a window, its per-user folders in `data`, playing the
/// scripted replay over stdin and stdout: the world hash every 30 ticks.
fn play_binary(player: &Path, data: &Path) -> Vec<String> {
    let mut child = Command::new(player)
        .args(["--headless", "--deterministic-ids", "5"])
        .env("HOME", data)
        .env("XDG_DATA_HOME", data)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut call = |method: &str, params: Value| -> Value {
        let request = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        writeln!(stdin, "{request}").unwrap();
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        let reply: Value = serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line:?}"));
        assert!(reply["error"].is_null(), "{method}: {reply}");
        reply["result"].clone()
    };
    call("scene.open", json!({ "path": TOWN }));
    let events: Vec<Value> = INPUTS
        .iter()
        .map(|(tick, key, pressed)| {
            json!({"tick": tick, "event": {"Key": {"key": key, "pressed": pressed}}})
        })
        .collect();
    call("input.inject", json!({ "events": events }));
    let hashes = (0..6)
        .map(|_| {
            let stepped = call("sim.step", json!({"ticks": 30}));
            stepped["world_hash"].as_str().unwrap().to_owned()
        })
        .collect();
    drop(stdin);
    assert!(child.wait().unwrap().success());
    hashes
}

/// A game with a native module gets its own player, built with the module linked in: no dynamic
/// library ships, and the replay's hashes are `concordia run`'s. The stock player refuses the
/// package, naming the module.
#[tokio::test(flavor = "multi_thread")]
async fn native_modules_link_into_the_player() {
    // A fixed folder, so a second run rebuilds only the game's own crates.
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("native-game");
    if dir.exists() {
        std::fs::remove_dir_all(&dir).unwrap();
    }
    let src = lamplight(&dir.join("src"));
    let packaged = package(&src, &dir.join("bundle"), player_build());
    assert_eq!(libraries(&packaged), Vec::<String>::new());
    assert!(
        src.join(".concordia/player/Cargo.toml").is_file(),
        "the generated crate is under .concordia"
    );
    assert_ne!(
        packaged.player,
        Path::new(env!("CARGO_BIN_EXE_concordia-player")),
        "the package reports the player built for the game"
    );
    let notices =
        concordia_package::player_notices(&packaged.player, concordia_package::Program::Player)
            .unwrap();
    assert!(
        notices.contains("Jolt Physics"),
        "its notices are beside it"
    );

    let ran = play_scripted(run_config(&lamplight(&dir.join("run")))).await;
    let player = packaged
        .dir
        .join(format!("concordia-player{}", std::env::consts::EXE_SUFFIX));
    let played = play_binary(&player, &dir.join("data"));
    assert_eq!(played, ran, "the player's hashes match concordia run's");

    let stock = Launch::prepare(&packaged.dir, &common::env_in(&dir.join("stock"))).unwrap_err();
    let message = stock.to_string();
    assert!(message.contains("build/lamplight_fog"), "{message}");
}

/// WASM modules ship as compiled code only, and the player runs them without compiling: with the
/// package's artifacts, its engine loads both of Lamplight's modules.
#[tokio::test(flavor = "multi_thread")]
async fn wasm_modules_ship_precompiled() {
    let dir = scratch();
    let packaged = packaged(&dir.path().join("pkg"));
    let names = entries(&packaged);
    assert!(names.contains("script/build/lamplight_rules.wasm"));
    assert!(
        !names
            .iter()
            .any(|n| n.starts_with("file/") && n.ends_with(".wasm")),
        "no WASM ships as a file"
    );
    let (_, packs) = open_package(&packaged.dir).unwrap();
    let code = PackedCode::read(&packs).unwrap();
    let rules = &code.scripts["build/lamplight_rules.wasm"];
    let built = concordia_tests::wasm_fixture_path("lamplight_rules").unwrap();
    let wasm = std::fs::read(built).unwrap();
    assert_eq!(rules.wasm_hash(), blake3::hash(&wasm).to_hex().as_str());

    let data = dir.path().join("data");
    let mut engine = Engine::new(player_config(&packaged.dir, &data)).unwrap();
    let session = engine.open_session();
    let modules = engine
        .call(session, "script.reload", json!({"actor": "agent:test"}))
        .unwrap_or_else(|e| panic!("script.reload: {e:?}"));
    assert!(modules.to_string().contains("lamplight"), "{modules}");
    let game = data.join("m2-lamplight").join(GAME_DIR);
    let unpacked = snapshot(&game).into_keys();
    let wasm: Vec<PathBuf> = unpacked
        .filter(|p| p.extension().is_some_and(|e| e == "wasm"))
        .collect();
    assert!(wasm.is_empty(), "the player has no WASM file: {wasm:?}");
}

/// Locks the plugin in `rel`, granting `hello-wasm` what it needs and approving native code.
fn lock(lockfile: &mut Lockfile, root: &Path, rel: &str) {
    let plugin = PluginDir::open(&root.join(rel)).unwrap();
    let hash = concordia_evolve::content_hash(&root.join(rel)).unwrap();
    let source = PluginSource::Path(rel.into());
    lockfile.insert(LockEntry::new(
        &plugin.manifest,
        source,
        hash,
        BTreeMap::new(),
    ));
    let grants = [
        (Capability::ApiMutate, "entity.*"),
        (Capability::FsRead, "assets/hello/**"),
    ];
    if plugin.id().as_str() != HELLO_WASM {
        return;
    }
    for (capability, scope) in grants {
        let scope = Scope::Only(vec![scope.into()]);
        concordia_evolve::grant(lockfile, &plugin.manifest, capability, scope).unwrap();
    }
}

/// A game listing `hello-wasm` (enabled) and a second copy of it, disabled, each with an asset;
/// with `native`, `hello-native` is enabled too.
fn plugin_game(root: &Path, native: bool) {
    let repo = concordia_tests::repo_root().join("examples/plugins");
    let wasm = concordia_tests::wasm_fixture_path("hello_wasm").unwrap_or_else(|e| panic!("{e}"));
    let wasm = std::fs::read(wasm).unwrap();
    let manifest = std::fs::read_to_string(repo.join("hello-wasm/evolve.toml")).unwrap();
    for (name, id) in [("hello-wasm", HELLO_WASM), ("off", "concordia.off")] {
        let dir = format!("plugins/{name}");
        let manifest = manifest.replace(HELLO_WASM, id);
        write(root, &format!("{dir}/evolve.toml"), manifest);
        write(root, &format!("{dir}/src/lib.rs"), "// code\n");
        write(root, &format!("{dir}/data/{name}.txt"), "content");
        write(root, &format!("{dir}/build/hello_wasm.wasm"), &wasm);
    }
    write(root, "assets/hello/greeting.txt", "hello");
    write(root, "assets/other.txt", "not granted");
    let mut lockfile = Lockfile::default();
    lock(&mut lockfile, root, "plugins/hello-wasm");
    let mut plugins = format!(
        "[plugins]\n\"{HELLO_WASM}\" = {{ path = \"plugins/hello-wasm\", enabled = true }}\n\
         \"concordia.off\" = {{ path = \"plugins/off\", enabled = false }}\n"
    );
    if native {
        let from = repo.join("hello-native");
        for file in ["evolve.toml", "Cargo.toml", "src/lib.rs"] {
            let bytes = std::fs::read(from.join(file)).unwrap();
            write(root, &format!("plugins/hello-native/{file}"), bytes);
        }
        lock(&mut lockfile, root, "plugins/hello-native");
        let id = concordia_evolve::PluginId::new(HELLO_NATIVE).unwrap();
        let at = "2026-12-27T00:00:00Z";
        concordia_evolve::approve(&mut lockfile, &id, "human:ada", at).unwrap();
        plugins += &format!(
            "\"{HELLO_NATIVE}\" = {{ path = \"plugins/hello-native\", enabled = true }}\n"
        );
    }
    write(root, "evolve.lock", lockfile.to_text());
    write(
        root,
        "scenes/main.scene.ron",
        "Scene(format: 1, id: \"0193a1c2-7e40-7000-8000-000000000001\", name: \"Main\", entities: [])\n",
    );
    write(
        root,
        "concordia.toml",
        format!(
            "[project]\nname = \"plugged\"\n\n[scene]\nmain = \"scenes/main.scene.ron\"\n\n[assets]\n\n{plugins}"
        ),
    );
}

#[test]
fn enabled_plugins_are_bundled_and_disabled_ones_are_not() {
    let dir = scratch();
    let src = dir.path().join("src");
    plugin_game(&src, true);
    let native = NativeCode::Linked(BTreeMap::new());
    let packaged = package(&src, &dir.path().join("bundle"), native);
    let names = entries(&packaged);
    for name in [
        "plugin/concordia.hello-wasm",
        "file/plugins/hello-wasm/evolve.toml",
        "file/plugins/hello-wasm/data/hello-wasm.txt",
        "file/plugins/hello-native/evolve.toml",
        "file/assets/hello/greeting.txt",
        "file/evolve.lock",
    ] {
        assert!(names.contains(name), "{name} ships: {names:?}");
    }
    let not = ["plugins/off", ".wasm", ".rs", "Cargo.toml", "other.txt"];
    let stray: Vec<_> = names
        .iter()
        .filter(|n| not.iter().any(|part| n.contains(part)) || n.contains("concordia.off"))
        .collect();
    assert!(stray.is_empty(), "{stray:?} must not ship");
    assert_eq!(libraries(&packaged), Vec::<String>::new());

    let code = GameCode::new().plugin(HELLO_NATIVE, hello_native::plugin);
    let data = dir.path().join("data");
    let mut engine = Engine::new(player_config_with(&packaged.dir, &data, code)).unwrap();
    let session = engine.open_session();
    let mut ok = |method: &str, params: Value| {
        engine
            .call(session, method, params)
            .unwrap_or_else(|e| panic!("{method}: {e:?}"))
    };
    let opened = json!({"client": "test", "actor": "agent:test"});
    ok("session.open", opened);
    ok("scene.open", json!({"path": "scenes/main.scene.ron"}));
    let spawned = ok("hello-wasm.spawn_counter", json!({"start": 0}));
    assert!(spawned["id"].is_string(), "the WASM plugin runs: {spawned}");
    let greeted = ok("hello-native.greet", json!({"name": "Ada"}));
    assert!(greeted["entity"].is_string(), "the native one: {greeted}");
    let listed = ok("plugin.list", json!({}));
    assert!(
        listed.to_string().contains("concordia.off"),
        "a disabled plugin stays listed: {listed}"
    );

    let refused = Launch::prepare(&packaged.dir, &common::env_in(&data)).unwrap_err();
    assert!(refused.to_string().contains(HELLO_NATIVE), "{refused}");
}

/// The engine's own plugins, which `concordia new` enables, only import and generate content: the
/// game packages without them or their approval, and plays with them listed as disabled.
#[test]
fn the_engines_authoring_plugins_do_not_ship() {
    let dir = scratch();
    let src = dir.path().join("src");
    plugin_game(&src, false);
    concordia_app::enable_first_party(&src, "2026-12-27T00:00:00Z").unwrap();
    let native = NativeCode::Linked(BTreeMap::new());
    let packaged = package(&src, &dir.path().join("bundle"), native);
    let stray: Vec<_> = entries(&packaged)
        .into_iter()
        .filter(|n| n.contains("concordia.obj") || n.contains("concordia.sfx"))
        .collect();
    assert!(stray.is_empty(), "{stray:?} must not ship");

    let config = player_config_with(&packaged.dir, &dir.path().join("data"), GameCode::new());
    let mut engine = Engine::new(config).unwrap();
    let session = engine.open_session();
    let listed = engine.call(session, "plugin.list", json!({})).unwrap();
    assert!(listed.to_string().contains("concordia.obj"), "{listed}");
}

/// A game whose script (`tests/effect_script`) shows an effect it describes by a constant or,
/// with `built`, one it puts together at run time.
fn effect_game(root: &Path, built: bool) {
    write(
        root,
        "scripts/fx/src/lib.rs",
        include_str!("effect_script/mod.rs"),
    );
    write(
        root,
        "materials/spark.material.ron",
        "(base_color: (1.0, 1.0, 1.0, 1.0), metallic: 0.0, roughness: 0.7)\n",
    );
    write(
        root,
        "materials/spark.material.ron.import.ron",
        "Sidecar(\n    id: \"0193c1d4-0000-7000-8000-000000000001\",\n    importer: \"material\",\n    importer_version: 1,\n    settings: {},\n    sub_assets: {},\n)\n",
    );
    write(
        root,
        "scenes/main.scene.ron",
        format!(
            r#"Scene(
    format: 1,
    id: "0193a1c2-7e40-7000-8000-000000000001",
    name: "Main",
    entities: [
        Entity(id: "0193a1c2-7e40-7000-8000-0000000000a1", components: {{
            "fx.Show": (built: {built}, done: false),
        }}),
        Entity(id: "0193a1c2-7e40-7000-8000-0000000000a2", components: {{
            "Camera": (exposure_ev100: 0.0),
            "Transform": (rotation: (0.0, 0.0, 0.0, 1.0), scale: (1.0, 1.0, 1.0), translation: (0.0, 0.0, 4.0)),
        }}),
    ],
)
"#
        ),
    );
    write(
        root,
        "concordia.toml",
        "[project]\nname = \"sparks\"\n\n[scene]\nmain = \"scenes/main.scene.ron\"\n\n[assets]\n\n[vfx]\n\n\
         [render]\ngi = \"off\"\n\n[scripts]\n[[scripts.module]]\nkind = \"native\"\npath = \"build/fx\"\nsource = \"scripts/fx/src\"\n",
    );
}

/// Whether a GPU can render the tests' frames.
fn has_gpu() -> bool {
    let backend = concordia_rhi_select::resolve(concordia_rhi_select::BackendChoice::Auto);
    let found = concordia_rhi_select::new_headless(backend).is_ok();
    assert!(
        found || !concordia_testkit::device_required(backend),
        "no GPU"
    );
    found
}

/// What the packaged effect game did: its package, `render.stats` and the errors it logged.
struct Shown {
    packaged: Packaged,
    stats: Value,
    errors: Vec<Value>,
}

/// Packages the effect game, and plays and renders four ticks of it.
async fn show(dir: &Path, built: bool) -> Shown {
    let src = dir.join("src");
    effect_game(&src, built);
    let code = GameCode::new().module::<effect_script::FxModule>("build/fx");
    let native = NativeCode::Linked(code.descriptions().unwrap());
    let packaged = package(&src, &dir.join("bundle"), native);
    let log = concordia_core::log::init(&concordia_core::log::LogConfig::from_env()).unwrap();
    let mut config = player_config_with(&packaged.dir, &dir.join("data"), code);
    config.log_ring = Some(std::sync::Arc::clone(log.ring()));
    let handle = Engine::new(config).unwrap().spawn();
    let session = handle.open_session().await.unwrap();
    let call = |method: &'static str, params: Value| {
        let handle = handle.clone();
        async move {
            let called = handle.call(session, method, params).await;
            called.unwrap_or_else(|e| panic!("{method}: {}", e.message))
        }
    };
    call("scene.open", json!({"path": "scenes/main.scene.ron"})).await;
    for _ in 0..4 {
        call("sim.step", json!({"ticks": 1})).await;
        frame(handle.clone(), session).await;
    }
    let logged = call("log.tail", json!({"level": "error"})).await;
    Shown {
        packaged,
        stats: call("render.stats", json!({})).await,
        errors: logged["records"].as_array().unwrap().clone(),
    }
}

/// The cook finds the constant description in the script's source, ships the material it names
/// and compiles its kernels; the packaged game simulates it.
#[tokio::test(flavor = "multi_thread")]
async fn a_constant_effect_in_a_script_is_cooked() {
    if !has_gpu() {
        return;
    }
    let dir = scratch();
    let shown = show(dir.path(), false).await;
    let effects = &shown.packaged.reach.script_effects;
    assert_eq!(effects.len(), 1, "{:?}", shown.packaged.reach.warnings);
    assert_eq!(effects[0].origin, "scripts/fx/src/lib.rs");
    let material = "0193c1d4-0000-7000-8000-000000000001".parse().unwrap();
    assert!(shown.packaged.reach.assets.assets.contains_key(&material));
    assert!(shown.errors.is_empty(), "{:?}", shown.errors);
    let vfx = &shown.stats["frame"]["vfx"];
    assert!(vfx["alive"].as_u64().unwrap() > 0, "{:#}", shown.stats);
}

/// An effect put together at run time has no kernels in the package: the player says so, naming
/// the effect, its emitter and the missing shader.
#[tokio::test(flavor = "multi_thread")]
async fn an_effect_built_at_run_time_is_an_error_that_names_it() {
    if !has_gpu() {
        return;
    }
    let dir = scratch();
    let shown = show(dir.path(), true).await;
    let said = serde_json::to_string(&shown.errors).unwrap();
    for part in [
        "transient:effect/",
        "sparks",
        "no precompiled shader for",
        "at run time",
    ] {
        assert!(said.contains(part), "{part:?} in {said}");
    }
}
