//! Input events and action values: what devices send, what actions hold and what happened to
//! an action this tick (Enhanced Input's `ETriggerEvent`).

use concordia_core::math::{Vec2, Vec3};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::device::{GamepadAxis, GamepadButton, KeyCode, MouseButton};

/// One input event, from the OS or injected through `input.inject`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum InputEvent {
    /// A key changed, or repeated while held (M21 21.109: `echo`; Unreal's `IE_Repeat`, Godot's
    /// `InputEvent.is_echo`).
    Key {
        /// The key.
        key: KeyCode,
        /// Down (true) or up.
        pressed: bool,
        /// A platform key repeat of a held key (`pressed` is then true); it changes no state.
        #[serde(default, skip_serializing_if = "is_false")]
        echo: bool,
    },
    /// A mouse button changed.
    MouseButton {
        /// The button.
        button: MouseButton,
        /// Down (true) or up.
        pressed: bool,
    },
    /// The pointer moved to a position in logical pixels (origin top-left of the viewport).
    PointerMove {
        /// X in logical pixels.
        x: f32,
        /// Y in logical pixels.
        y: f32,
    },
    /// The pointer as a world-space ray, from the camera the pointer is over.
    PointerRay {
        /// Start point.
        origin: Vec3,
        /// Direction (any non-zero length).
        direction: Vec3,
    },
    /// Relative mouse motion.
    MouseMotion {
        /// Horizontal motion.
        dx: f32,
        /// Vertical motion.
        dy: f32,
    },
    /// Scroll wheel or trackpad scroll.
    Scroll {
        /// Horizontal scroll.
        dx: f32,
        /// Vertical scroll.
        dy: f32,
    },
    /// A pinch (magnify) gesture on a trackpad or touch screen (M21 21.60; Godot's
    /// `InputEventMagnifyGesture`, Unreal's `EKeys::Gesture_Pinch`): `factor` above 1 zooms in,
    /// below 1 out; finite and positive, or `input.inject` refuses it.
    Magnify {
        /// The scale change since the last pinch event (1: none).
        factor: f32,
    },
    /// The viewport's size in logical pixels (window open, resize, scale change); it holds
    /// until the next.
    Viewport {
        /// Width in logical pixels.
        width: f32,
        /// Height in logical pixels.
        height: f32,
    },
    /// A gamepad button changed.
    GamepadButton {
        /// Which gamepad (stable while it stays connected).
        gamepad: u32,
        /// The button.
        button: GamepadButton,
        /// Down (true) or up.
        pressed: bool,
    },
    /// A gamepad axis moved (sticks -1..1, up and right positive; triggers 0..1); it holds until
    /// the next.
    GamepadAxis {
        /// Which gamepad.
        gamepad: u32,
        /// The axis.
        axis: GamepadAxis,
        /// The new raw value (dead zones apply when bindings read it).
        value: f32,
    },
    /// A gamepad was unplugged: its buttons release and its axes return to rest.
    GamepadDisconnected {
        /// Which gamepad.
        gamepad: u32,
    },
    /// Typed text or an editing command (text fields).
    Text(TextInput),
    /// Set an action's value directly, bypassing bindings (it holds until set again).
    Action {
        /// Action name.
        action: String,
        /// New value (must match the action's kind).
        value: ActionValue,
    },
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// The longest insertion, in bytes.
pub const MAX_INSERT_BYTES: usize = 4096;

/// An editing command.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum EditKey {
    /// One character back.
    Left,
    /// One character on.
    Right,
    /// The line above.
    Up,
    /// The line below.
    Down,
    /// The line's start.
    Home,
    /// The line's end.
    End,
    /// Delete back.
    Backspace,
    /// Delete on.
    Delete,
    /// Select everything.
    SelectAll,
    /// Copy the selection to the clipboard.
    Copy,
    /// Cut the selection to the clipboard.
    Cut,
    /// Insert the clipboard.
    Paste,
    /// Submit, or a new line when multi-line.
    Enter,
}

