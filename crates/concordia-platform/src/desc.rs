//! What a window is opened with (`[window]` in `concordia.toml`).

use std::num::NonZeroU32;

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// How to open a window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct WindowDesc {
    /// Title bar text.
    pub title: String,
    /// Width in logical pixels.
    pub width: NonZeroU32,
    /// Height in logical pixels.
    pub height: NonZeroU32,
    /// Whether the user can resize it.
    pub resizable: bool,
    /// Borderless fullscreen on the current display.
    #[serde(default)]
    pub fullscreen: bool,
}

impl Default for WindowDesc {
    fn default() -> Self {
        Self {
            title: "Concordia".into(),
            width: NonZeroU32::new(1280).expect("non-zero literal"),
            height: NonZeroU32::new(720).expect("non-zero literal"),
            resizable: true,
            fullscreen: false,
        }
    }
}
