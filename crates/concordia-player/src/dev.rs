//! The Engine API of a `dev` build (ADR-0400 D8): JSON-RPC over WebSocket on localhost only,
//! with a startup token, so agents and tests can drive the real build.

use std::any::Any;

use concordia_api::transport::stdio;
use concordia_api::transport::ws::{WsConfig, serve};
use concordia_api::{Engine, EngineConfig, EngineHandle};
use concordia_runtime::PlayError;

/// The `dev` build's own arguments.
#[derive(Debug, clap::Args)]
pub(crate) struct DevArgs {
    /// Serve the Engine API on this localhost port (0 picks a free one; `dev` builds only).
    #[arg(long, default_value_t = 0)]
    pub(crate) engine_api_port: u16,
    /// Run without a window, serving the Engine API on stdin and stdout until stdin closes.
    #[arg(long)]
    pub(crate) headless: bool,
    /// With `--headless`: seed reproducible ids, as `concordia headless` does.
    #[arg(long, requires = "headless")]
    pub(crate) deterministic_ids: Option<u64>,
}

/// Runs the game's engine without a window, serving JSON-RPC lines on stdin and stdout.
pub(crate) fn serve_headless(mut config: EngineConfig, args: &DevArgs) -> Result<(), PlayError> {
    config.deterministic_ids = args.deterministic_ids;
    let failed = |e: std::io::Error| PlayError::Failed(format!("the headless Engine API: {e}"));
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .map_err(failed)?;
    let handle = Engine::new(config)?.spawn();
    runtime
        .block_on(stdio::serve(
            &handle,
            tokio::io::stdin(),
            tokio::io::stdout(),
        ))
        .map_err(failed)
}

/// Serves `handle` on `127.0.0.1:port` (0 picks a free port) from its own threads; the server
/// stops when the returned guard drops. Prints the address and token to stderr.
pub fn serve_engine_api(handle: &EngineHandle, port: u16) -> Result<Box<dyn Any>, PlayError> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .map_err(|e| PlayError::Failed(format!("cannot start the Engine API's runtime: {e}")))?;
    let server = runtime.block_on(serve(handle.clone(), WsConfig::localhost(port)))?;
    eprintln!(
        "concordia-player: Engine API at {}?token={}",
        server.url(),
        server.token
    );
    // The server drops (and stops) before its runtime does.
    Ok(Box::new((server, runtime)))
}
