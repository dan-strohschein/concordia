//! `concordia run`: the project's window through `concordia-runtime`'s game loop (M19 19.1b),
//! with file watching and the OS clipboard on. `--edit` draws the edit world from the editor
//! camera instead; `--bench-latency` measures input-to-photon of the engine alone (no editor, no
//! webview) and implies `--edit`. `--server` and `--connect` run one side of a network session
//! (M22 22.3e).

use std::path::PathBuf;
use std::time::Duration;

use concordia_app::Project;
use concordia_core::log::{LogConfig, init};
use concordia_runtime::{GameLoop, LatencyBench, LoopMode, PlayError, run_game, run_windowless};

use super::headless::shutdown_signal;
use super::net::NetArgs;
use super::stdio_api::StdioApi;
use super::{api_failure, block_on};
use crate::Failure;

/// `concordia run` arguments: plays the main scene in a window (window input reaches the play
/// world; it is drawn from the highest-priority camera).
#[derive(Debug, clap::Args)]
pub(crate) struct Args {
    /// Project root.
    #[arg(long, default_value = ".")]
    project: PathBuf,
    /// Close the window after this many milliseconds (smoke tests).
    #[arg(long)]
    exit_after_ms: Option<u64>,
    /// Measure input-to-photon latency of the engine's own window and write the frames here.
    #[arg(long)]
    bench_latency: Option<PathBuf>,
    /// Camera moves the latency bench makes (one per display refresh).
    #[arg(long, default_value_t = 240, requires = "bench_latency")]
    bench_frames: u32,
    /// The display refresh rate the bench paces its input to.
    #[arg(long, default_value_t = 120.0, requires = "bench_latency")]
    bench_hz: f64,
    /// Open borderless fullscreen (overrides the manifest).
    #[arg(long)]
    fullscreen: bool,
    /// Show the edit world from the editor camera instead of playing.
    #[arg(long)]
    edit: bool,
    /// Play this scene instead of the project's main one.
    #[arg(long, value_name = "PATH")]
    scene: Option<String>,
    /// Draw these debug layers over the game, for example `ai_senses,nav_paths` (F3 hides them).
    #[arg(long, value_name = "LAYERS", value_delimiter = ',')]
    debug_layers: Vec<String>,
    /// The window's title (default: the manifest's), to tell several apart.
    #[arg(long)]
    title: Option<String>,
    #[command(flatten)]
    net: NetArgs,
}

pub(crate) fn run(args: &Args) -> Result<(), Failure> {
    // The window's engine follows edits to the project's files (re-imports and VFX reloads);
    // several processes on one project would each import them, so a session's don't.
    let project = Project::load(&args.project)
        .map_err(|e| Failure::usage(e.to_string()))?
        .with_file_watching(!args.net.is_session());
    // What happens to the connection is only in the log.
    let _log = match args.net.is_session() {
        true => Some(init(&LogConfig::from_env()).map_err(|e| Failure::usage(e.to_string()))?),
        false => None,
    };
    let (project, _scratch) = args.net.apply(project, &args.project)?;
    if args.net.windowless() {
        return play_windowless(args, &project);
    }
    // Sound plays on the default device here; everywhere else it mixes offline (ADR-0066).
    let config = project
        .engine_config_for(concordia_app::Playback::Windowed)
        .map_err(|e| Failure::usage(e.to_string()))?;
    let mode = mode(args)?;
    let scene = args.scene.clone().or(project.manifest.scene.main.clone());
    let mut window = project.manifest.window.clone();
    window.fullscreen |= args.fullscreen;
    if let Some(title) = &args.title {
        window.title.clone_from(title);
    }
    let api = args.net.serves_stdio().then(StdioApi::default);
    let game = GameLoop {
        mode,
        on_start: api.as_ref().map(StdioApi::on_start),
        stop: api.map(|api| api.closed()),
        exit_after: args.exit_after_ms.map(Duration::from_millis),
        clipboard: || Box::new(concordia_app::OsClipboard::default()),
        debug_layers: args.debug_layers.clone(),
        ..GameLoop::play("concordia run", window, scene)
    };
    run_game(config, game).map_err(play_failure)
}

/// Plays without a window until Ctrl-C (or `--exit-after-ms`).
fn play_windowless(args: &Args, project: &Project) -> Result<(), Failure> {
    let config = project
        .engine_config()
        .map_err(|e| Failure::usage(e.to_string()))?;
    let scene = args.scene.clone().or(project.manifest.scene.main.clone());
    let exit_after = args.exit_after_ms.map(Duration::from_millis);
    let api = args.net.serves_stdio().then(StdioApi::default);
    block_on(async move {
        let on_start = api.as_ref().map(StdioApi::on_start);
        let stop = async {
            tokio::select! {
                () = stopped(exit_after) => {}
                () = StdioApi::closed_of(api.as_ref()) => {}
            }
        };
        run_windowless(config, scene, on_start, stop)
            .await
            .map_err(play_failure)
    })
}

/// Resolves on Ctrl-C or SIGTERM, or once `exit_after` has passed.
async fn stopped(exit_after: Option<Duration>) {
    let asked = async {
        if let Err(e) = shutdown_signal().await {
            eprintln!("concordia run: can't listen for Ctrl-C: {}", e.message);
        }
    };
    match exit_after {
        Some(limit) => {
            let _ = tokio::time::timeout(limit, asked).await;
        }
        None => asked.await,
    }
}

fn play_failure(error: PlayError) -> Failure {
    match error {
        PlayError::Api(e) => api_failure(&e),
        PlayError::Failed(message) => Failure::usage(message),
    }
}

/// Play, edit or the latency bench, from the flags.
fn mode(args: &Args) -> Result<LoopMode, Failure> {
    let Some(out) = args.bench_latency.clone() else {
        return Ok(match args.edit {
            true => LoopMode::Edit,
            false => LoopMode::Play,
        });
    };
    LatencyBench::new(out, args.bench_frames, args.bench_hz)
        .map(LoopMode::Bench)
        .map_err(|_| Failure::usage("--bench-hz must be 1..=1000 and --bench-frames > 0"))
}
