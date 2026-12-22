//! Project-wide settings beside the content: input actions, UI scaling and the source inventory
//! (since 1.2).

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// A named input action and what drives it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxInputAction {
    /// The action's name, as scripts use it.
    pub name: String,
    /// Analog inputs below this strength don't count (none: the engine's).
    #[serde(default)]
    pub deadzone: Option<f64>,
    /// Inputs that drive it (any of them).
    pub bindings: Vec<IxInputBinding>,
}

/// A device input.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum IxInputBinding {
    /// A physical key, by its UI Events `code` name ("KeyW", "Digit1", "ArrowUp", "Space").
    Key {
        /// The key's `code`.
        code: String,
        /// Modifiers that must be held.
        #[serde(default)]
        modifiers: Vec<IxModifier>,
    },
    /// A mouse button.
    MouseButton {
        /// The button.
        button: IxMouseButton,
        /// Modifiers that must be held.
        #[serde(default)]
        modifiers: Vec<IxModifier>,
    },
    /// A gamepad button, by its SDL game-controller index (A = 0).
    GamepadButton {
        /// The button index.
        button: u32,
    },
    /// A gamepad axis pushed one way, by its SDL game-controller index (left x = 0).
    GamepadAxis {
        /// The axis index.
        axis: u32,
        /// The direction: -1 or 1.
        direction: f64,
    },
}

/// A modifier key, either side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum IxModifier {
    /// Shift.
    Shift,
    /// Control.
    Control,
    /// Alt / Option.
    Alt,
    /// Super / Command / Meta.
    Super,
}

/// A mouse button.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum IxMouseButton {
    /// Primary.
    Left,
    /// Secondary.
    Right,
    /// Wheel.
    Middle,
    /// Back side button.
    Back,
    /// Forward side button.
    Forward,
    /// Wheel up one notch.
    WheelUp,
    /// Wheel down one notch.
    WheelDown,
}

/// How a UI designed at one size scales to the window.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxUiScaling {
    /// The size the UI was designed at, in pixels.
    pub canvas: [f64; 2],
    /// Whether it scales.
    pub stretch: IxStretch,
    /// How a scaled canvas keeps its shape.
    pub aspect: IxAspect,
    /// The colour space the UI blends in (since 1.65).
    #[serde(default, skip_serializing_if = "IxUiBlendSpace::is_linear")]
    pub blend_space: IxUiBlendSpace,
}

/// The colour space a UI blends in (since 1.65).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum IxUiBlendSpace {
    /// Linear colour.
    #[default]
    Linear,
    /// sRGB-encoded colour (gamma space).
    Srgb,
}

impl IxUiBlendSpace {
    /// Whether this is the default, [`Linear`](Self::Linear).
    pub fn is_linear(&self) -> bool {
        *self == Self::Linear
    }
}

/// Whether a UI canvas scales with the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum IxStretch {
    /// UI pixels are window pixels.
    Disabled,
    /// The canvas scales to the window.
    Scale,
}

/// How a scaled canvas keeps its shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum IxAspect {
    /// Stretched to fill.
    Ignore,
    /// Uniform, with bars.
    Keep,
    /// Uniform; taller windows show more height.
    KeepWidth,
    /// Uniform; wider windows show more width.
    KeepHeight,
    /// Uniform; every window shows more, no bars.
    Expand,
}

/// How many of one source type there are, and how they map.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxInventoryItem {
    /// What kind of thing it is.
    pub category: IxInventoryCategory,
    /// The source's type name, e.g. "MeshInstance3D" or "StandardMaterial3D".
    pub source_type: String,
    /// How many the source holds.
    pub count: u32,
    /// How the type maps.
    pub status: IxMapStatus,
}

/// What kind of thing an inventory item counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Reflect)]
pub enum IxInventoryCategory {
    /// Scene nodes.
    Node,
    /// Resources (materials, shapes, textures, data).
    Resource,
    /// Scripts.
    Script,
    /// Shaders.
    Shader,
    /// Asset files.
    Asset,
}

/// How a source type maps.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Reflect)]
pub enum IxMapStatus {
    /// Fully.
    Mapped,
    /// In part; the rest is reported.
    Partial,
    /// Not at all; reported.
    Unmapped,
}
