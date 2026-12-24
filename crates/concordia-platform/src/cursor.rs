//! The pointer's look over the window, as the in-game UI asks for it, and its mode (shown,
//! hidden, captured, confined) as gameplay asks for it (M21 21.109).

use concordia_input::CursorMode;
use winit::window::{CursorGrabMode, Window};

/// A cursor shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CursorIcon {
    /// The arrow.
    #[default]
    Arrow,
    /// A pointing hand (buttons and other clickables).
    Pointer,
    /// A text beam.
    Text,
}

/// winit's cursor for `icon`.
pub fn cursor_to_winit(icon: CursorIcon) -> winit::window::CursorIcon {
    match icon {
        CursorIcon::Arrow => winit::window::CursorIcon::Default,
        CursorIcon::Pointer => winit::window::CursorIcon::Pointer,
        CursorIcon::Text => winit::window::CursorIcon::Text,
    }
}

/// Puts `mode` into effect on `window`: visibility, then the grab (a lock the platform can't do
/// falls back to confining, as Godot's capture does there; a grab it can't do at all is warned
/// about and the cursor stays free).
pub fn apply_cursor_mode(window: &Window, mode: CursorMode) {
    window.set_cursor_visible(mode.visible());
    let grab = match mode {
        CursorMode::Visible | CursorMode::Hidden => CursorGrabMode::None,
        CursorMode::Captured => CursorGrabMode::Locked,
        CursorMode::Confined | CursorMode::ConfinedHidden => CursorGrabMode::Confined,
    };
    let result = window.set_cursor_grab(grab).or_else(|e| match grab {
        CursorGrabMode::Locked => window.set_cursor_grab(CursorGrabMode::Confined),
        _ => Err(e),
    });
    if let Err(e) = result {
        tracing::warn!(target: "concordia::platform", ?mode, error = %e, "the cursor grab isn't available here");
    }
}
