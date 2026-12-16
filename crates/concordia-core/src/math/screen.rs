//! World↔screen projection for a reverse-Z, Y-up clip space (depth 1 at the near plane), in
//! logical pixels with the origin top-left: Unreal's `ProjectWorldLocationToScreen` and
//! `DeprojectScreenPositionToWorld`, Godot's `unproject_position` and `project_ray_*`.

use super::{Mat4, MathError, Ray, Vec2, Vec3, Vec4};

/// Whether `clip_from_world` is orthographic (its last row is `[0, 0, 0, 1]`).
fn is_orthographic(clip_from_world: &Mat4) -> bool {
    clip_from_world.row(3) == Vec4::W
}

/// Whether `point` is behind the camera: behind its eye plane (perspective) or its near plane
/// (orthographic).
pub fn is_behind(clip_from_world: &Mat4, point: Vec3) -> bool {
    let clip = *clip_from_world * point.extend(1.0);
    match is_orthographic(clip_from_world) {
        true => clip.z > clip.w,
        false => clip.w <= f32::EPSILON,
    }
}

/// The screen position of `point` in a `viewport` (logical pixels), or `None` when it is behind
/// the camera or an input is not finite or positive; points off screen still project.
pub fn project(clip_from_world: &Mat4, viewport: Vec2, point: Vec3) -> Option<Vec2> {
    let finite = point.is_finite() && viewport.is_finite() && clip_from_world.is_finite();
    if !finite || viewport.cmple(Vec2::ZERO).any() || is_behind(clip_from_world, point) {
        return None;
    }
    let clip = *clip_from_world * point.extend(1.0);
    let ndc = clip.truncate() / clip.w;
    Some(Vec2::new(
        (ndc.x + 1.0) * 0.5 * viewport.x,
        (1.0 - ndc.y) * 0.5 * viewport.y,
    ))
}

/// The world ray under `screen` (logical pixels) in a `viewport`, starting on the near plane;
/// `world_from_clip` is the inverse of the clip-from-world matrix.
pub fn deproject(world_from_clip: &Mat4, viewport: Vec2, screen: Vec2) -> Result<Ray, MathError> {
    if !screen.is_finite() || !viewport.is_finite() || !world_from_clip.is_finite() {
        return Err(MathError::NonFinite);
    }
    if viewport.cmple(Vec2::ZERO).any() {
        return Err(MathError::NotPositive);
    }
    let ndc = Vec2::new(
        2.0 * screen.x / viewport.x - 1.0,
        1.0 - 2.0 * screen.y / viewport.y,
    );
    let near = world_from_clip.project_point3(ndc.extend(1.0));
    let mid = world_from_clip.project_point3(ndc.extend(0.5));
    Ray::new(near, mid - near)
}
