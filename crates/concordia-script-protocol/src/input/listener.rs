//! Input events for gameplay (M21 21.28): what an `InputListener` hears each tick and what it
//! consumes. After Enhanced Input (mapping-context priority, `bConsumeInput`) and UMG's routing;
//! Godot's `_input` / `_unhandled_input` and `set_input_as_handled`. `concordia-input` delivers
//! them; scripts read them through the guest SDK.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::device::{GamepadButton, KeyCode, MouseButton};
use super::event::{ActionEvent, InputEvent, TriggerEvent};

/// One input event as gameplay hears it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum InputMessage {
    /// A device event (Godot's `InputEventKey`, `InputEventMouseButton`, …; Unreal's `InputKey`),
    /// with the actions whose bindings read it.
    Device {
        /// The event.
        event: InputEvent,
        /// Actions bound to it, in name order (Godot's `is_action`).
        actions: Vec<String>,
    },
    /// An action's trigger event (Enhanced Input's `ETriggerEvent`).
    Action(ActionEvent),
}

impl InputMessage {
    /// Whether this is a press of a button bound to `action`, not a key repeat (Godot's
    /// `is_action_pressed` with `allow_echo` false, its default).
    pub fn is_action_pressed(&self, action: &str) -> bool {
        self.is_action_pressed_or_echo(action) && !self.is_echo()
    }

    /// Whether this is a press or a key repeat of a button bound to `action` (Godot's
    /// `is_action_pressed(action, true)`).
    pub fn is_action_pressed_or_echo(&self, action: &str) -> bool {
        self.bound_to(action) && self.pressed() == Some(true)
    }

    /// Whether this is a platform key repeat of a held key (M21 21.109; Godot's `is_echo`,
    /// Unreal's `IE_Repeat`).
    pub fn is_echo(&self) -> bool {
        matches!(
            self,
            Self::Device {
                event: InputEvent::Key { echo: true, .. },
                ..
            }
        )
    }

    /// Whether this is a release of a button bound to `action` (Godot's `is_action_released`).
    pub fn is_action_released(&self, action: &str) -> bool {
        self.bound_to(action) && self.pressed() == Some(false)
    }

    /// Whether this device event is bound to `action` (Godot's `is_action`).
    pub fn bound_to(&self, action: &str) -> bool {
        matches!(self, Self::Device { actions, .. } if actions.iter().any(|a| a == action))
    }

    /// Down or up, for key and button events.
    pub fn pressed(&self) -> Option<bool> {
        match self {
            Self::Device {
                event:
                    InputEvent::Key { pressed, .. }
                    | InputEvent::MouseButton { pressed, .. }
                    | InputEvent::GamepadButton { pressed, .. },
                ..
            } => Some(*pressed),
            _ => None,
        }
    }

    /// A short readable name (Godot's `as_text`): the key, button or action and what happened.
    pub fn as_text(&self) -> String {
        match self {
            Self::Device { event, .. } => match event {
                InputEvent::Key { key, .. } => format!("{key:?}"),
                InputEvent::MouseButton { button, .. } => format!("Mouse {button:?}"),
                InputEvent::GamepadButton { button, .. } => format!("Gamepad {button:?}"),
                InputEvent::GamepadAxis { axis, value, .. } => format!("Gamepad {axis:?} {value}"),
                InputEvent::MouseMotion { dx, dy } => format!("Mouse motion {dx}, {dy}"),
                InputEvent::Scroll { dx, dy } => format!("Wheel {dx}, {dy}"),
                InputEvent::Magnify { factor } => format!("Pinch {factor}"),
                InputEvent::PointerMove { x, y } => format!("Pointer {x}, {y}"),
                other => format!("{other:?}"),
            },
            Self::Action(a) => format!("{} {:?}", a.action, a.trigger),
        }
    }

    /// The action of a trigger event.
    pub fn action_name(&self) -> Option<&str> {
        match self {
            Self::Action(a) => Some(&a.action),
            Self::Device { .. } => None,
        }
    }

    /// Whether this is a keyboard event.
    pub fn is_key(&self) -> bool {
        matches!(
            self,
            Self::Device {
                event: InputEvent::Key { .. },
                ..
            }
        )
    }

    /// Whether this is a pointer event: a button, move, motion or the wheel.
    pub fn is_pointer(&self) -> bool {
        matches!(
            self,
            Self::Device {
                event: InputEvent::MouseButton { .. }
                    | InputEvent::MouseMotion { .. }
                    | InputEvent::PointerMove { .. }
                    | InputEvent::Scroll { .. },
                ..
            }
        )
    }

