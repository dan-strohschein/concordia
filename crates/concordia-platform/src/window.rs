//! One window on winit's event loop, reporting engine-owned events.

use std::ffi::c_void;
use std::num::NonZeroU32;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use concordia_input::{CursorMode, InputEvent, TextInput};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{DeviceEvent, DeviceId, ElementState};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::PhysicalKey;
use winit::window::{Window, WindowId};

use crate::cursor::{CursorIcon, apply_cursor_mode, cursor_to_winit};
use crate::error::PlatformError;
use crate::gamepad::Gamepads;
use crate::keys::{key_from_winit, mouse_button_from_winit};
use crate::scroll::{magnify_from_winit, scroll_from_winit};
use crate::typing::{Modifiers, insert, text_from_key};

/// How to open a window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct WindowDesc {
    /// Title bar text.
    pub title: String,
    /// Width in logical pixels.
    pub width: NonZeroU32,
    /// Height in logical pixels.
    pub height: NonZeroU32,
    /// Whether the user can resize it.
    pub resizable: bool,
    /// Borderless fullscreen on the current display.
    #[serde(default)]
    pub fullscreen: bool,
}

impl Default for WindowDesc {
    fn default() -> Self {
        Self {
            title: "Concordia".into(),
            width: NonZeroU32::new(1280).expect("non-zero literal"),
            height: NonZeroU32::new(720).expect("non-zero literal"),
            resizable: true,
            fullscreen: false,
        }
    }
}

/// The window's native view, for attaching a GPU surface. Valid while the window is open; use it
/// on the main thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeView {
    /// macOS: the content `NSView`.
    AppKit(NonNull<c_void>),
    /// X11 through Xlib: the `Display*` and the window id.
    Xlib {
        /// The `Display*`.
        display: NonNull<c_void>,
        /// The window id.
        window: u64,
    },
    /// X11 through XCB: the `xcb_connection_t*` and the window id.
    Xcb {
        /// The `xcb_connection_t*`.
        connection: NonNull<c_void>,
        /// The window id.
        window: u32,
    },
    /// Wayland: the `wl_display*` and the `wl_surface*`.
    Wayland {
        /// The `wl_display*`.
        display: NonNull<c_void>,
        /// The `wl_surface*`.
        surface: NonNull<c_void>,
    },
}

impl NativeView {
    /// The view behind a window and display handle pair, if the platform has one.
    pub fn from_raw(
        window: winit::raw_window_handle::RawWindowHandle,
        display: winit::raw_window_handle::RawDisplayHandle,
    ) -> Option<Self> {
        use winit::raw_window_handle::{RawDisplayHandle as D, RawWindowHandle as W};
        match (window, display) {
            (W::AppKit(w), _) => Some(Self::AppKit(w.ns_view)),
            // `c_ulong` is 32-bit on some targets.
            #[allow(clippy::useless_conversion)]
            (W::Xlib(w), D::Xlib(d)) => Some(Self::Xlib {
                display: d.display?,
                window: u64::from(w.window),
            }),
            (W::Xcb(w), D::Xcb(d)) => Some(Self::Xcb {
                connection: d.connection?,
                window: w.window.get(),
            }),
            (W::Wayland(w), D::Wayland(d)) => Some(Self::Wayland {
                display: d.display,
                surface: w.surface,
            }),
            _ => None,
        }
    }
}

/// Something that happened to the window (engine-owned, not winit's).
#[derive(Debug, Clone, PartialEq)]
pub enum WindowEvent {
    /// The window exists; size in physical pixels.
    Opened {
        /// Width in physical pixels.
        width: u32,
        /// Height in physical pixels.
        height: u32,
        /// Physical pixels per logical pixel.
        scale_factor: f64,
        /// The content view, when the platform exposes one.
        view: Option<NativeView>,
    },
    /// New size in physical pixels.
    Resized {
        /// Width in physical pixels.
        width: u32,
        /// Height in physical pixels.
        height: u32,
    },
    /// The DPI scale changed (e.g. moved to another display).
    ScaleChanged {
        /// Physical pixels per logical pixel.
        scale_factor: f64,
    },
    /// The window is on a display of this refresh rate (after opening, and when it changes).
    DisplayRefresh {
        /// Refreshes per second.
        hz: f64,
    },
    /// Keyboard focus gained (true) or lost.
    Focused(bool),
    /// The user asked to close the window.
    CloseRequested,
    /// The window is about to be destroyed (sent once, on every exit path): release anything that
    /// refers to it, such as a GPU surface.
    Closing,
    /// Keyboard, mouse, scroll or gamepad input (pointer positions in logical pixels).
    Input(InputEvent),
}

/// What the app wants after an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    /// Keep running.
    Continue,
    /// Close the window and return from [`run_window`].
    Exit,
}

/// Receives window events.
pub trait WindowApp {
    /// Handles one event.
    fn event(&mut self, event: WindowEvent) -> Flow;

