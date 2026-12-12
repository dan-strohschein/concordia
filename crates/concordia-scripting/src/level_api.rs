//! `level.open` (M21 21.35, ADR-0450): travels the running play world to another scene, as a
//! script's `open_level` does (Unreal's `OpenLevel`; Godot's `change_scene_to_file`).

use concordia_api::{ApiError, ApiErrorKind, CallCtx, Engine, Method};
use concordia_command::Actor;
use concordia_reflect::Reflect;
use concordia_script::protocol::level;
use serde::{Deserialize, Serialize};

/// Travel the running play world to another scene now (or reload the current one): the play
/// world is torn down and the scene starts in its place, keeping game-instance subsystems and the
/// tick count. Recorded in replays. Never changes the open scene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct LevelOpen;

/// `level.open` params.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct LevelOpenParams {
    /// Project-relative `.scene.ron` path, e.g. `scenes/level2.scene.ron` (default: the current
    /// level, a reload).
    pub scene: Option<String>,
    /// Travel URL options the new level's scripts read, e.g. `?difficulty=hard?coop`.
    pub options: Option<String>,
    /// Who is asking (attribution in the log only).
    pub actor: Option<Actor>,
}

/// `level.open` result: the level now playing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct LevelOpenResult {
    /// The scene it was loaded from.
    pub scene: String,
    /// Its travel options.
    pub options: String,
    /// Travels this play session has made.
    pub travels: u32,
    /// The tick it was entered on.
    pub tick: u64,
}

impl Method for LevelOpen {
    const NAME: &'static str = "level.open";
    const MUTATES: bool = false;
    type Params = LevelOpenParams;
    type Result = LevelOpenResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: LevelOpenParams,
    ) -> Result<LevelOpenResult, ApiError> {
        let scene = p.scene.unwrap_or_default();
        let options = p.options.unwrap_or_default();
        level::check_scene(&scene).map_err(|e| invalid(e, "/scene"))?;
        level::check_options(&options).map_err(|e| invalid(e, "/options"))?;
        engine.open_level(&scene, &options)?;
        let now = engine.level()?;
        let actor = ctx
            .actor
            .as_ref()
            .or(p.actor.as_ref())
            .map_or_else(|| "none".into(), Actor::to_string);
        tracing::info!(target: "concordia::level", actor, scene = %now.scene, tick = now.entered_tick, "level opened");
        Ok(LevelOpenResult {
            scene: now.scene.clone(),
            options: now.options.clone(),
            travels: now.travels,
            tick: now.entered_tick,
        })
    }
}

fn invalid(message: String, at: &str) -> ApiError {
    ApiError::new(ApiErrorKind::InvalidParams, message).at(at)
}
