//! Pointer rays: from a cursor position through the camera into the world.

use concordia_core::math::{Mat4, Ray, Vec2, screen};

use crate::error::InputError;

/// The world ray under `cursor` (logical pixels, origin top-left) for a reverse-Z, Y-up
/// `inv_view_proj`; works for perspective and orthographic cameras.
pub fn pointer_ray(cursor: Vec2, viewport: Vec2, inv_view_proj: Mat4) -> Result<Ray, InputError> {
    screen::deproject(&inv_view_proj, viewport, cursor).map_err(|e| {
        InputError::Pointer(format!(
            "cursor {cursor} in viewport {viewport}: {e} (both must be finite and the viewport positive)"
        ))
    })
}
