//! Input events: device events and direct action values.

pub use concordia_script_protocol::input::InputEvent;

/// The tick's device events in order (no text, rays or forced action values); a play-world
/// resource published by `input.sample`, delivered to `InputListener`s and recorded by replays.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DeviceEvents(pub Vec<InputEvent>);
