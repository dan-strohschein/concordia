//! Applied user settings (M21 21.33; Unreal's `UGameUserSettings::ApplySettings`): after each
//! simulation advance and at each poll (so `settings.set` applies while paused, M19 19.6), the
//! play world's [`AppliedSettings`] (seeded from the saved settings by `[saves]`, changed by
//! scripts' apply commands and `settings.set`) reach the renderer, here, the composition root
//! that sees both: the quality, the resolution scale and the frame-rate limit. A stopped session
//! puts the defaults back. Window mode, resolution, vsync and volume are not applied yet.

use concordia_api::{EngineModule, WorldSel};
use concordia_script_protocol::save::{AppliedSettings, UserSettings};
use concordia_terra::World;

/// Follows the play world's applied settings into the renderer.
#[derive(Debug, Clone, Copy, Default)]
pub struct AppliedSettingsModule;

/// The settings generation last applied (engine state).
#[derive(Debug, Default)]
struct Followed(Option<u64>);

impl EngineModule for AppliedSettingsModule {
    fn name(&self) -> &'static str {
        "settings"
    }

    fn engine_state(&self) -> Option<Box<dyn std::any::Any + Send>> {
        Some(Box::new(Followed::default()))
    }

    fn after_sim(&self, engine: &mut concordia_api::Engine) {
        follow(engine);
    }

    /// Settings applied between ticks (the Engine API's `settings.set`, M19 19.6) take effect
    /// before the next request, even while paused.
    fn poll(&self, engine: &mut concordia_api::Engine) {
        follow(engine);
    }

    fn stop_play(&self, engine: &mut concordia_api::Engine, _: &mut World) {
        if engine.state::<Followed>().and_then(|f| f.0).is_some() {
            apply(engine, &UserSettings::default());
            engine.insert_state(Followed(None));
        }
    }
}

/// Applies the play world's settings when their generation moved since the last application.
fn follow(engine: &mut concordia_api::Engine) {
    let followed = engine.state::<Followed>().and_then(|f| f.0);
    let applied = engine
        .world(WorldSel::play)
        .ok()
        .and_then(|w| w.resource::<AppliedSettings>())
        .filter(|a| Some(a.generation) != followed)
        .cloned();
    if let Some(applied) = applied {
        apply(engine, &applied.settings);
        engine.insert_state(Followed(Some(applied.generation)));
    }
}

/// Puts `settings` into the renderer (when the project renders).
fn apply(engine: &mut concordia_api::Engine, settings: &UserSettings) {
    if concordia_render::display_settings(engine).is_none() {
        return;
    }
    let results = [
        concordia_render::set_quality(engine, settings.quality),
        concordia_render::set_resolution_scale(engine, settings.resolution_scale),
        concordia_render::set_frame_rate_limit(engine, settings.frame_rate_limit),
    ];
    for e in results.into_iter().filter_map(Result::err) {
        tracing::warn!(target: "concordia::settings", error = %e.message, "setting not applied");
    }
    tracing::info!(target: "concordia::settings", quality = settings.quality, resolution_scale = settings.resolution_scale, frame_rate_limit = settings.frame_rate_limit, "user settings applied");
}
