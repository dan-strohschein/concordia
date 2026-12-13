//! The play world's level (M21 21.35, ADR-0450): which scene it was loaded from, its travel
//! options, the scenes streamed into it, and the level changes scripts asked for. Unreal's
//! `UGameplayStatics::OpenLevel` (with its `?key=value` travel URL options) and
//! `LoadStreamLevel`/`UnloadStreamLevel`; Godot's `SceneTree.change_scene_to_file`. The engine
//! applies requests between ticks, before the next one, so a replay sees them at the same tick.
//! Concepts from Unreal's and Godot's public docs only.

use concordia_core::id::EntityId;

use crate::world::World;

/// A requested hard travel: the scene to load in place of the play world, and its options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TravelRequest {
    /// Project-relative `.scene.ron` path; empty travels to the current level (a reload).
    pub scene: String,
    /// The travel URL's options (`?difficulty=hard?coop`), readable by the new level.
    pub options: String,
}

/// A requested streaming change (Unreal's `LoadStreamLevel` / `UnloadStreamLevel`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamRequest {
    /// Loads a scene's entities into the play world, beside the persistent level's.
    Load(String),
    /// Despawns the entities a streamed scene loaded.
    Unload(String),
}

/// One streamed scene and the entities it loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamedScene {
    /// Its project-relative path.
    pub scene: String,
    /// The entities it loaded, in scene order.
    pub entities: Vec<EntityId>,
}

/// The play world's level and its pending changes (a resource every play world holds).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Level {
    /// The scene the play world was loaded from.
    pub scene: String,
    /// The options the level was opened with (empty for the first level).
    pub options: String,
    /// Travels this play session has made (0 in the first level).
    pub travels: u32,
    /// The tick the level was entered on (Unreal's `PostLoadMapWithWorld`: its first tick).
    pub entered_tick: u64,
    /// Streamed scenes, in load order.
    pub streamed: Vec<StreamedScene>,
    /// A travel asked for and not yet made (Unreal's `PreLoadMap`: a loading screen may show).
    pub travel: Option<TravelRequest>,
    /// Streaming changes asked for, in request order.
    pub stream: Vec<StreamRequest>,
}

impl Level {
    /// The first level of a play session, loaded from `scene`.
    pub fn new(scene: impl Into<String>) -> Self {
        Self {
            scene: scene.into(),
            ..Self::default()
        }
    }

    /// Asks for a travel; a later request in the same tick replaces an earlier one.
    pub fn request_travel(&mut self, request: TravelRequest) {
        self.travel = Some(request);
    }

    /// Asks for a streaming change.
    pub fn request_stream(&mut self, request: StreamRequest) {
        self.stream.push(request);
    }

    /// Whether a change waits for the engine.
    pub fn has_pending(&self) -> bool {
        self.travel.is_some() || !self.stream.is_empty()
    }

    /// The paths of the streamed scenes, in load order.
    pub fn streamed_scenes(&self) -> Vec<String> {
        self.streamed.iter().map(|s| s.scene.clone()).collect()
    }

    /// Whether `scene` is streamed in.
    pub fn is_streamed(&self, scene: &str) -> bool {
        self.streamed.iter().any(|s| s.scene == scene)
    }
}

/// Asks `world` for a travel at the next tick boundary (a world without a [`Level`] gets one).
pub fn request_travel(world: &mut World, request: TravelRequest) {
    level_mut(world).request_travel(request);
}

/// Asks `world` for a streaming change at the next tick boundary.
pub fn request_stream(world: &mut World, request: StreamRequest) {
    level_mut(world).request_stream(request);
}

fn level_mut(world: &mut World) -> &mut Level {
    if world.resource::<Level>().is_none() {
        world.insert_resource(Level::default());
    }
    world.resource_mut::<Level>().expect("inserted above")
}
