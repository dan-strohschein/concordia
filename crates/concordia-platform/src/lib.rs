//! Windowing (winit) and gamepads (gilrs), behind engine-owned types. File watching is
//! `concordia-watch` (M19 19.1b).
//!
//! On macOS the window event loop must own the main thread; simulation and rendering run elsewhere.

#[cfg(feature = "window")]
mod cursor;
mod desc;
#[cfg(feature = "window")]
mod error;
#[cfg(feature = "window")]
mod gamepad;
#[cfg(feature = "window")]
mod keys;
#[cfg(feature = "window")]
mod scroll;
#[cfg(feature = "window")]
mod typing;
#[cfg(feature = "window")]
mod window;

#[cfg(feature = "window")]
pub use cursor::{CursorIcon, apply_cursor_mode, cursor_to_winit};
pub use desc::WindowDesc;
#[cfg(feature = "window")]
pub use error::PlatformError;
#[cfg(feature = "window")]
pub use gamepad::{
    Gamepads, axis_input, button_input, gamepad_axis_from_gilrs, gamepad_button_from_gilrs,
    gamepad_input, trigger_input,
};
#[cfg(feature = "window")]
pub use keys::{key_from_winit, mouse_button_from_winit};
#[cfg(feature = "window")]
pub use scroll::{SCROLL_LINE_PX, magnify_from_winit, scroll_from_winit};
#[cfg(feature = "window")]
pub use typing::{Modifiers, text_from_key};
#[cfg(feature = "window")]
pub use window::{
    Flow, GAMEPAD_POLL, NativeView, RunOptions, STOP_POLL, WindowApp, WindowEvent, run_window,
};
