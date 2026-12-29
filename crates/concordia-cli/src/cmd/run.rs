//! `concordia run`: the project's window through `concordia-runtime`'s game loop (M19 19.1b),
//! with file watching and the OS clipboard on. `--edit` draws the edit world from the editor
//! camera instead; `--bench-latency` measures input-to-photon of the engine alone (no editor, no
//! webview) and implies `--edit`.

use std::path::PathBuf;
use std::time::Duration;

use concordia_app::Project;
use concordia_runtime::{GameLoop, LatencyBench, LoopMode, PlayError, run_game};

use super::api_failure;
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
}

pub(crate) fn run(args: &Args) -> Result<(), Failure> {
    // The window's engine follows edits to the project's files (re-imports and VFX reloads).
    let project = Project::load(&args.project)
        .map_err(|e| Failure::usage(e.to_string()))?
        .with_file_watching(true);
    // Sound plays on the default device here; everywhere else it mixes offline (ADR-0066).
    let config = project
        .engine_config_for(concordia_app::Playback::Windowed)
        .map_err(|e| Failure::usage(e.to_string()))?;
    let mode = mode(args)?;
    let scene = args.scene.clone().or(project.manifest.scene.main.clone());
    let mut window = project.manifest.window.clone();
    window.fullscreen |= args.fullscreen;
    let game = GameLoop {
        mode,
        exit_after: args.exit_after_ms.map(Duration::from_millis),
        clipboard: || Box::new(concordia_app::OsClipboard::default()),
        debug_layers: args.debug_layers.clone(),
        ..GameLoop::play("concordia run", window, scene)
    };
    run_game(config, game).map_err(|e| match e {
        PlayError::Api(e) => api_failure(&e),
        PlayError::Failed(message) => Failure::usage(message),
    })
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
