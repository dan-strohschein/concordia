//! `ScreenView` (M21 21.28): the player's view for gameplay, refreshed every tick: the viewport
//! size, the pointer and the active camera's clip-from-world matrix, with world↔screen projection
//! (Unreal's `APlayerController::ProjectWorldLocationToScreen`, `DeprojectScreenPositionToWorld`,
//! `GetViewportSize`, `GetMousePosition`; Godot's `Camera3D.unproject_position`,
//! `project_ray_origin`/`_normal`, `is_position_behind`, `get_mouse_position`).

use std::sync::Arc;

use concordia_core::math::{Mat4, Vec2};
use concordia_terra::World;

pub use concordia_script_protocol::input::ScreenView;

/// The active camera's clip-from-world matrix for a viewport of logical pixels (`None` without a
/// camera); the app injects the renderer's camera choice (`concordia_render::world_ui_lens`).
pub type ViewLens = Arc<dyn Fn(&World, [f32; 2]) -> Option<Mat4> + Send + Sync>;

/// The view of `viewport` and `pointer` through `lens` (no matrix before the viewport is known).
pub(crate) fn seen(
    world: &World,
    lens: Option<&ViewLens>,
    viewport: Vec2,
    pointer: Vec2,
) -> ScreenView {
    let known = viewport.cmpgt(Vec2::ZERO).all() && viewport.is_finite();
    let clip_from_world = lens
        .filter(|_| known)
        .and_then(|lens| lens(world, viewport.to_array()))
        .filter(|m| m.is_finite() && m.determinant() != 0.0);
    ScreenView {
        viewport,
        pointer,
        clip_from_world,
    }
}
