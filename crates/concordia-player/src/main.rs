//! `concordia-player`: plays a packaged game in a window (M19): the package beside the binary,
//! or the one `--package` names.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use concordia_core::log::{LogConfig, init};
use concordia_player::{Launch, PlayerError, install_dir};
use concordia_runtime::{GameLoop, PlayError, Playback, run_game};
use concordia_save::PlatformEnv;

/// Plays a Concordia game.
#[derive(Debug, Parser)]
#[command(name = "concordia-player", version)]
struct Args {
    /// The folder holding the game's `package.ron` (default: beside this binary, or a macOS
    /// bundle's `Contents/Resources`).
    #[arg(long)]
    package: Option<PathBuf>,
    /// Close the window after this many milliseconds (smoke tests).
    #[arg(long)]
    exit_after_ms: Option<u64>,
    /// Serve the Engine API on this localhost port (0 picks a free one; `dev` builds only).
    #[cfg(feature = "dev")]
    #[arg(long, default_value_t = 0)]
    engine_api_port: u16,
}

fn main() -> ExitCode {
    match play(&Args::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("concordia-player: {e}");
            ExitCode::FAILURE
        }
    }
}

fn play(args: &Args) -> Result<(), PlayerError> {
    let install = match &args.package {
        Some(dir) => dir.clone(),
        None => std::env::current_exe()
            .ok()
            .and_then(|exe| install_dir(&exe))
            .ok_or_else(|| {
                PlayerError::Play(PlayError::Failed("cannot find this binary's folder".into()))
            })?,
    };
    let launch = Launch::prepare(&install, &PlatformEnv::current())?;
    let mut log = LogConfig::from_env();
    log.file = Some(launch.log_file());
    let log = init(&log)?;
    let mut config = launch.engine_config(Playback::Windowed)?;
    config.log_ring = Some(Arc::clone(log.ring()));
    let mut game = GameLoop::play("concordia-player", launch.window(), launch.scene());
    game.exit_after = args.exit_after_ms.map(Duration::from_millis);
    #[cfg(feature = "dev")]
    {
        let port = args.engine_api_port;
        game.on_start = Some(Box::new(move |handle| {
            concordia_player::serve_engine_api(handle, port)
        }));
    }
    Ok(run_game(config, game)?)
}
