//! `render.set_fog` (M9 9.8a2): how the engine's renderer draws the world's `Fog`, for the session
//! (not a world mutation; `[render.fog]` is the project's default).

use concordia_api::{ApiError, ApiErrorKind, Audience, CallCtx, Engine, Method};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::FogSettings;

/// Turn the froxel fog volume on or off, or change its grid (froxels across, down, deep) or its
/// reach in metres. The fog itself is the scene's `Fog` component; `render.stats` `passes` shows
/// `fog.inject` and `fog.integrate` when it runs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RenderSetFog;

/// `render.set_fog` params (omitted fields keep their current values).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct RenderSetFogParams {
    /// Draw the world's fog.
    #[serde(default)]
    pub enabled: Option<bool>,
    /// Froxels across, down and deep (1..=256; depth 2..=256).
    #[serde(default)]
    pub grid: Option<[u32; 3]>,
    /// The volume's reach in metres, 0.1..=100000.
    #[serde(default)]
    pub max_distance: Option<f32>,
}

/// `render.set_fog` result: what the volume now runs with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RenderSetFogResult {
    /// Whether fog is drawn.
    pub enabled: bool,
    /// Froxels across, down and deep.
    pub grid: [u32; 3],
    /// The reach in metres.
    pub max_distance: f32,
}

impl Method for RenderSetFog {
    const NAME: &'static str = "render.set_fog";
    const MUTATES: bool = false;
    const AUDIENCE: Audience = Audience::agent;
    type Params = RenderSetFogParams;
    type Result = RenderSetFogResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: RenderSetFogParams,
    ) -> Result<RenderSetFogResult, ApiError> {
        let current = crate::module::fog(engine)?;
        let settings = FogSettings {
            enabled: p.enabled.unwrap_or(current.enabled),
            grid: p.grid.unwrap_or(current.grid),
            max_distance: p.max_distance.unwrap_or(current.max_distance),
        };
        settings
            .validate()
            .map_err(|e| ApiError::new(ApiErrorKind::InvalidParams, e.to_string()))?;
        crate::module::set_fog(engine, settings)?;
        Ok(RenderSetFogResult {
            enabled: settings.enabled,
            grid: settings.grid,
            max_distance: settings.max_distance,
        })
    }
}
