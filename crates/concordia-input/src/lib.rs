//! Input actions and bindings (`.input.ron`), deterministic per-tick sampling, pointer rays and `input.inject`.
//!
//! Raw device events become [`InputEvent`]s queued for a tick; [`InputSampler::sample`] turns them into
//! per-action [`ActionStates`] once per fixed tick, so headless runs and injected input are deterministic.

mod actions;
mod consumed;
mod device;
mod devices;
mod edits;
mod error;
mod event;
mod gamepad;
mod listener;
mod map;
mod module;
mod pads;
mod pointer;
mod sampler;
mod screen;
mod text;
mod trigger;
mod value;

pub use actions::{ACTIONS, InputActions, InputButton, mirror_action};
pub use consumed::ConsumedActions;
pub use device::{CursorMode, KeyCode, Modifier, MouseButton};
pub use devices::{GamepadState, InputDevices};
pub use edits::{InputMapLayers, MAP_EDITS_SYSTEM};
pub use error::InputError;
pub use event::{DeviceEvents, InputEvent};
pub use gamepad::{
    AxisSide, DEFAULT_DEAD_ZONE, GamepadAxis, GamepadButton, GamepadStick, apply_dead_zone,
    apply_radial_dead_zone, is_valid_dead_zone,
};
pub use listener::{ConsumeRule, DeviceFilter, InputListener, InputMessage, ListenerStage};
pub use map::{ActionDef, ActionKind, Binding, InputMap, engine_action_name};
pub use module::{
    InjectedEvent, InputCursorMode, InputCursorModeParams, InputCursorModeResult, InputInject,
    InputInjectParams, InputInjectResult, InputModule,
};
pub use pointer::pointer_ray;
pub use sampler::{InputSampler, tick_for_time};
pub use screen::{ScreenView, ViewLens};
pub use text::{EditKey, MAX_INSERT_BYTES, TextInput, TypedText};
pub use trigger::{ActionEvent, ActionTriggers, Trigger, TriggerEvent};
pub use value::{ActionState, ActionStates, ActionValue, InputFrame};
