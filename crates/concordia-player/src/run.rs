//! The player's command line and run: the package beside the binary, or the one `--package` names,
//! played in a window. The stock binary and every game's own (which links native code) run this.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use concordia_core::log::{LogConfig, init};
use concordia_package::{ENGINE_VERSION, PlayerInfo};
use concordia_runtime::{GameLoop, PlayError, Playback, run_game};
use concordia_save::PlatformEnv;

use crate::{GameCode, Launch, PlayerError, SERVER_CERT, install_dir};

/// Plays a Concordia game.
#[derive(Debug, Parser)]
#[command(name = "concordia-player", version)]
struct Args {
    /// The folder holding the game's `package.ron` (default: beside this binary, or a macOS
    /// bundle's `Contents/Resources`).
    #[arg(long)]
    package: Option<PathBuf>,
    /// Join the dedicated server at this address, e.g. `203.0.113.5:7777`.
    #[arg(long, value_name = "ADDR")]
    connect: Option<String>,
    /// The certificate that server wrote (default: `server.cert.der` beside the package).
    #[arg(long, value_name = "FILE", requires = "connect")]
    server_cert: Option<PathBuf>,
    /// Close the window after this many milliseconds (smoke tests).
    #[arg(long)]
    exit_after_ms: Option<u64>,
    /// Print the linked native modules' descriptions as JSON and exit (the packager reads them).
    #[arg(long, hide = true)]
    describe_code: bool,
    /// Print this build's engine version and whether it serves the Engine API, as JSON, and exit
    /// (the packager checks them).
    #[arg(long, hide = true)]
    describe_build: bool,
    #[cfg(feature = "dev")]
    #[command(flatten)]
    dev: crate::dev::DevArgs,
}

/// Runs the player with `code` linked in; every player binary's `main` is this call.
pub fn run(code: GameCode) -> ExitCode {
    let args = Args::parse();
    let ran = if args.describe_build {
        describe_build()
    } else if args.describe_code {
        describe(&code)
    } else {
        play(&args, code)
    };
    match ran {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("concordia-player: {e}");
            ExitCode::FAILURE
        }
    }
}

fn describe(code: &GameCode) -> Result<(), PlayerError> {
    let json = serde_json::to_string(&code.descriptions()?)
        .map_err(|e| PlayerError::Code(e.to_string()))?;
    println!("{json}");
    Ok(())
}

fn describe_build() -> Result<(), PlayerError> {
    let info = PlayerInfo {
        engine_version: ENGINE_VERSION.to_owned(),
        engine_api: crate::ENGINE_API,
        renderer: concordia_runtime::RENDERS,
        optimized: !cfg!(debug_assertions),
    };
    let json = serde_json::to_string(&info).map_err(|e| PlayerError::Code(e.to_string()))?;
    println!("{json}");
    Ok(())
}

fn play(args: &Args, code: GameCode) -> Result<(), PlayerError> {
    let install = match &args.package {
        Some(dir) => dir.clone(),
        None => std::env::current_exe()
            .ok()
            .and_then(|exe| install_dir(&exe))
            .ok_or_else(|| {
                PlayerError::Play(PlayError::Failed("cannot find this binary's folder".into()))
            })?,
    };
    let mut launch = Launch::prepare_with(&install, &PlatformEnv::current(), code)?;
    if let Some(address) = &args.connect {
        let shipped = install.join(SERVER_CERT);
        let shipped = shipped.exists().then_some(shipped);
        launch.join(address, args.server_cert.as_deref().or(shipped.as_deref()))?;
    }
    let mut log = LogConfig::from_env();
    log.file = Some(launch.log_file());
    let log = init(&log)?;
    #[cfg(feature = "dev")]
    if args.dev.headless {
        let mut config = launch.engine_config(Playback::Headless)?;
        config.log_ring = Some(Arc::clone(log.ring()));
        return Ok(crate::dev::serve_headless(config, &args.dev)?);
    }
    let mut config = launch.engine_config(Playback::Windowed)?;
    config.log_ring = Some(Arc::clone(log.ring()));
    let mut game = GameLoop::play("concordia-player", launch.window(), launch.scene());
    game.exit_after = args.exit_after_ms.map(Duration::from_millis);
    #[cfg(feature = "dev")]
    {
        let port = args.dev.engine_api_port;
        game.on_start = Some(Box::new(move |handle| {
            crate::serve_engine_api(handle, port)
        }));
    }
    Ok(run_game(config, game)?)
}
