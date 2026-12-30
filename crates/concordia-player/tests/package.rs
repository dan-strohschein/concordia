//! Packaging for agents (M19 19.9): `package_build` and `package_report` over MCP, what the
//! report says, and which builds answer the Engine API, all with the real player.
//!
//! Lamplight needs its fixtures: `just wasm` and `just native-fixtures`.

mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
use common::TOWN;
use common::{compiler, lamplight, linked_code, scratch};
use concordia_mcp::{ConcordiaServer, Options};
use concordia_package::{NativeCode, PackageModule, PackageReport, PackageRequest, Packager};
use concordia_shaders::{CompileRequest, ShaderCompiler, ShaderError, ShaderModule};
use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, ClientConfig};
use rmcp::service::{RoleClient, RunningService};
use serde_json::{Value, json};

/// The stack's main scene.
const STACK: &str = "scenes/stack.scene.ron";

const PLAYER: &str = env!("CARGO_BIN_EXE_concordia-player");

/// A game with no native code in `dir`, version 1.2.3, so the stock player plays it.
fn stack(dir: &Path) -> std::path::PathBuf {
    let root = dir.join("game");
    concordia_tests::copy_example("m1-physics-stack", &root).unwrap();
    let path = root.join("concordia.toml");
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::write(path, text + "\n[package]\nversion = \"1.2.3\"\n").unwrap();
    root
}

/// The app's packager for `root`, with this build's player and the tests' shader cache.
fn packager(root: &Path, native: NativeCode) -> Packager {
    concordia_app::packager(root)
        .with_player(PLAYER)
        .with_native(native)
        .with_compiler(compiler())
}

/// A request into `out`, for a dev build exactly when this build's player is one.
fn request(out: &Path) -> PackageRequest {
    PackageRequest {
        out: out.to_path_buf(),
        dev: concordia_player::ENGINE_API,
        ..PackageRequest::default()
    }
}

/// An MCP client of `root`'s server, whose package module uses [`packager`].
async fn mcp(root: &Path) -> RunningService<RoleClient, ClientConfig> {
    let project = concordia_app::Project::load(root)
        .unwrap()
        .with_shader_compiler(compiler());
    let mut options = Options::new(root);
    options.modules = project.modules().unwrap();
    let module = options
        .modules
        .iter_mut()
        .find(|m| m.name() == "package")
        .expect("every project has the package module");
    *module = Arc::new(PackageModule::new(packager(root, NativeCode::default())));
    let server = ConcordiaServer::start(options).await.unwrap();
    let (server_io, client_io) = tokio::io::duplex(1 << 20);
    tokio::spawn(async move {
        if let Ok(running) = server.serve(server_io).await {
            let _ = running.waiting().await;
        }
    });
    ClientConfig::default().serve(client_io).await.unwrap()
}

/// Calls `tool`: its structured result, or its error text.
async fn call(
    client: &RunningService<RoleClient, ClientConfig>,
    tool: &str,
    arguments: Value,
) -> Result<Value, String> {
    let params = CallToolRequestParams::new(tool.to_owned())
        .with_arguments(arguments.as_object().unwrap().clone());
    let result = client.call_tool(params).await.unwrap();
    match result.is_error {
        Some(true) => Err(serde_json::to_string(&result.content).unwrap()),
        _ => Ok(result.structured_content.unwrap()),
    }
}

/// An agent packages the game with two tools: the build returns at once, a second one is refused
/// while it runs, and the report names a bundle and an archive that exist. A scene with unsaved
/// changes is a warning, and an output folder outside the project is refused.
#[tokio::test(flavor = "multi_thread")]
async fn package_build_over_mcp_writes_a_bundle_and_a_report() {
    let dir = scratch();
    let root = stack(dir.path());
    let client = mcp(&root).await;
    let none = call(&client, "package_report", json!({})).await.unwrap();
    assert_eq!(
        (&none["report"], &none["running"]),
        (&Value::Null, &Value::Null)
    );
    for out in ["../out", "/tmp/out", ".git/out"] {
        let refused = call(&client, "package_build", json!({"out": out})).await;
        assert!(refused.unwrap_err().contains("InvalidParams"), "{out}");
    }

    call(&client, "scene_open", json!({"path": STACK}))
        .await
        .unwrap();
    let edit = json!({"components": {"Name": "Unsaved"}, "actor": "agent:test"});
    call(&client, "entity_spawn", edit).await.unwrap();
    let build = json!({"out": "dist", "dev": concordia_player::ENGINE_API, "actor": "agent:test"});
    let started = call(&client, "package_build", build.clone()).await.unwrap();
    assert_eq!(started["report"], "dist/package-report.ron");
    let busy = call(&client, "package_build", build).await.unwrap_err();
    assert!(busy.contains("PackageFailed"), "{busy}");

    let deadline = Instant::now() + Duration::from_secs(600);
    let answer = loop {
        let answer = call(&client, "package_report", json!({})).await.unwrap();
        if answer["running"].is_null() {
            break answer;
        }
        assert_eq!(answer["running"]["out"], "dist");
        assert!(Instant::now() < deadline, "the build never ended");
        tokio::time::sleep(Duration::from_millis(200)).await;
    };
    let report: PackageReport = serde_json::from_value(answer["report"].clone()).unwrap();
    assert!(report.ok, "{answer}");
    assert!(report.version.starts_with("1.2.3"), "{}", report.version);
    let dist = root.join("dist");
    assert!(dist.join(report.bundle.as_deref().unwrap()).is_dir());
    assert!(dist.join(report.executable.as_deref().unwrap()).is_file());
    let archive = std::fs::metadata(dist.join(report.archive.as_deref().unwrap())).unwrap();
    assert_eq!(archive.len(), report.archive_bytes);
    assert!(
        report
            .warnings
            .iter()
            .any(|w| w.contains("unsaved changes")),
        "{:?}",
        report.warnings
    );
    assert_eq!(PackageReport::read(&dist).unwrap(), Some(report));
}

