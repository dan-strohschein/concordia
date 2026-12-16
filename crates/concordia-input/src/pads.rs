//! Connected gamepads' raw state, read as one merged pad by bindings.

use std::collections::{BTreeMap, BTreeSet};

use concordia_core::math::Vec2;

use crate::devices::GamepadState;
use crate::gamepad::{GamepadAxis, GamepadButton, GamepadStick};

/// One gamepad's held buttons and latest axis values.
#[derive(Debug, Clone, Default, PartialEq)]
struct Pad {
    buttons: BTreeSet<GamepadButton>,
    axes: [f32; GamepadAxis::COUNT],
}

impl Pad {
    fn stick(&self, stick: GamepadStick) -> Vec2 {
        let (x, y) = stick.axes();
        Vec2::new(self.axes[x.index()], self.axes[y.index()])
    }
}

/// Every gamepad that has sent input, by id; bindings read any of them.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Pads(BTreeMap<u32, Pad>);

impl Pads {
    /// Presses or releases `button` on `gamepad`.
    pub(crate) fn set_button(&mut self, gamepad: u32, button: GamepadButton, pressed: bool) {
        let buttons = &mut self.0.entry(gamepad).or_default().buttons;
        match pressed {
            true => buttons.insert(button),
            false => buttons.remove(&button),
        };
    }

    /// Sets `axis` on `gamepad` to a checked `value`.
    pub(crate) fn set_axis(&mut self, gamepad: u32, axis: GamepadAxis, value: f32) {
        debug_assert!(axis.check(value).is_ok(), "axis values are checked on push");
        self.0.entry(gamepad).or_default().axes[axis.index()] = value;
    }

    /// Forgets `gamepad` (unplugged): its buttons release and its axes rest.
    pub(crate) fn disconnect(&mut self, gamepad: u32) {
        self.0.remove(&gamepad);
    }

    /// Every pad's held buttons and axes, by id.
    pub(crate) fn snapshot(&self) -> Vec<GamepadState> {
        self.0
            .iter()
            .map(|(id, pad)| GamepadState {
                gamepad: *id,
                buttons: pad.buttons.iter().copied().collect(),
                axes: pad.axes.to_vec(),
            })
            .collect()
    }

    /// Whether any gamepad holds `button`.
    pub(crate) fn held(&self, button: GamepadButton) -> bool {
        self.0.values().any(|p| p.buttons.contains(&button))
    }

    /// `axis` on the gamepad pushing it furthest (the lowest id on ties).
    pub(crate) fn axis(&self, axis: GamepadAxis) -> f32 {
        self.0
            .values()
            .map(|p| p.axes[axis.index()])
            .fold(0.0, |best, v| if v.abs() > best.abs() { v } else { best })
    }

    /// `stick` on the gamepad deflecting it furthest (the lowest id on ties).
    pub(crate) fn stick(&self, stick: GamepadStick) -> Vec2 {
        self.0
            .values()
            .map(|p| p.stick(stick))
            .fold(Vec2::ZERO, |best, v| {
                if v.length_squared() > best.length_squared() {
                    v
                } else {
                    best
                }
            })
    }
}
