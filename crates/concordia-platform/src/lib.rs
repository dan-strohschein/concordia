//! Windowing (winit), gamepads (gilrs) and file watching, behind engine-owned types.
//!
//! On macOS the window event loop must own the main thread; simulation and rendering run elsewhere.

mod cursor;
mod error;
mod gamepad;
mod keys;
mod scroll;
mod typing;
mod watch;
mod window;

pub use cursor::{CursorIcon, apply_cursor_mode, cursor_to_winit};
pub use error::PlatformError;
pub use gamepad::{
    Gamepads, axis_input, button_input, gamepad_axis_from_gilrs, gamepad_button_from_gilrs,
    gamepad_input, trigger_input,
};
pub use keys::{key_from_winit, mouse_button_from_winit};
pub use scroll::{SCROLL_LINE_PX, magnify_from_winit, scroll_from_winit};
pub use typing::{Modifiers, text_from_key};
pub use watch::{ChangeKind, FileChanged, FileWatcher};
pub use window::{
    Flow, GAMEPAD_POLL, NativeView, RunOptions, STOP_POLL, WindowApp, WindowDesc, WindowEvent,
    run_window,
};