/// One piece of typed input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum TextInput {
    /// Text to insert (typed characters or a paste).
    Insert(String),
    /// An editing command; `select` extends the selection (Shift).
    Edit {
        /// The command.
        key: EditKey,
        /// Extend the selection instead of moving it.
        select: bool,
    },
}

impl TextInput {
    /// Checks an insertion: 1..=4096 bytes, no control characters but newline and tab.
    pub fn check(&self) -> Result<(), String> {
        let TextInput::Insert(text) = self else {
            return Ok(());
        };
        let printable = text
            .chars()
            .all(|c| !c.is_control() || c == '\n' || c == '\t');
        match (1..=MAX_INSERT_BYTES).contains(&text.len()) && printable {
            true => Ok(()),
            false => Err(format!(
                "typed text must be 1..={MAX_INSERT_BYTES} bytes without control characters \
                 (newline and tab allowed); got {} bytes",
                text.len()
            )),
        }
    }
}

/// What an action produces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum ActionKind {
    /// Pressed or not.
    Button,
    /// One value (keys give -1..1, scroll adds its delta).
    Axis1d,
    /// Two values (key axes are normalized; pointer is in logical pixels).
    Axis2d,
    /// A world-space ray (the pointer through the camera).
    Ray,
}

/// An action's value, shaped by its kind.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
pub enum ActionValue {
    /// Button state.
    Button(bool),
    /// One axis.
    Axis1d(f32),
    /// Two axes.
    Axis2d(Vec2),
    /// A world-space ray (the direction is normalized; zero before any ray arrives).
    Ray {
        /// Start point.
        origin: Vec3,
        /// Unit direction.
        direction: Vec3,
    },
}

impl ActionValue {
    /// The zero value of `kind`.
    pub fn zero(kind: ActionKind) -> Self {
        match kind {
            ActionKind::Button => Self::Button(false),
            ActionKind::Axis1d => Self::Axis1d(0.0),
            ActionKind::Axis2d => Self::Axis2d(Vec2::ZERO),
            ActionKind::Ray => Self::Ray {
                origin: Vec3::ZERO,
                direction: Vec3::ZERO,
            },
        }
    }

    /// The kind this value belongs to.
    pub fn kind(self) -> ActionKind {
        match self {
            Self::Button(_) => ActionKind::Button,
            Self::Axis1d(_) => ActionKind::Axis1d,
            Self::Axis2d(_) => ActionKind::Axis2d,
            Self::Ray { .. } => ActionKind::Ray,
        }
    }

    /// True for a pressed button, a non-zero axis or a ray.
    pub fn is_active(self) -> bool {
        match self {
            Self::Button(b) => b,
            Self::Axis1d(v) => v != 0.0,
            Self::Axis2d(v) => v != Vec2::ZERO,
            Self::Ray { direction, .. } => direction != Vec3::ZERO,
        }
    }
}

/// One action's state for the current tick.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ActionState {
    /// Active at the end of the tick.
    pub pressed: bool,
    /// Became active during this tick (even if released again within it).
    pub just_pressed: bool,
    /// Became inactive during this tick.
    pub just_released: bool,
    /// Value at the end of the tick.
    pub value: ActionValue,
}

/// What happened to an action this tick (Enhanced Input's `ETriggerEvent`).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Reflect,
)]
pub enum TriggerEvent {
    /// Evaluation began (the first tick off `None`).
    Started,
    /// Still being evaluated (e.g. a hold below its threshold).
    Ongoing,
    /// The trigger fired.
    Triggered,
    /// It stopped after firing.
    Completed,
    /// It stopped without firing.
    Canceled,
}

/// One action's trigger event this tick, with the action's value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ActionEvent {
    /// The action.
    pub action: String,
    /// What happened.
    pub trigger: TriggerEvent,
    /// The action's value this tick.
    pub value: ActionValue,
}
