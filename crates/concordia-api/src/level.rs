//! Level travel and streaming (M21 21.35, ADR-0450), Unreal's model: a hard travel
//! (`OpenLevel`) tears the play world down and starts the target scene in its place, carrying
//! what outlives a level (`EngineModule::carry_level`); streaming (`LoadStreamLevel`,
//! `UnloadStreamLevel`) adds a scene's entities to the play world and removes them again.
//! Changes a script asks for apply between ticks, before the next one, so replays and every
//! thread count see them at the same tick. A travel through the Engine API is logged as an
//! external input, so a replay makes it again at its tick.

use concordia_core::external::ExternalInputs;
use concordia_terra::{Level, SimClock, StreamRequest, StreamedScene, TravelRequest, World};
use serde_json::json;

use crate::engine::{Engine, Play};
use crate::error::{ApiError, ApiErrorKind};
use crate::events::Topic;
use crate::methods::scene::{read_scene_file, scene_world};
use crate::methods::sim::start_play_world;

/// The external-input source an Engine API travel is logged under.
pub const TRAVEL_SOURCE: &str = "level.open";

impl Engine {
    /// Travels the play world to `scene` now, between ticks (Unreal's `OpenLevel`; an empty
    /// `scene` reloads the current level), with travel URL `options`. Logged as an external
    /// input, so a replay travels again at this tick. `NotPlaying` without a play world; the
    /// scene is checked as `scene.open` checks it, the options are the caller's to check.
    pub fn open_level(&mut self, scene: &str, options: &str) -> Result<(), ApiError> {
        let request = TravelRequest {
            scene: scene.to_owned(),
            options: options.to_owned(),
        };
        let payload = json!({"scene": scene, "options": options}).to_string();
        self.travel(request)?;
        let world = self.play_world()?;
        let tick = tick_of(world);
        log_external(world, tick, &payload);
        Ok(())
    }

