//! Timers and signal links (since 1.29, M21 21.25): a countdown on a node, and where a node's
//! signals go (Godot's scene connections) for translated handlers to bind to.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// A countdown timer (Godot's `Timer`; Unreal's `FTimerManager` timers).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxTimer {
    /// Seconds per countdown (> 0).
    pub wait_s: f64,
    /// Fires once, then stops; otherwise restarts each time it fires.
    #[serde(default)]
    pub one_shot: bool,
    /// Counts from the start of play; otherwise waits for a script to start it.
    #[serde(default)]
    pub autostart: bool,
}

/// One connection of a signal this node emits to a method of another node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxSignalLink {
    /// The source signal's name, e.g. `pressed`.
    pub signal: String,
    /// The receiving node, as a path of node names from this node (`.`, `..`, `../Door`).
    pub target: String,
    /// The receiver's handler, e.g. `_on_button_pressed`.
    pub method: String,
    /// Extra arguments passed after the signal's own, as source-language literals.
    #[serde(default)]
    pub binds: Vec<String>,
    /// Disconnects after the first delivery.
    #[serde(default)]
    pub one_shot: bool,
    /// Delivered at the end of the frame rather than immediately.
    #[serde(default)]
    pub deferred: bool,
}
