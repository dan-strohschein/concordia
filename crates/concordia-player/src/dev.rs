//! The Engine API of a `dev` build (ADR-0400 D8): JSON-RPC over WebSocket on localhost only,
//! with a startup token, so agents and tests can drive the real build.

use std::any::Any;

use concordia_api::EngineHandle;
use concordia_api::transport::ws::{WsConfig, serve};
use concordia_runtime::PlayError;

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
