//! Device vocabulary: keys, mouse buttons, modifiers and the standard gamepad layout
//! (engine-owned, not winit's).

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// A physical key, named by its US-layout position.
#[allow(missing_docs)]
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Reflect,
)]
pub enum KeyCode {
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    V,
    W,
    X,
    Y,
    Z,
    Digit0,
    Digit1,
    Digit2,
    Digit3,
    Digit4,
    Digit5,
    Digit6,
    Digit7,
    Digit8,
    Digit9,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    Space,
    Enter,
    Escape,
    Tab,
    Backspace,
    Delete,
    Minus,
    Equal,
    Comma,
    Period,
    Slash,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    PageUp,
    PageDown,
    Home,
    End,
    ShiftLeft,
    ShiftRight,
    ControlLeft,
    ControlRight,
    AltLeft,
    AltRight,
    SuperLeft,
    SuperRight,
    /// `[` (M21 21.77).
    BracketLeft,
    /// `]`.
    BracketRight,
    /// `\`.
    Backslash,
    /// The keypad's Enter.
    NumpadEnter,
}

impl KeyCode {
    /// The modifier this key acts as, if any.
    pub fn modifier(self) -> Option<Modifier> {
        match self {
            Self::ShiftLeft | Self::ShiftRight => Some(Modifier::Shift),
            Self::ControlLeft | Self::ControlRight => Some(Modifier::Control),
            Self::AltLeft | Self::AltRight => Some(Modifier::Alt),
            Self::SuperLeft | Self::SuperRight => Some(Modifier::Super),
            _ => None,
        }
    }
}

/// A mouse button.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Reflect,
)]
pub enum MouseButton {
    /// Primary button.
    Left,
    /// Secondary button.
    Right,
    /// Wheel button.
    Middle,
    /// Back side button.
    Back,
    /// Forward side button.
    Forward,
}

/// A modifier, satisfied by either side's key.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Reflect,
)]
pub enum Modifier {
    /// Either Shift.
    Shift,
    /// Either Control.
    Control,
    /// Either Alt / Option.
    Alt,
    /// Either Super / Command.
    Super,
}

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

    /// Checks that `value` is finite and in the axis's range; the error says why not.
    pub fn check(self, value: f32) -> Result<(), String> {
        let range = match self.is_trigger() {
            true => 0.0..=1.0,
            false => -1.0..=1.0,
        };
        match range.contains(&value) {
            true => Ok(()),
            false => Err(format!(
                "{self:?} value {value} must be in {}..={}",
                range.start(),
                range.end()
            )),
        }
    }
}

/// How the OS cursor behaves over the game's window (M21 21.109; Godot's `Input.mouse_mode`,
/// Unreal's `SetShowMouseCursor` with the viewport's mouse lock and capture). Scripts set it
/// through `Command::SetCursorMode`; the play world holds it as a resource and the windowed
/// player applies it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, Reflect)]
pub enum CursorMode {
    /// Shown and free (Godot's `MOUSE_MODE_VISIBLE`).
    #[default]
    Visible,
    /// Hidden while over the window, still free (`MOUSE_MODE_HIDDEN`).
    Hidden,
    /// Hidden and held in the window; only relative `MouseMotion` moves (`MOUSE_MODE_CAPTURED`,
    /// Unreal's game-only input with the cursor locked).
    Captured,
    /// Shown and kept inside the window (`MOUSE_MODE_CONFINED`, Unreal's `LockAlways`).
    Confined,
    /// Hidden and kept inside the window (`MOUSE_MODE_CONFINED_HIDDEN`).
    ConfinedHidden,
}

impl CursorMode {
    /// Whether the cursor shows.
    pub fn visible(self) -> bool {
        matches!(self, Self::Visible | Self::Confined)
    }
}