    /// The cursor to show (asked after every event).
    fn cursor(&self) -> CursorIcon {
        CursorIcon::Arrow
    }

    /// The cursor mode to apply (asked after every event and every idle call; M21 21.109).
    fn cursor_mode(&self) -> CursorMode {
        CursorMode::Visible
    }

    /// Called when the event loop has no events left; returns how soon to be called again
    /// (`None`: only after the next event). Apps that follow simulation state (the cursor mode)
    /// refresh it here.
    fn idle(&mut self) -> Option<Duration> {
        None
    }
}

/// Options for [`run_window`].
#[derive(Debug, Clone, Default)]
pub struct RunOptions {
    /// Close automatically after this long (smoke tests).
    pub exit_after: Option<Duration>,
    /// Close once another thread sets this (checked every [`STOP_POLL`]).
    pub stop: Option<Arc<AtomicBool>>,
}

/// How often [`RunOptions::stop`] is checked.
pub const STOP_POLL: Duration = Duration::from_millis(50);

/// How often gamepads are polled while a gamepad backend is open (about 250 Hz).
pub const GAMEPAD_POLL: Duration = Duration::from_millis(4);

/// Opens the window and runs the event loop until the app exits; must be called on the main thread.
pub fn run_window(
    desc: &WindowDesc,
    options: RunOptions,
    app: &mut dyn WindowApp,
) -> Result<(), PlatformError> {
    let event_loop = EventLoop::new().map_err(|e| PlatformError::EventLoop(e.to_string()))?;
    let mut runner = Runner {
        desc: desc.clone(),
        app,
        window: None,
        cursor: CursorIcon::Arrow,
        cursor_mode: CursorMode::Visible,
        modifiers: Modifiers::default(),
        deadline: options.exit_after.map(|d| Instant::now() + d),
        stop: options.stop,
        refresh_mhz: None,
        gamepads: Gamepads::new(),
        error: None,
    };
    event_loop
        .run_app(&mut runner)
        .map_err(|e| PlatformError::EventLoop(e.to_string()))?;
    runner.error.map_or(Ok(()), Err)
}

struct Runner<'a> {
    desc: WindowDesc,
    app: &'a mut dyn WindowApp,
    window: Option<Window>,
    cursor: CursorIcon,
    cursor_mode: CursorMode,
    modifiers: Modifiers,
    deadline: Option<Instant>,
    stop: Option<Arc<AtomicBool>>,
    /// The display's refresh rate (mHz) the app was last told.
    refresh_mhz: Option<u32>,
    gamepads: Gamepads,
    error: Option<PlatformError>,
}

impl Runner<'_> {
    fn send(&mut self, event_loop: &ActiveEventLoop, event: WindowEvent) {
        if self.app.event(event) == Flow::Exit {
            event_loop.exit();
        }
        let cursor = self.app.cursor();
        if cursor != self.cursor
            && let Some(window) = &self.window
        {
            window.set_cursor(cursor_to_winit(cursor));
            self.cursor = cursor;
        }
        self.sync_cursor_mode();
    }

    /// Applies the app's cursor mode when it changed.
    fn sync_cursor_mode(&mut self) {
        let mode = self.app.cursor_mode();
        if mode != self.cursor_mode
            && let Some(window) = &self.window
        {
            apply_cursor_mode(window, mode);
            self.cursor_mode = mode;
        }
    }

    fn open(&mut self, event_loop: &ActiveEventLoop) -> Result<WindowEvent, PlatformError> {
        let attributes = Window::default_attributes()
            .with_title(self.desc.title.clone())
            .with_inner_size(LogicalSize::new(
                self.desc.width.get(),
                self.desc.height.get(),
            ))
            .with_resizable(self.desc.resizable)
            .with_fullscreen(
                self.desc
                    .fullscreen
                    .then_some(winit::window::Fullscreen::Borderless(None)),
            );
        let window = event_loop
            .create_window(attributes)
            .map_err(|e| PlatformError::Window(e.to_string()))?;
        let size = window.inner_size();
        let opened = WindowEvent::Opened {
            width: size.width,
            height: size.height,
            scale_factor: window.scale_factor(),
            view: native_view(&window),
        };
        self.window = Some(window);
        Ok(opened)
    }

    /// Tells the app its display's refresh rate when it is new.
    fn sync_refresh(&mut self, event_loop: &ActiveEventLoop) {
        let monitor = self.window.as_ref().and_then(Window::current_monitor);
        let refresh = monitor.and_then(|m| m.refresh_rate_millihertz());
        if let Some(mhz) = refresh.filter(|_| refresh != self.refresh_mhz) {
            self.refresh_mhz = refresh;
            let hz = f64::from(mhz) / 1000.0;
            self.send(event_loop, WindowEvent::DisplayRefresh { hz });
        }
    }

    /// Sends every gamepad event since the last turn.
    fn poll_gamepads(&mut self, event_loop: &ActiveEventLoop) {
        for input in self.gamepads.poll() {
            self.send(event_loop, WindowEvent::Input(input));
        }
    }

    fn scale(&self) -> f64 {
        self.window.as_ref().map_or(1.0, Window::scale_factor)
    }
}