    /// Whether this is a gamepad event.
    pub fn is_gamepad(&self) -> bool {
        matches!(
            self,
            Self::Device {
                event: InputEvent::GamepadButton { .. }
                    | InputEvent::GamepadAxis { .. }
                    | InputEvent::GamepadDisconnected { .. },
                ..
            }
        )
    }
}

/// When a listener hears input relative to the in-game UI.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Reflect,
)]
pub enum ListenerStage {
    /// Before the UI, hearing what it takes too (Godot's `_input`); it cannot stop the UI.
    BeforeUi,
    /// After the UI, without what the UI handled (gameplay; Godot's `_unhandled_input`).
    #[default]
    Gameplay,
}

/// Which device events a listener hears.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum DeviceFilter {
    /// Every device event.
    #[default]
    All,
    /// Keyboard events only (Godot's `_unhandled_key_input`).
    Keys,
    /// None: action trigger events only.
    None,
}

/// What a listener consumes of what it hears (Enhanced Input's `bConsumeInput`; Godot's
/// `set_input_as_handled`): later listeners don't hear it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum ConsumeRule {
    /// Everything it hears.
    All,
    /// An action's trigger events and the device events bound to it.
    Action(String),
    /// A key's events.
    Key(KeyCode),
    /// A mouse button's events.
    MouseButton(MouseButton),
    /// A gamepad button's events, on any pad.
    GamepadButton(GamepadButton),
    /// Every keyboard event.
    Keys,
    /// Every pointer event: buttons, moves, motion and the wheel.
    Pointer,
    /// Every gamepad event.
    Gamepad,
}

impl ConsumeRule {
    /// Whether this rule takes `message`.
    pub fn takes(&self, message: &InputMessage) -> bool {
        let device = |m: &InputMessage| match m {
            InputMessage::Device { event, .. } => Some(event.clone()),
            InputMessage::Action(_) => None,
        };
        match self {
            Self::All => true,
            Self::Action(name) => {
                message.action_name() == Some(name.as_str()) || message.bound_to(name)
            }
            Self::Key(k) => {
                matches!(device(message), Some(InputEvent::Key { key, .. }) if key == *k)
            }
            Self::MouseButton(b) => {
                matches!(device(message), Some(InputEvent::MouseButton { button, .. }) if button == *b)
            }
            Self::GamepadButton(b) => {
                matches!(device(message), Some(InputEvent::GamepadButton { button, .. }) if button == *b)
            }
            Self::Keys => message.is_key(),
            Self::Pointer => message.is_pointer(),
            Self::Gamepad => message.is_gamepad(),
        }
    }
}

/// An entity that hears input events (Godot's `_input` family; Unreal's input component with
/// its mapping contexts), filled by `input.actions` every tick.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Input", default)]
#[serde(deny_unknown_fields)]
pub struct InputListener {
    /// Before or after the UI.
    #[serde(default)]
    pub stage: ListenerStage,
    /// Higher hears first within its stage (ties: lowest entity id first).
    #[serde(default)]
    pub priority: i32,
    /// Which device events it hears.
    #[serde(default)]
    pub devices: DeviceFilter,
    /// Actions whose trigger events it hears.
    #[serde(default)]
    pub actions: Vec<String>,
    /// What it consumes of what it hears.
    #[serde(default)]
    pub consume: Vec<ConsumeRule>,
    /// This tick's events, in order (written by the engine).
    #[serde(default)]
    pub events: Vec<InputMessage>,
}

impl InputListener {
    /// Whether it hears `message`.
    pub fn hears(&self, message: &InputMessage) -> bool {
        match message {
            InputMessage::Action(a) => self.actions.contains(&a.action),
            InputMessage::Device { .. } => match self.devices {
                DeviceFilter::All => true,
                DeviceFilter::Keys => message.is_key(),
                DeviceFilter::None => false,
            },
        }
    }

    /// Whether it consumes `message` (one it heard).
    pub fn consumes(&self, message: &InputMessage) -> bool {
        self.consume.iter().any(|r| r.takes(message))
    }

    /// The trigger events of `action` it heard this tick.
    pub fn triggers_of<'a>(&'a self, action: &'a str) -> impl Iterator<Item = TriggerEvent> + 'a {
        self.events.iter().filter_map(move |m| match m {
            InputMessage::Action(a) if a.action == action => Some(a.trigger),
            _ => None,
        })
    }
}
