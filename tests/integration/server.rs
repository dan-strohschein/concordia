//! The dedicated server (M22 22.4a): the `concordia-server` binary hosting the packaged co-op sample,
//! and packaged clients joining it over real connections.

use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};
use std::sync::Arc;
use std::time::{Duration, Instant};

use concordia_net_engine::SimulateSection;
#[cfg(target_os = "linux")]
use concordia_package::{BundleOptions, bundle_project, open_package};
use concordia_package::{
    Layout, NativeCode, PackageOptions, Program, StockPlayer, package_project,
};
use concordia_player::{GameCode, Launch, SERVER_CERT};
use concordia_runtime::Playback;
use concordia_save::UserFolder;
use concordia_tests::bins::{concordia_player_bin, concordia_server_bin};

use crate::coop::{Side, copy_sample};
use crate::test_room::{at, flat};

/// A connection left as it is.
const NEAR: SimulateSection = SimulateSection {
    latency_ms: 0,
    jitter_ms: 0,
    loss: 0.0,
};
const TICK: Duration = Duration::from_micros(16_667);
/// The longest anything here may take.
const PATIENCE: Duration = Duration::from_secs(60);

/// The co-op sample packaged for this machine; returns the folder holding its `package.ron`.
pub(crate) fn package_sample(dir: &Path) -> PathBuf {
    let (src, bundle) = (dir.join("src"), dir.join("bundle"));
    copy_sample(&src);
    let project = concordia_app::Project::load(&src).unwrap();
    let mut db = project.asset_db().unwrap().unwrap();
    let options = package_options(Program::Player, StockPlayer::Given(concordia_player_bin()));
    package_project(&src, &mut db, &bundle, &options).unwrap();
    find(&bundle, "package.ron").expect("a package in the bundle")
}

fn package_options(program: Program, player: StockPlayer) -> PackageOptions {
    PackageOptions {
        program,
        player,
        native: NativeCode::default(),
        backend: None,
        version: "1.0.0".into(),
        layout: Layout::Packed,
        compiler: Some(Arc::new(concordia_testkit::shaders::shader_compiler())),
    }
}

/// The folder under `dir` holding the file `name`.
fn find(dir: &Path, name: &str) -> Option<PathBuf> {
    if dir.join(name).is_file() {
        return Some(dir.to_owned());
    }
    let entries = std::fs::read_dir(dir).ok()?.flatten();
    entries
        .filter(|e| e.path().is_dir())
        .find_map(|e| find(&e.path(), name))
}

/// A UDP port nothing listens on.
fn free_port() -> u16 {
    let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
    socket.local_addr().unwrap().port()
}

/// A running server binary, killed when dropped.
pub(crate) struct Server {
    process: Child,
    data: PathBuf,
    address: String,
}

impl Server {
    /// Runs `command`, a server that writes to `data`; returns once it listens.
    fn start(command: &mut Command, data: PathBuf) -> Self {
        let address = format!("127.0.0.1:{}", free_port());
        let process = command.args(["--bind", &address]).spawn().unwrap();
        let mut server = Self {
            process,
            data,
            address,
        };
        let since = Instant::now();
        while !server.data.join(SERVER_CERT).is_file() {
            let ended = server.process.try_wait().unwrap();
            assert!(ended.is_none(), "the server ended: {ended:?}");
            assert!(since.elapsed() < PATIENCE, "the server never listened");
            std::thread::sleep(TICK);
        }
        server
    }

    pub(crate) fn log(&self) -> String {
        std::fs::read_to_string(self.data.join("logs/server.log")).unwrap()
    }

