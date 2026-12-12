//! `InputDevices` (M21 21.28): the devices' polled state mirrored for gameplay every tick: held
//! keys and buttons, the pointer, the viewport and each gamepad (Unreal's `IsInputKeyDown` and
//! `GetInputAnalogKeyState`; Godot's `Input.is_key_pressed` and `is_joy_button_pressed`).

use concordia_core::math::Vec2;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::device::{KeyCode, MouseButton};
use crate::gamepad::{GamepadAxis, GamepadButton};
use crate::sampler::Devices;

/// One gamepad's held buttons and raw axes (before dead zones, in `GamepadAxis` order).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct GamepadState {
    /// The pad's id.
    pub gamepad: u32,
    /// Held buttons, sorted.
    pub buttons: Vec<GamepadButton>,
    /// Raw axis values, indexed by `GamepadAxis::index`.
    pub axes: Vec<f32>,
}

/// The devices' state at the end of this tick's input, written by `input.actions`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Input", default)]
#[serde(deny_unknown_fields)]
pub struct InputDevices {
    /// Held keys, sorted.
    #[serde(default)]
    pub keys: Vec<KeyCode>,
    /// Held mouse buttons, sorted.
    #[serde(default)]
    pub mouse_buttons: Vec<MouseButton>,
    /// Pointer position in logical pixels, origin top-left.
    #[serde(default)]
    pub pointer: Vec2,
    /// Viewport size in logical pixels (zero until the window reports it).
    #[serde(default)]
    pub viewport: Vec2,
    /// Connected gamepads that have sent input, by id.
    #[serde(default)]
    pub gamepads: Vec<GamepadState>,
}

impl InputDevices {
    /// The state of `devices`.
    pub(crate) fn of(devices: &Devices) -> Self {
        Self {
            keys: devices.keys.iter().copied().collect(),
            mouse_buttons: devices.buttons.iter().copied().collect(),
            pointer: devices.pointer,
            viewport: devices.viewport,
            gamepads: devices.pads.snapshot(),
        }
    }

    /// Whether `key` is held.
    pub fn is_key_pressed(&self, key: KeyCode) -> bool {
        self.keys.contains(&key)
    }

    /// Whether `button` is held.
    pub fn is_mouse_button_pressed(&self, button: MouseButton) -> bool {
        self.mouse_buttons.contains(&button)
    }

    /// Whether pad `gamepad` holds `button` (false for an unknown pad).
    pub fn is_joy_button_pressed(&self, gamepad: u32, button: GamepadButton) -> bool {
        self.pad(gamepad)
            .is_some_and(|p| p.buttons.contains(&button))
    }

    /// Pad `gamepad`'s raw `axis` (0 for an unknown pad).
    pub fn joy_axis(&self, gamepad: u32, axis: GamepadAxis) -> f32 {
        self.pad(gamepad)
            .and_then(|p| p.axes.get(axis.index()).copied())
            .unwrap_or(0.0)
    }

    /// The ids of the pads that have sent input (Godot's `get_connected_joypads`).
    pub fn connected_gamepads(&self) -> Vec<u32> {
        self.gamepads.iter().map(|p| p.gamepad).collect()
    }

    fn pad(&self, gamepad: u32) -> Option<&GamepadState> {
        self.gamepads.iter().find(|p| p.gamepad == gamepad)
    }
}