    /// The play world's level (`NotPlaying` without a play world).
    pub fn level(&self) -> Result<&Level, ApiError> {
        self.play
            .as_ref()
            .ok_or_else(|| ApiError::from_kind(ApiErrorKind::NotPlaying))?
            .world
            .resource::<Level>()
            .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "the play world has no level"))
    }

    /// Makes the level changes due before the next tick: a travel a replay recorded for it, a
    /// travel a script asked for, then streaming requests. A failed change is logged and dropped.
    pub(crate) fn apply_level_changes(&mut self) {
        if let Some(request) = self.recorded_travel() {
            self.travel_logged(request, true);
        }
        let Some(level) = self
            .play
            .as_mut()
            .and_then(|p| p.world.resource_mut::<Level>())
            .filter(|l| l.has_pending())
        else {
            return;
        };
        let travel = level.travel.take();
        let streams = std::mem::take(&mut level.stream);
        if let Some(request) = travel {
            self.travel_logged(request, false);
            return;
        }
        for request in streams {
            if let Err(e) = self.stream(request.clone()) {
                tracing::error!(target: "concordia::level", error = %e.message, ?request, "level streaming failed");
            }
        }
    }

    /// A travel, its failure logged; `replayed` ones are logged as external inputs again.
    fn travel_logged(&mut self, request: TravelRequest, replayed: bool) {
        let payload = json!({"scene": request.scene, "options": request.options}).to_string();
        let scene = request.scene.clone();
        match self.travel(request) {
            Ok(()) if replayed => {
                if let Ok(world) = self.play_world() {
                    let tick = tick_of(world);
                    log_external(world, tick, &payload);
                }
            }
            Ok(()) => {}
            Err(e) => {
                tracing::error!(target: "concordia::level", error = %e.message, scene, "level travel failed");
            }
        }
    }

    /// The API travel a replay recorded for the coming tick and hasn't made yet.
    fn recorded_travel(&self) -> Option<TravelRequest> {
        let world = &self.play.as_ref()?.world;
        let tick = tick_of(world);
        let inputs = world.resource::<ExternalInputs>()?;
        let made = inputs
            .applied
            .iter()
            .any(|r| r.tick == tick && r.source == TRAVEL_SOURCE);
        if made {
            return None;
        }
        let payload: serde_json::Value = serde_json::from_str(inputs.recorded(tick, TRAVEL_SOURCE)?)
            .inspect_err(|e| tracing::error!(target: "concordia::level", error = %e, "a recorded travel is not JSON"))
            .ok()?;
        Some(TravelRequest {
            scene: payload["scene"].as_str()?.to_owned(),
            options: payload["options"].as_str().unwrap_or_default().to_owned(),
        })
    }

    /// Replaces the play world with `request`'s scene: the target is read first (a bad one
    /// changes nothing), then every module stops the old world, starts the new one and carries
    /// what outlives a level. A module that fails to start leaves no play world.
    fn travel(&mut self, request: TravelRequest) -> Result<(), ApiError> {
        let from = self.level()?.clone();
        let scene = match request.scene.is_empty() {
            true => from.scene.clone(),
            false => request.scene,
        };
        let world = self.level_world(&scene)?;
        let mut old = self
            .play
            .take()
            .ok_or_else(|| ApiError::from_kind(ApiErrorKind::NotPlaying))?;
        let tick = tick_of(&old.world);
        self.publish_level("loading", &scene, tick);
        for module in self.modules.clone() {
            module.stop_play(self, &mut old.world);
        }
        let level = Level {
            scene: scene.clone(),
            options: request.options,
            travels: from.travels.saturating_add(1),
            entered_tick: tick,
            ..Level::default()
        };
        let mut play = start_play_world(self, world, old.sim.rate(), level, Some(&mut old))?;
        play.playing = old.playing;
        play.last = old.last;
        self.play = Some(play);
        tracing::info!(target: "concordia::level", from = %from.scene, to = %scene, tick, "level travelled");
        self.publish_level("loaded", &scene, tick);
        Ok(())
    }

    /// The world a travel to `scene` starts from: the edit world when it is the open scene (as
    /// `sim.play` starts), otherwise the scene file.
    fn level_world(&self, scene: &str) -> Result<World, ApiError> {
        if self.scene.as_ref().is_some_and(|s| s.path == scene) {
            return Ok(self.scene()?.world.clone());
        }
        let doc = read_scene_file(self, scene)?;
        scene_world(self, &doc)
    }

    /// Loads or unloads a streamed scene in the play world.
    fn stream(&mut self, request: StreamRequest) -> Result<(), ApiError> {
        match request {
            StreamRequest::Load(scene) => self.stream_in(scene),
            StreamRequest::Unload(scene) => self.stream_out(&scene),
        }
    }

    /// Adds `scene`'s entities to the play world (nothing when it is already streamed in).
    fn stream_in(&mut self, scene: String) -> Result<(), ApiError> {
        let level = self.level()?;
        if level.scene == scene {
            return Err(refused(format!(
                "{scene} is the persistent level; stream other scenes into it"
            )));
        }
        if level.is_streamed(&scene) {
            return Ok(());
        }
        let doc = read_scene_file(self, &scene)?;
        let Engine { play, registry, .. } = self;
        let world = &mut play_mut(play)?.world;
        if let Some(clash) = doc.entities.iter().find(|e| world.contains(e.id)) {
            return Err(refused(format!(
                "{scene}'s entity {} is already in the play world; a streamed scene needs its own ids",
                clash.id
            )));
        }
        concordia_scene::load_entities(&doc.entities, world, registry)
            .map_err(|e| ApiError::new(ApiErrorKind::SceneParse, format!("{scene}: {e}")))?;
        let entities = doc.entities.iter().map(|e| e.id).collect();
        if let Some(level) = world.resource_mut::<Level>() {
            level.streamed.push(StreamedScene {
                scene: scene.clone(),
                entities,
            });
        }
        tracing::info!(target: "concordia::level", scene, entities = doc.entities.len(), "level streamed in");
        Ok(())
    }

    /// Despawns the entities streamed scene `scene` loaded that still exist.
    fn stream_out(&mut self, scene: &str) -> Result<(), ApiError> {
        let world = &mut play_mut(&mut self.play)?.world;
        let Some(level) = world.resource_mut::<Level>() else {
            return Err(ApiError::new(
                ApiErrorKind::Internal,
                "the play world has no level",
            ));
        };
        let Some(at) = level.streamed.iter().position(|s| s.scene == scene) else {
            return Err(refused(format!("{scene} is not streamed in")));
        };
        let streamed = level.streamed.remove(at);
        for id in streamed.entities {
            if world.contains(id) {
                world
                    .despawn(id)
                    .map_err(|e| ApiError::new(ApiErrorKind::Internal, e.to_string()))?;
            }
        }
        tracing::info!(target: "concordia::level", scene, "level streamed out");
        Ok(())
    }

    fn play_world(&mut self) -> Result<&mut World, ApiError> {
        Ok(&mut play_mut(&mut self.play)?.world)
    }

    /// Tells `sim` subscribers a level is `loading` or `loaded` (a loading screen's cue).
    fn publish_level(&mut self, phase: &str, scene: &str, tick: u64) {
        self.publish_event(
            Topic::sim,
            json!({"level": {"phase": phase, "scene": scene, "tick": tick}}),
        );
    }
}

fn play_mut(play: &mut Option<Play>) -> Result<&mut Play, ApiError> {
    play.as_mut()
        .ok_or_else(|| ApiError::from_kind(ApiErrorKind::NotPlaying))
}

fn refused(message: String) -> ApiError {
    ApiError::new(ApiErrorKind::InvalidParams, message).at("/scene")
}

fn tick_of(world: &World) -> u64 {
    world.resource::<SimClock>().map_or(0, |c| c.tick.0)
}

/// Logs an API travel in `world`'s external inputs (created when missing).
fn log_external(world: &mut World, tick: u64, payload: &str) {
    if world.resource::<ExternalInputs>().is_none() {
        world.insert_resource(ExternalInputs::default());
    }
    if let Some(inputs) = world.resource_mut::<ExternalInputs>() {
        inputs.apply(tick, TRAVEL_SOURCE, payload);
    }
}
