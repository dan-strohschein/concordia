//! `ScreenView` (M21 21.28): the player's view for gameplay, refreshed every tick: the viewport
//! size, the pointer and the active camera's clip-from-world matrix, with world↔screen projection
//! (Unreal's `APlayerController::ProjectWorldLocationToScreen`, `DeprojectScreenPositionToWorld`,
//! `GetViewportSize`, `GetMousePosition`; Godot's `Camera3D.unproject_position`,
//! `project_ray_origin`/`_normal`, `is_position_behind`, `get_mouse_position`).

use std::sync::Arc;

use concordia_core::math::{Mat4, Ray, Vec2, Vec3, screen};
use concordia_reflect::Reflect;
use concordia_terra::World;
use serde::{Deserialize, Serialize};

/// The active camera's clip-from-world matrix for a viewport of logical pixels (`None` without a
/// camera); the app injects the renderer's camera choice (`concordia_render::world_ui_lens`).
pub type ViewLens = Arc<dyn Fn(&World, [f32; 2]) -> Option<Mat4> + Send + Sync>;

/// The player's view this tick, written by `input.actions` on every entity that has one.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Input", default)]
#[serde(deny_unknown_fields)]
pub struct ScreenView {
    /// Viewport size in logical pixels (zero until the window reports it).
    #[serde(default)]
    pub viewport: Vec2,
    /// Pointer position in logical pixels, origin top-left.
    #[serde(default)]
    pub pointer: Vec2,
    /// The active camera's clip-from-world matrix (reverse-Z, Y-up); `None` without a camera or
    /// a viewport.
    #[serde(default)]
    pub clip_from_world: Option<Mat4>,
}

impl ScreenView {
    /// The view of `viewport` and `pointer` through `lens` (no matrix before the viewport is known).
    pub fn seen(world: &World, lens: Option<&ViewLens>, viewport: Vec2, pointer: Vec2) -> Self {
        let known = viewport.cmpgt(Vec2::ZERO).all() && viewport.is_finite();
        let clip_from_world = lens
            .filter(|_| known)
            .and_then(|lens| lens(world, viewport.to_array()))
            .filter(|m| m.is_finite() && m.determinant() != 0.0);
        Self {
            viewport,
            pointer,
            clip_from_world,
        }
    }

    /// Where `point` appears on screen, or `None` behind the camera or without one.
    pub fn project(&self, point: Vec3) -> Option<Vec2> {
        screen::project(&self.clip_from_world?, self.viewport, point)
    }

    /// The world ray under `position` (logical pixels), from the near plane.
    pub fn deproject(&self, position: Vec2) -> Option<Ray> {
        let inverse = self.clip_from_world?.inverse();
        screen::deproject(&inverse, self.viewport, position).ok()
    }

    /// The world ray under the pointer.
    pub fn pointer_ray(&self) -> Option<Ray> {
        self.deproject(self.pointer)
    }

    /// Whether `point` is behind the camera (true without one).
    pub fn is_behind(&self, point: Vec3) -> bool {
        self.clip_from_world
            .is_none_or(|m| screen::is_behind(&m, point))
    }
}