    /// Asks it to end the way a service manager does.
    #[cfg(unix)]
    pub(crate) fn stop(&mut self) -> ExitStatus {
        let id = self.process.id().to_string();
        assert!(Command::new("kill").arg(&id).status().unwrap().success());
        let since = Instant::now();
        loop {
            if let Some(status) = self.process.try_wait().unwrap() {
                return status;
            }
            assert!(since.elapsed() < PATIENCE, "the server ignored SIGTERM");
            std::thread::sleep(TICK);
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// The server binary on the package `install`, writing to `data`.
pub(crate) fn server_on(install: &Path, data: PathBuf) -> Server {
    let mut command = Command::new(concordia_server_bin());
    command.arg("--package").arg(install);
    Server::start(command.arg("--data").arg(&data), data)
}

/// A packaged client of `server`, playing.
pub(crate) fn client(
    install: &Path,
    server: &Server,
    dir: PathBuf,
    ids: u64,
    simulate: SimulateSection,
) -> Side {
    let mut launch = Launch::prepare_in(install, UserFolder::at(dir), GameCode::new()).unwrap();
    let cert = server.data.join(SERVER_CERT);
    launch.join(&server.address, Some(&cert)).unwrap();
    launch.project.manifest.net.as_mut().unwrap().simulate = simulate;
    Side::of(launch.engine_config(Playback::Headless).unwrap(), ids)
}

/// Runs every client for `ticks`, in real time as the server does.
pub(crate) fn step(clients: &mut [&mut Side], ticks: u32) {
    for _ in 0..ticks {
        let since = Instant::now();
        clients.iter_mut().for_each(|c| c.step());
        std::thread::sleep(TICK.saturating_sub(since.elapsed()));
    }
}

/// Plays `client` until its character shows.
fn join(client: &mut Side, server: &Server) {
    let since = Instant::now();
    loop {
        step(&mut [&mut *client], 1);
        if client.character(0).is_some() {
            return;
        }
        assert!(since.elapsed() < PATIENCE, "never joined: {}", server.log());
    }
}

/// The server's process has none of the machine's graphics or sound loaded.
#[cfg(target_os = "linux")]
fn assert_headless(server: &Server) {
    let maps = std::fs::read_to_string(format!("/proc/{}/maps", server.process.id())).unwrap();
    for library in ["libvulkan", "libasound", "libwayland", "libX11", "libslang"] {
        assert!(!maps.contains(library), "the server loaded {library}");
    }
}

#[cfg(unix)]
#[test]
fn server_runs_headless_on_linux_ci() {
    let scratch = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let dir = scratch.path();
    let install = package_sample(dir);
    // The game admits four; this server one.
    std::fs::write(install.join("server.toml"), "max_players = 1\n").unwrap();
    let mut server = server_on(&install, dir.join("server"));
    #[cfg(target_os = "linux")]
    assert_headless(&server);

    let mut first = client(&install, &server, dir.join("first"), 100, NEAR);
    join(&mut first, &server);
    let start = at(&first.character(0).unwrap().1);
    first.hold(&["D"]);
    step(&mut [&mut first], 60);
    first.hold(&[]);
    let mut second = client(&install, &server, dir.join("second"), 200, NEAR);
    step(&mut [&mut first, &mut second], 90);
    // Three quarters of a second after the last key, what shows is what the server has.
    let end = at(&first.character(0).unwrap().1);
    assert!(flat(start, end) > 0.5, "walked from {start:?} to {end:?}");
    assert_eq!(first.errors(), serde_json::json!([]));
    assert!(second.character(1).is_none(), "the server is full");

    assert!(server.stop().success());
    let log = server.log();
    assert!(
        log.contains("serving") && log.contains("join refused"),
        "{log}"
    );
    assert!(!log.contains("differs"), "the client disagreed: {log}");
    assert!(!log.contains("ERROR"), "{log}");
}

/// `concordia package --server`'s archive, unpacked where there is no engine, project or settings,
/// hosts the game for a packaged player.
#[cfg(target_os = "linux")]
#[test]
fn a_packaged_server_runs_from_a_clean_folder() {
    let scratch = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let dir = scratch.path();
    let game = package_sample(dir);
    let src = dir.join("src");
    let project = concordia_app::Project::load(&src).unwrap();
    let mut db = project.asset_db().unwrap().unwrap();
    // Checked, as the real command checks it: this engine's, and without a renderer.
    let stock = StockPlayer::Checked {
        path: Some(concordia_server_bin()),
        dev: false,
    };
    let options = BundleOptions {
        package: package_options(Program::Server, stock),
        icon: None,
        identifier: None,
    };
    let bundle = bundle_project(&src, &mut db, &dir.join("dist"), &options).unwrap();
    assert_eq!(bundle.packaged.shaders, 0);

    let clean = dir.join("clean");
    std::fs::create_dir(&clean).unwrap();
    let unpacked = Command::new("tar")
        .args(["-xzf".as_ref(), bundle.archive.as_os_str()])
        .current_dir(&clean)
        .status();
    assert!(unpacked.unwrap().success());
    let home = clean.join(bundle.root.file_name().unwrap());
    let (manifest, _) = open_package(&home).unwrap();
    assert_eq!(manifest.backend, "none");
    // The player says what it is, rather than drawing nothing.
    let opened = Launch::prepare_in(&home, UserFolder::at(dir.join("wrong")), GameCode::new());
    let why = opened.unwrap_err().to_string();
    assert!(why.contains("dedicated server's package"), "{why}");
    let notices = std::fs::read_to_string(home.join("THIRD-PARTY-NOTICES.txt")).unwrap();
    assert!(notices.contains("quinn"), "the network library is credited");
    assert!(home.join("server.toml").is_file());

    let executable = home.join(bundle.executable.file_name().unwrap());
    let mut command = Command::new(executable);
    command.env_clear().current_dir("/");
    let mut server = Server::start(&mut command, home.join("server-data"));
    assert_headless(&server);
    let mut player = client(&game, &server, dir.join("player"), 100, NEAR);
    join(&mut player, &server);
    assert_eq!(player.errors(), serde_json::json!([]));
    assert!(server.stop().success());
    assert!(!server.log().contains("ERROR"), "{}", server.log());
}