/// A compiler that fails every request for one shader file.
struct Without {
    inner: Arc<dyn ShaderCompiler>,
    file: &'static str,
}

impl ShaderCompiler for Without {
    fn compile(&self, request: &CompileRequest) -> Result<ShaderModule, ShaderError> {
        match request.path.ends_with(self.file) {
            true => Err(ShaderError::Io(format!("{} is broken", self.file))),
            false => self.inner.compile(request),
        }
    }

    fn version(&self) -> &str {
        self.inner.version()
    }
}

/// The report has a size for each kind of data, the warnings, the assets with no stated licence
/// and the native code; when shaders don't compile, the build stops and it lists every one.
#[test]
fn the_report_lists_size_by_kind_missing_variants_and_warnings() {
    let dir = scratch();
    let root = lamplight(&dir.path().join("src"));
    std::fs::remove_file(root.join("assets/LICENSE.md")).unwrap();
    let out = dir.path().join("out");
    let packager = packager(&root, linked_code());
    let report = packager.build(&request(&out)).unwrap();
    assert!(report.ok, "{:?}", report.error);
    let kinds: Vec<&str> = report.sizes.iter().map(|s| s.kind.as_str()).collect();
    for kind in [
        "shaders",
        "textures",
        "meshes",
        "materials",
        "audio",
        "code",
        "files",
    ] {
        assert!(kinds.contains(&kind), "{kind} in {kinds:?}");
    }
    let packed = report.sizes.iter().map(|s| s.packed_bytes);
    assert!(packed.clone().all(|b| b > 0) && packed.is_sorted_by(|a, b| a >= b));
    assert!(report.player_bytes > 0 && report.missing_variants.is_empty());
    assert_eq!(report.native_code, ["build/lamplight_fog"]);
    assert!(!report.unstated_licences.is_empty());
    assert!(
        report
            .warnings
            .iter()
            .any(|w| w.contains("state no licence")),
        "{:?}",
        report.warnings
    );

    let broken = packager.with_compiler(Arc::new(Without {
        inner: compiler(),
        file: "tonemap.slang",
    }));
    let out = dir.path().join("broken");
    let report = broken.build(&request(&out)).unwrap();
    assert!(!report.ok && report.archive.is_none());
    let missing = &report.missing_variants;
    assert!(missing.len() > 1, "every one, not the first: {missing:?}");
    for m in missing {
        assert!(m.variant.contains("tonemap.slang"), "{m:?}");
        assert!(m.reason.contains("is broken"), "{m:?}");
    }
    assert!(report.error.as_deref().unwrap().contains("don't compile"));
    assert_eq!(PackageReport::read(&out).unwrap(), Some(report));
}

/// A stock player never ships in the wrong kind of build: one that serves the Engine API is
/// refused for a normal package, one that doesn't for a dev one, before anything is cooked.
#[test]
fn a_player_only_ships_in_the_build_it_was_made_for() {
    let dir = scratch();
    let root = stack(&dir.path().join("src"));
    let wrong = PackageRequest {
        dev: !concordia_player::ENGINE_API,
        ..request(&dir.path().join("out"))
    };
    let report = packager(&root, NativeCode::default())
        .build(&wrong)
        .unwrap();
    assert!(!report.ok);
    let error = report.error.unwrap();
    assert!(error.contains("Engine API"), "{error}");
}