impl ApplicationHandler for Runner<'_> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        match self.open(event_loop) {
            Ok(opened) => {
                self.send(event_loop, opened);
                self.sync_refresh(event_loop);
            }
            Err(e) => {
                self.error = Some(e);
                event_loop.exit();
            }
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _: WindowId,
        event: winit::event::WindowEvent,
    ) {
        if let winit::event::WindowEvent::ModifiersChanged(m) = &event {
            let state = m.state();
            self.modifiers = Modifiers {
                shift: state.shift_key(),
                command: state.control_key() || state.super_key(),
            };
        }
        if let Some(event) = convert(&event, self.scale()) {
            self.send(event_loop, event);
        }
        use winit::event::WindowEvent as W;
        if matches!(
            event,
            W::Moved(_) | W::Resized(_) | W::ScaleFactorChanged { .. } | W::Focused(true)
        ) {
            self.sync_refresh(event_loop);
        }
        if let Some(text) = typed(&event, self.modifiers) {
            self.send(event_loop, WindowEvent::Input(InputEvent::Text(text)));
        }
    }

    fn device_event(&mut self, event_loop: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = event {
            let motion = InputEvent::MouseMotion {
                dx: dx as f32,
                dy: dy as f32,
            };
            self.send(event_loop, WindowEvent::Input(motion));
        }
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        if self.window.is_some() {
            let _ = self.app.event(WindowEvent::Closing);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let stopped = self
            .stop
            .as_ref()
            .is_some_and(|s| s.load(Ordering::Acquire));
        if stopped || self.deadline.is_some_and(|d| now >= d) {
            return event_loop.exit();
        }
        self.poll_gamepads(event_loop);
        let idle = self.app.idle().map(|d| now + d);
        self.sync_cursor_mode();
        let poll = self.stop.as_ref().map(|_| now + STOP_POLL);
        let pads = self.gamepads.available().then(|| now + GAMEPAD_POLL);
        match self
            .deadline
            .into_iter()
            .chain(poll)
            .chain(pads)
            .chain(idle)
            .min()
        {
            Some(until) => event_loop.set_control_flow(ControlFlow::WaitUntil(until)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }
}

fn native_view(window: &Window) -> Option<NativeView> {
    use winit::raw_window_handle::{HasDisplayHandle, HasWindowHandle};
    NativeView::from_raw(
        window.window_handle().ok()?.as_raw(),
        window.display_handle().ok()?.as_raw(),
    )
}

fn convert(event: &winit::event::WindowEvent, scale: f64) -> Option<WindowEvent> {
    use winit::event::WindowEvent as W;
    match event {
        W::CloseRequested => Some(WindowEvent::CloseRequested),
        W::Focused(focused) => Some(WindowEvent::Focused(*focused)),
        W::Resized(size) => Some(WindowEvent::Resized {
            width: size.width,
            height: size.height,
        }),
        W::ScaleFactorChanged { scale_factor, .. } => Some(WindowEvent::ScaleChanged {
            scale_factor: *scale_factor,
        }),
        _ => input(event, scale).map(WindowEvent::Input),
    }
}

/// A pressed key's typed text (repeats included, so held editing keys repeat).
fn typed(event: &winit::event::WindowEvent, mods: Modifiers) -> Option<TextInput> {
    let winit::event::WindowEvent::KeyboardInput { event, .. } = event else {
        return None;
    };
    if event.state != ElementState::Pressed {
        return None;
    }
    let PhysicalKey::Code(code) = event.physical_key else {
        return None;
    };
    let text = event.text.as_deref();
    match key_from_winit(code) {
        Some(key) => text_from_key(key, text, mods),
        None if !mods.command => insert(text?),
        None => None,
    }
}

fn input(event: &winit::event::WindowEvent, scale: f64) -> Option<InputEvent> {
    use winit::event::WindowEvent as W;
    match event {
        W::KeyboardInput { event, .. } => match event.physical_key {
            PhysicalKey::Code(code) => Some(InputEvent::Key {
                key: key_from_winit(code)?,
                pressed: event.state == ElementState::Pressed,
                echo: event.repeat && event.state == ElementState::Pressed,
            }),
            PhysicalKey::Unidentified(_) => None,
        },
        W::MouseInput { state, button, .. } => Some(InputEvent::MouseButton {
            button: mouse_button_from_winit(*button)?,
            pressed: *state == ElementState::Pressed,
        }),
        W::CursorMoved { position, .. } => {
            let logical = position.to_logical::<f32>(scale);
            Some(InputEvent::PointerMove {
                x: logical.x,
                y: logical.y,
            })
        }
        W::MouseWheel { delta, .. } => Some(scroll_from_winit(*delta, scale)),
        W::PinchGesture { delta, .. } => magnify_from_winit(*delta),
        _ => None,
    }
}
