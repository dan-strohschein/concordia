//! Gamepad vocabulary on a device-neutral standard layout, and the dead zone.

use concordia_core::math::Vec2;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::error::InputError;

/// A gamepad button on the standard layout, named by position (south is Xbox A, PlayStation cross).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Reflect,
)]
pub enum GamepadButton {
    /// Bottom face button.
    South,
    /// Right face button.
    East,
    /// Left face button.
    West,
    /// Top face button.
    North,
    /// Left bumper.
    LeftShoulder,
    /// Right bumper.
    RightShoulder,
    /// Left stick pressed in.
    LeftStick,
    /// Right stick pressed in.
    RightStick,
    /// D-pad up.
    DPadUp,
    /// D-pad down.
    DPadDown,
    /// D-pad left.
    DPadLeft,
    /// D-pad right.
    DPadRight,
    /// Start / Options / Menu.
    Start,
    /// Select / Back / Share / View.
    Select,
    /// Guide / Home / PS.
    Guide,
}

/// A gamepad axis on the standard layout: sticks are -1..1 with up and right positive, triggers
/// 0..1.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Reflect,
)]
pub enum GamepadAxis {
    /// Left stick, right is +1.
    LeftX,
    /// Left stick, up is +1.
    LeftY,
    /// Right stick, right is +1.
    RightX,
    /// Right stick, up is +1.
    RightY,
    /// Left trigger, released 0 to pulled 1.
    LeftTrigger,
    /// Right trigger, released 0 to pulled 1.
    RightTrigger,
}

impl GamepadAxis {
    /// How many axes the layout has.
    pub const COUNT: usize = 6;

    /// The axis's slot (declaration order), below [`COUNT`](Self::COUNT).
    pub fn index(self) -> usize {
        self as usize
    }

    /// Whether this is a trigger (0..1) rather than a stick axis (-1..1).
    pub fn is_trigger(self) -> bool {
        matches!(self, Self::LeftTrigger | Self::RightTrigger)
    }

    /// Checks that `value` is finite and in the axis's range.
    pub fn check(self, value: f32) -> Result<(), InputError> {
        let range = match self.is_trigger() {
            true => 0.0..=1.0,
            false => -1.0..=1.0,
        };
        match range.contains(&value) {
            true => Ok(()),
            false => Err(InputError::Gamepad(format!(
                "{self:?} value {value} must be in {}..={}",
                range.start(),
                range.end()
            ))),
        }
    }
}

/// A thumbstick, read as one 2D value (up and right positive).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Reflect,
)]
pub enum GamepadStick {
    /// The left stick (`LeftX`, `LeftY`).
    Left,
    /// The right stick (`RightX`, `RightY`).
    Right,
}

impl GamepadStick {
    /// The stick's x and y axes.
    pub fn axes(self) -> (GamepadAxis, GamepadAxis) {
        match self {
            Self::Left => (GamepadAxis::LeftX, GamepadAxis::LeftY),
            Self::Right => (GamepadAxis::RightX, GamepadAxis::RightY),
        }
    }
}

/// Which part of an axis a 1D binding reads.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Reflect,
)]
pub enum AxisSide {
    /// The whole axis, signed.
    Both,
    /// Only pushes toward +1, as 0..1.
    Positive,
    /// Only pushes toward -1, as 0..1.
    Negative,
}

impl AxisSide {
    /// The part of `value` this side reads, after `dead_zone` (axial).
    pub fn read(self, value: f32, dead_zone: f32) -> f32 {
        match self {
            Self::Both => value.signum() * apply_dead_zone(value.abs(), dead_zone),
            Self::Positive => apply_dead_zone(value.max(0.0), dead_zone),
            Self::Negative => apply_dead_zone((-value).max(0.0), dead_zone),
        }
    }
}

/// The dead zone a gamepad binding uses when none is given (Enhanced Input's lower threshold).
pub const DEFAULT_DEAD_ZONE: f32 = 0.2;

/// The default for serde (`dead_zone` omitted).
pub(crate) fn default_dead_zone() -> f32 {
    DEFAULT_DEAD_ZONE
}

/// Whether a dead zone is in 0..1 (1 would leave no live range).
pub fn is_valid_dead_zone(dead_zone: f32) -> bool {
    (0.0..1.0).contains(&dead_zone)
}

/// A magnitude after a dead zone: 0 up to `dead_zone`, then rescaled so the edge reads 0 and full
/// deflection reads 1 (Enhanced Input's Dead Zone modifier with upper threshold 1).
pub fn apply_dead_zone(magnitude: f32, dead_zone: f32) -> f32 {
    debug_assert!(
        is_valid_dead_zone(dead_zone),
        "dead zone {dead_zone} is validated with the map"
    );
    match magnitude > dead_zone {
        true => ((magnitude - dead_zone) / (1.0 - dead_zone)).min(1.0),
        false => 0.0,
    }
}

/// A stick after a radial dead zone: the direction kept, the length rescaled.
pub fn apply_radial_dead_zone(stick: Vec2, dead_zone: f32) -> Vec2 {
    let length = stick.length();
    match length > dead_zone {
        true => stick / length * apply_dead_zone(length, dead_zone),
        false => Vec2::ZERO,
    }
}
