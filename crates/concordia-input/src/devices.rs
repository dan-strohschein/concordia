//! `InputDevices` (M21 21.28): the devices' polled state mirrored for gameplay every tick: held
//! keys and buttons, the pointer, the viewport and each gamepad (Unreal's `IsInputKeyDown` and
//! `GetInputAnalogKeyState`; Godot's `Input.is_key_pressed` and `is_joy_button_pressed`).

use crate::sampler::Devices;

pub use concordia_script_protocol::input::{GamepadState, InputDevices};

/// The state of `devices`.
pub(crate) fn devices_state(devices: &Devices) -> InputDevices {
    InputDevices {
        keys: devices.keys.iter().copied().collect(),
        mouse_buttons: devices.buttons.iter().copied().collect(),
        pointer: devices.pointer,
        viewport: devices.viewport,
        gamepads: devices.pads.snapshot(),
    }
}