/// Listening TCP sockets of the process running `executable`, as `/proc/net/tcp` writes their
/// local address and port, with whether each is IPv4 loopback. `None`: it isn't running.
#[cfg(target_os = "linux")]
fn listening(executable: &Path) -> Option<Vec<(String, bool)>> {
    let process = std::fs::read_dir("/proc")
        .unwrap()
        .flatten()
        .find(|p| std::fs::read_link(p.path().join("exe")).is_ok_and(|exe| exe == executable))?;
    let mut sockets = std::collections::BTreeSet::new();
    for fd in std::fs::read_dir(process.path().join("fd")).ok()?.flatten() {
        if let Ok(link) = std::fs::read_link(fd.path()) {
            let link = link.to_string_lossy().into_owned();
            sockets.extend(
                link.strip_prefix("socket:[")
                    .and_then(|s| Some(s.strip_suffix(']')?.to_owned())),
            );
        }
    }
    let mut found = Vec::new();
    for table in ["tcp", "tcp6"] {
        let text = std::fs::read_to_string(process.path().join("net").join(table)).ok()?;
        for line in text.lines().skip(1) {
            let fields: Vec<&str> = line.split_whitespace().collect();
            // Local address, state (0A: listening) and inode.
            if fields[3] == "0A" && sockets.contains(fields[9]) {
                let loopback = table == "tcp" && fields[1].starts_with("0100007F:");
                found.push((fields[1].to_owned(), loopback));
            }
        }
    }
    Some(found)
}

/// Plays `executable` on `display` for a few seconds, calling its Engine API if it says it has
/// one: that API's URL (else empty), and every socket it was seen listening on.
#[cfg(target_os = "linux")]
fn play(mut display: std::process::Command, executable: &Path) -> (String, Vec<(String, bool)>) {
    let log = executable.with_extension("stderr");
    let mut child = display
        .arg(executable)
        .args(["--exit-after-ms", "8000"])
        .stderr(std::fs::File::create(&log).unwrap())
        .spawn()
        .unwrap();
    let mut seen: Vec<(String, bool)> = Vec::new();
    let mut url = String::new();
    while child.try_wait().unwrap().is_none() {
        for socket in listening(executable).unwrap_or_default() {
            if !seen.contains(&socket) {
                seen.push(socket);
            }
        }
        if url.is_empty() {
            let text = std::fs::read_to_string(&log).unwrap();
            if let Some(line) = text.lines().find(|l| l.contains("Engine API at ")) {
                url = line.split("Engine API at ").nth(1).unwrap().to_owned();
                call_engine_api(&url);
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let text = std::fs::read_to_string(&log).unwrap();
    assert!(text.contains("playing the main scene"), "{text}");
    (url, seen)
}

/// Calls the running game over `url`, and is refused without its token.
#[cfg(target_os = "linux")]
fn call_engine_api(url: &str) {
    use futures::{SinkExt as _, StreamExt as _};
    use tokio_tungstenite::{connect_async, tungstenite::Message};
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let bare = url.split("?token=").next().unwrap();
        assert!(connect_async(bare).await.is_err(), "no token, no access");
        let (mut socket, _) = connect_async(url).await.unwrap();
        let ask = json!({"jsonrpc": "2.0", "id": 1, "method": "scene.info", "params": {}});
        socket
            .send(Message::Text(ask.to_string().into()))
            .await
            .unwrap();
        let reply = socket.next().await.unwrap().unwrap().into_text().unwrap();
        assert!(reply.contains(TOWN), "{reply}");
    });
}

/// `--dev` gives a game that answers the Engine API on 127.0.0.1 only, and only with its token.
/// A normal build of the same game never listens on anything.
#[cfg(target_os = "linux")]
#[test]
fn dev_builds_answer_the_engine_api_on_localhost_only() {
    let dir = scratch();
    let Some(display) = common::on_a_virtual_display(&dir.path().join("home")) else {
        return;
    };
    // Its own player, built with the Engine API because the request says so.
    let root = lamplight(&dir.path().join("dev"));
    let out = dir.path().join("dev-out");
    let dev = PackageRequest {
        dev: true,
        ..request(&out)
    };
    let report = packager(&root, common::player_build()).build(&dev).unwrap();
    assert!(report.ok, "{:?}", report.error);
    assert!(report.dev && report.version.ends_with("+dev"));
    let (url, sockets) = play(display, &out.join(report.executable.unwrap()));
    assert!(url.starts_with("ws://127.0.0.1:"), "{url}");
    assert!(!sockets.is_empty(), "the API listens");
    assert!(sockets.iter().all(|(_, loopback)| *loopback), "{sockets:?}");

    if concordia_player::ENGINE_API {
        return; // This build's stock player serves the API, so it can't make a normal package.
    }
    let root = stack(&dir.path().join("normal"));
    let out = dir.path().join("normal-out");
    let packager = packager(&root, NativeCode::default());
    let report = packager.build(&request(&out)).unwrap();
    assert!(report.ok && !report.dev, "{:?}", report.error);
    let display = common::on_a_virtual_display(&dir.path().join("home")).unwrap();
    let (url, sockets) = play(display, &out.join(report.executable.unwrap()));
    assert_eq!((url.as_str(), sockets.len()), ("", 0), "{sockets:?}");
}
