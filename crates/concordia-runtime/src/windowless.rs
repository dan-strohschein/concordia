//! Playing a project without a window, in real time (M22 22.3e): a development server, or a client
//! nobody looks at. The dedicated server (`concordia-server`) builds on it.

use std::any::Any;
use std::future::Future;
use std::time::Duration;

use concordia_api::{Engine, EngineConfig, EngineHandle};
use serde_json::json;

use crate::error::PlayError;

/// The longest the loop waits for the engine to stop after play ends.
pub(crate) const ENGINE_SHUTDOWN: Duration = Duration::from_secs(30);

/// Runs once the engine is up, before play; what it returns lives until play
/// ends (a player's dev Engine API server).
pub type OnStart = Box<dyn FnOnce(&EngineHandle) -> Result<Box<dyn Any>, PlayError>>;

/// Starts an engine from `config` and plays `scene` until `stop` resolves; the engine has stopped
/// when this returns. `on_start` runs before play, and what it returns lives as long as play.
pub async fn run_windowless(
    config: EngineConfig,
    scene: Option<String>,
    on_start: Option<OnStart>,
    stop: impl Future<Output = ()>,
) -> Result<(), PlayError> {
    let (handle, engine_thread) = Engine::new(config)?.spawn_with_thread();
    let played = play(&handle, scene, on_start, stop).await;
    drop(handle);
    if !concordia_api::join_engine(engine_thread, ENGINE_SHUTDOWN) {
        tracing::warn!(target: "concordia::runtime", "the engine did not stop within {ENGINE_SHUTDOWN:?}");
    }
    played
}

async fn play(
    handle: &EngineHandle,
    scene: Option<String>,
    on_start: Option<OnStart>,
    stop: impl Future<Output = ()>,
) -> Result<(), PlayError> {
    let session = handle.open_session().await?;
    if let Some(main) = scene {
        let open = json!({ "path": main });
        handle.call(session, "scene.open", open).await?;
    }
    let _started = on_start.map(|start| start(handle)).transpose()?;
    handle.call(session, "sim.play", json!({})).await?;
    stop.await;
    handle.call(session, "sim.stop", json!({})).await?;
    Ok(())
}
