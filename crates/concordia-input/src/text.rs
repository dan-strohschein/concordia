//! Typed text: what a text field receives (M2 phase 2.7b.3). Insertions and editing commands
//! queue as `InputEvent::Text`, come out of sampling as the tick's [`TypedText`], and replays
//! record them, so typing replays exactly.

pub use concordia_script_protocol::input::{EditKey, MAX_INSERT_BYTES, TextInput};

/// The text typed this tick, in order; a play-world resource published by `input.sample`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TypedText(pub Vec<TextInput>);
