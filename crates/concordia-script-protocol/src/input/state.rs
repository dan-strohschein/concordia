//! Input state mirrored for gameplay every tick by `input.actions` (M2 2.10a, M8 8.11b, M21
//! 21.28): watched actions, polled devices and the player's view with world↔screen projection
//! (Unreal's `APlayerController::ProjectWorldLocationToScreen`, `DeprojectScreenPositionToWorld`,
//! `GetViewportSize`, `GetMousePosition`; Godot's `Camera3D.unproject_position`,
//! `project_ray_origin`/`_normal`, `is_position_behind`, `get_mouse_position`).

use std::collections::BTreeMap;

use concordia_core::math::{Mat4, Ray, Vec2, Vec3, screen};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::device::{GamepadAxis, GamepadButton, KeyCode, MouseButton};
use super::event::ActionState;

/// The watched actions' states this tick, written by `input.actions`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Input", default)]
#[serde(deny_unknown_fields)]
pub struct InputActions {
    /// Action names to mirror (unknown names are left out of `states`).
    pub watch: Vec<String>,
    /// Their states this tick (consumed actions read as released).
    #[serde(default)]
    pub states: BTreeMap<String, ActionState>,
}

/// One watched button action's state this tick as plain fields (M8 8.11b), written by
/// `input.actions`, so graphs (which read numbers and bools) can read input.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Input", default)]
#[serde(deny_unknown_fields)]
pub struct InputButton {
    /// The action's name (an unknown name reads released).
    pub action: String,
    /// Held this tick.
    #[serde(default)]
    pub pressed: bool,
    /// Went down this tick.
    #[serde(default)]
    pub just_pressed: bool,
    /// Went up this tick.
    #[serde(default)]
    pub just_released: bool,
}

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

/// The player's view this tick, written by `input.actions` on every entity that has one.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Input", default)]
#[serde(deny_unknown_fields)]
pub struct ScreenView {
    /// Viewport size in logical pixels (zero until the window reports it).
    #[serde(default)]
    pub viewport: Vec2,
    /// Pointer position in logical pixels, origin top-left.
    #[serde(default)]
    pub pointer: Vec2,
    /// The active camera's clip-from-world matrix (reverse-Z, Y-up); `None` without a camera or
    /// a viewport.
    #[serde(default)]
    pub clip_from_world: Option<Mat4>,
}

impl ScreenView {
    /// Where `point` appears on screen, or `None` behind the camera or without one.
    pub fn project(&self, point: Vec3) -> Option<Vec2> {
        screen::project(&self.clip_from_world?, self.viewport, point)
    }

    /// The world ray under `position` (logical pixels), from the near plane.
    pub fn deproject(&self, position: Vec2) -> Option<Ray> {
        let inverse = self.clip_from_world?.inverse();
        screen::deproject(&inverse, self.viewport, position).ok()
    }

    /// The world ray under the pointer.
    pub fn pointer_ray(&self) -> Option<Ray> {
        self.deproject(self.pointer)
    }

    /// Whether `point` is behind the camera (true without one).
    pub fn is_behind(&self, point: Vec3) -> bool {
        self.clip_from_world
            .is_none_or(|m| screen::is_behind(&m, point))
    }
}
