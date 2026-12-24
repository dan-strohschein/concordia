//! Input for gameplay (M21 21.28, shared with the guest SDK in 21.34): the device vocabulary,
//! input events, action values and trigger events, `InputListener` and the messages it hears,
//! and the per-tick mirrors `InputActions`, `InputButton`, `InputDevices` and `ScreenView`.
//! `concordia-input` samples and delivers them; modules read them as components.

mod device;
mod event;
mod listener;
mod state;

pub use device::{CursorMode, GamepadAxis, GamepadButton, KeyCode, Modifier, MouseButton};
pub use event::{
    ActionEvent, ActionKind, ActionState, ActionValue, EditKey, InputEvent, MAX_INSERT_BYTES,
    TextInput, TriggerEvent,
};
pub use listener::{ConsumeRule, DeviceFilter, InputListener, InputMessage, ListenerStage};
pub use state::{GamepadState, InputActions, InputButton, InputDevices, ScreenView};
