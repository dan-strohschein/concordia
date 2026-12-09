//! Gamepads through gilrs: polled each event-loop turn, converted to engine `InputEvent`s.

use concordia_input::{GamepadAxis, GamepadButton, InputEvent};
use gilrs::ev::filter::{Filter, axis_dpad_to_button};
use gilrs::{Axis, Button, EventType, Gilrs, GilrsBuilder};

/// Connected gamepads (hot-plug included); empty when the platform has no gamepad support.
pub struct Gamepads {
    gilrs: Option<Gilrs>,
}

impl std::fmt::Debug for Gamepads {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gamepads")
            .field("available", &self.gilrs.is_some())
            .finish()
    }
}

impl Gamepads {
    /// Opens the gamepad backend; without one (no support, no permissions) it reports nothing.
    pub fn new() -> Self {
        // gilrs's own dead-zone filter is off: bindings apply theirs to raw values.
        let gilrs = match GilrsBuilder::new().with_default_filters(false).build() {
            Ok(gilrs) => Some(gilrs),
            Err(e) => {
                tracing::warn!(target: "concordia::platform", error = %e, "no gamepad support");
                None
            }
        };
        Self { gilrs }
    }

    /// Whether a backend is open (the event loop then wakes to poll it).
    pub fn available(&self) -> bool {
        self.gilrs.is_some()
    }

    /// Every gamepad event since the last poll, in order.
    pub fn poll(&mut self) -> Vec<InputEvent> {
        let Some(gilrs) = self.gilrs.as_mut() else {
            return Vec::new();
        };
        let mut events = Vec::new();
        while let Some(raw) = gilrs.next_event() {
            let Some(ev) = Some(raw).filter_ev(&axis_dpad_to_button, gilrs) else {
                continue;
            };
            let gamepad = u32::try_from(usize::from(ev.id)).unwrap_or(u32::MAX);
            log_hot_plug(gamepad, ev.event);
            events.extend(gamepad_input(gamepad, ev.event));
        }
        events
    }
}

impl Default for Gamepads {
    fn default() -> Self {
        Self::new()
    }
}

fn log_hot_plug(gamepad: u32, event: EventType) {
    match event {
        EventType::Connected => {
            tracing::info!(target: "concordia::platform", gamepad, "gamepad connected");
        }
        EventType::Disconnected => {
            tracing::info!(target: "concordia::platform", gamepad, "gamepad disconnected");
        }
        _ => {}
    }
}

/// A gilrs event as an engine event (`None` for events bindings don't read).
pub fn gamepad_input(gamepad: u32, event: EventType) -> Option<InputEvent> {
    match event {
        EventType::ButtonPressed(b, _) => button_input(gamepad, b, true),
        EventType::ButtonReleased(b, _) => button_input(gamepad, b, false),
        EventType::ButtonChanged(b, value, _) => trigger_input(gamepad, b, value),
        EventType::AxisChanged(a, value, _) => axis_input(gamepad, a, value),
        EventType::Disconnected => Some(InputEvent::GamepadDisconnected { gamepad }),
        _ => None,
    }
}

/// A digital button press or release (analog triggers are read as axes instead).
pub fn button_input(gamepad: u32, button: Button, pressed: bool) -> Option<InputEvent> {
    Some(InputEvent::GamepadButton {
        gamepad,
        button: gamepad_button_from_gilrs(button)?,
        pressed,
    })
}

/// An analog trigger's new value (0..1) as a trigger axis; other buttons give `None`.
pub fn trigger_input(gamepad: u32, button: Button, value: f32) -> Option<InputEvent> {
    Some(InputEvent::GamepadAxis {
        gamepad,
        axis: trigger_from_gilrs(button)?,
        value: clamp_to(value, 0.0),
    })
}

/// A stick axis's new value (-1..1, up positive).
pub fn axis_input(gamepad: u32, axis: Axis, value: f32) -> Option<InputEvent> {
    Some(InputEvent::GamepadAxis {
        gamepad,
        axis: gamepad_axis_from_gilrs(axis)?,
        value: clamp_to(value, -1.0),
    })
}

/// `value` within `min..=1` (NaN reads as rest).
fn clamp_to(value: f32, min: f32) -> f32 {
    match value.is_nan() {
        true => 0.0,
        false => value.clamp(min, 1.0),
    }
}

/// A gilrs digital button on the standard layout (analog triggers are axes; see
/// [`trigger_from_gilrs`]).
pub fn gamepad_button_from_gilrs(button: Button) -> Option<GamepadButton> {
    use GamepadButton as G;
    Some(match button {
        Button::South => G::South,
        Button::East => G::East,
        Button::West => G::West,
        Button::North => G::North,
        Button::LeftTrigger => G::LeftShoulder,
        Button::RightTrigger => G::RightShoulder,
        Button::LeftThumb => G::LeftStick,
        Button::RightThumb => G::RightStick,
        Button::DPadUp => G::DPadUp,
        Button::DPadDown => G::DPadDown,
        Button::DPadLeft => G::DPadLeft,
        Button::DPadRight => G::DPadRight,
        Button::Start => G::Start,
        Button::Select => G::Select,
        Button::Mode => G::Guide,
        Button::LeftTrigger2 | Button::RightTrigger2 | Button::C | Button::Z | Button::Unknown => {
            return None;
        }
    })
}

/// gilrs's analog trigger buttons as trigger axes.
fn trigger_from_gilrs(button: Button) -> Option<GamepadAxis> {
    match button {
        Button::LeftTrigger2 => Some(GamepadAxis::LeftTrigger),
        Button::RightTrigger2 => Some(GamepadAxis::RightTrigger),
        _ => None,
    }
}

/// A gilrs stick axis on the standard layout (gilrs already reports up as positive).
pub fn gamepad_axis_from_gilrs(axis: Axis) -> Option<GamepadAxis> {
    match axis {
        Axis::LeftStickX => Some(GamepadAxis::LeftX),
        Axis::LeftStickY => Some(GamepadAxis::LeftY),
        Axis::RightStickX => Some(GamepadAxis::RightX),
        Axis::RightStickY => Some(GamepadAxis::RightY),
        Axis::LeftZ | Axis::RightZ | Axis::DPadX | Axis::DPadY | Axis::Unknown => None,
    }
}
