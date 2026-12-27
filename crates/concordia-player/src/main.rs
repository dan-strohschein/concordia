//! `concordia-player`: plays the game installed at `--project` in a window (M19 19.1b).

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use concordia_core::log::{LogConfig, init};
use concordia_player::{Launch, PlayerError};
use concordia_runtime::{GameLoop, Playback, run_game};
use concordia_save::PlatformEnv;

/// Plays a Concordia game.
#[derive(Debug, Parser)]
#[command(name = "concordia-player", version)]
struct Args {
    /// The game's folder (for now a project folder; a cooked pack in a packaged build).
    #[arg(long, default_value = ".")]
    project: PathBuf,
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
    let launch = Launch::prepare(&args.project, &PlatformEnv::current())?;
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
