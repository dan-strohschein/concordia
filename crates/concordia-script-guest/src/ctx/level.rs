//! Levels (M21 21.35, ADR-0450): reading the play world's level and asking for level changes.
//! Unreal's `UGameplayStatics::OpenLevel` (travel URL options read with `ParseOption`),
//! `LoadStreamLevel` and `UnloadStreamLevel`; Godot's `SceneTree.change_scene_to_file`,
//! `change_scene_to_packed` and `reload_current_scene`. Changes apply before the next tick.

use concordia_script_protocol::Command;
use concordia_script_protocol::level::{self, LevelInfo};

use super::RunCtx;

impl RunCtx<'_> {
    /// The level as the tick began: scene, options, travels, its first tick, a pending travel and
    /// the streamed scenes. `None` on a backend without world queries (native).
    pub fn level(&self) -> Option<LevelInfo> {
        self.world.level()
    }

    /// Travels to `scene` (a project-relative `.scene.ron`) before the next tick, with travel URL
    /// `options` (`"?difficulty=hard?coop"`, or empty) the new level reads through
    /// [`LevelInfo::option`] (Unreal's `OpenLevel`, Godot's `change_scene_to_file`). The play
    /// world is replaced; game-instance subsystems carry over, world ones start again.
    pub fn open_level(&mut self, scene: &str, options: &str) -> Result<(), String> {
        if scene.is_empty() {
            return Err("open_level needs a scene; reload_level travels to the current one".into());
        }
        self.travel(scene, options)
    }

    /// Travels to the current level again before the next tick (Godot's
    /// `reload_current_scene`; Unreal's `OpenLevel` of the current map).
    pub fn reload_level(&mut self, options: &str) -> Result<(), String> {
        self.travel("", options)
    }

    /// Loads `scene`'s entities into the play world before the next tick, beside the persistent
    /// level's (Unreal's `LoadStreamLevel`); a scene already streamed in is left as it is.
    pub fn load_stream_level(&mut self, scene: &str) -> Result<(), String> {
        self.stream(scene, true)
    }

    /// Despawns the entities a streamed scene loaded, before the next tick
    /// (`UnloadStreamLevel`).
    pub fn unload_stream_level(&mut self, scene: &str) -> Result<(), String> {
        self.stream(scene, false)
    }

    fn travel(&mut self, scene: &str, options: &str) -> Result<(), String> {
        level::check_scene(scene)?;
        level::check_options(options)?;
        self.out.commands.push(Command::OpenLevel {
            scene: scene.to_owned(),
            options: options.to_owned(),
        });
        Ok(())
    }

    fn stream(&mut self, scene: &str, load: bool) -> Result<(), String> {
        level::check_stream_scene(scene)?;
        self.out.commands.push(Command::StreamLevel {
            scene: scene.to_owned(),
            load,
        });
        Ok(())
    }
}
