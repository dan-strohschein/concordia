//! Audio buses (since 1.3): the project's mixer layout.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// One mixer bus.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxAudioBus {
    /// Unique name ("Master" is the root).
    pub name: String,
    /// Gain in decibels.
    #[serde(default)]
    pub volume_db: f64,
    /// Silenced.
    #[serde(default)]
    pub mute: bool,
    /// The bus it feeds (none: Master; Master itself has none).
    #[serde(default)]
    pub send: Option<String>,
}
