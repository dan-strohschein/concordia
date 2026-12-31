//! The server's command line and run. Every server binary's `main` is [`run`].

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use clap::Parser;
use concordia_core::log::{LogConfig, init};
use concordia_package::{ENGINE_VERSION, PlayerInfo};
use concordia_player::{GameCode, Launch, SERVER_CERT, install_dir};
use concordia_runtime::{Playback, run_windowless};
use concordia_save::UserFolder;

use crate::{CONFIG_FILE, ServerConfig, ServerError};

/// The folder everything the server writes goes in, beside the package.
const DATA_DIR: &str = "server-data";
/// The log, in the data folder.
const LOG_FILE: &str = "logs/server.log";

/// Hosts a Concordia game for the players who join it, until Ctrl-C or SIGTERM.
#[derive(Debug, Parser)]
#[command(name = "concordia-server", version)]
struct Args {
    /// The folder holding the game's `package.ron` (default: beside this binary).
    #[arg(long)]
    package: Option<PathBuf>,
    /// The server's settings (default: `server.toml` beside the package, if there is one).
    #[arg(long)]
    config: Option<PathBuf>,
    /// Where the server keeps its log, certificate and saves (default: `server-data` beside the
    /// package). Two servers need two folders.
    #[arg(long)]
    data: Option<PathBuf>,
    /// The address to listen on, over the settings' `bind`.
    #[arg(long, value_name = "ADDR")]
    bind: Option<String>,
    /// Print the linked native modules' descriptions as JSON and exit (the packager reads them).
    #[arg(long, hide = true)]
    describe_code: bool,
    /// Print this build's engine version as JSON and exit (the packager checks it).
    #[arg(long, hide = true)]
    describe_build: bool,
}

/// Runs the server with `code` linked in.
pub fn run(code: GameCode) -> ExitCode {
    let args = Args::parse();
    let ran = if args.describe_build {
        print_json(&PlayerInfo {
            engine_version: ENGINE_VERSION.to_owned(),
            engine_api: false,
            renderer: concordia_runtime::RENDERS,
            optimized: !cfg!(debug_assertions),
        })
    } else if args.describe_code {
        code.descriptions()
            .map_err(ServerError::from)
            .and_then(|d| print_json(&d))
    } else {
        serve(&args, code)
    };
    match ran {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("concordia-server: {e}");
            ExitCode::FAILURE
        }
    }
}

fn print_json(value: &impl serde::Serialize) -> Result<(), ServerError> {
    let json = serde_json::to_string(value).map_err(|e| ServerError::System(e.to_string()))?;
    println!("{json}");
    Ok(())
}

fn serve(args: &Args, code: GameCode) -> Result<(), ServerError> {
    let install = args.package.clone().or_else(beside_this_binary);
    let install =
        install.ok_or_else(|| ServerError::System("cannot find this binary's folder".into()))?;
    let (path, config) = settings(args, &install)?;
    let data = args.data.clone().unwrap_or_else(|| install.join(DATA_DIR));
    let mut launch = Launch::prepare_in(&install, UserFolder::at(&data), code)?;
    let game = launch.project.manifest.net.clone();
    let game = game.ok_or_else(|| ServerError::Config {
        path: PathBuf::from("concordia.toml"),
        message: "this game has no [net] section, so nobody can join it".into(),
    })?;
    let mut net = config.over(&game);
    let cert = std::path::absolute(data.join(SERVER_CERT)).map_err(system)?;
    net.pin_file = cert.to_string_lossy().into_owned();
    net.check().map_err(|e| ServerError::Config {
        path,
        message: e.to_string(),
    })?;
    let mut log = LogConfig::from_env();
    log.file = Some(data.join(LOG_FILE));
    let log = init(&log)?;
    tracing::info!(target: "concordia::server", bind = %net.bind, max_players = net.max_players, cert = %cert.display(), "serving");
    launch.project.manifest.net = Some(net);
    let mut engine = launch.engine_config(Playback::Server)?;
    engine.log_ring = Some(Arc::clone(log.ring()));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(system)?;
    runtime.block_on(async {
        let stop = stopped().map_err(system)?;
        run_windowless(engine, launch.scene(), None, stop).await?;
        Ok(())
    })
}

fn system(error: std::io::Error) -> ServerError {
    ServerError::System(error.to_string())
}

fn beside_this_binary() -> Option<PathBuf> {
    install_dir(&std::env::current_exe().ok()?)
}

/// The settings and the file to name in errors about them; without a file, the game's own.
fn settings(args: &Args, install: &Path) -> Result<(PathBuf, ServerConfig), ServerError> {
    let default = install.join(CONFIG_FILE);
    let mut config = match &args.config {
        Some(path) => ServerConfig::read(path)?,
        None if default.exists() => ServerConfig::read(&default)?,
        None => ServerConfig::default(),
    };
    if args.bind.is_some() {
        config.bind.clone_from(&args.bind);
    }
    Ok((args.config.clone().unwrap_or(default), config))
}

/// Resolves on Ctrl-C, or on the SIGTERM a service manager stops servers with.
#[cfg(unix)]
fn stopped() -> std::io::Result<impl Future<Output = ()>> {
    use tokio::signal::unix::{SignalKind, signal};
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut terminate = signal(SignalKind::terminate())?;
    Ok(async move {
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = terminate.recv() => {}
        }
    })
}

/// Resolves on Ctrl-C.
#[cfg(not(unix))]
fn stopped() -> std::io::Result<impl Future<Output = ()>> {
    Ok(async {
        let _ = tokio::signal::ctrl_c().await;
    })
}
