//! Engine types the module reads, writes, removes or receives, mirrored field for field.

use std::collections::BTreeMap;

use concordia_core::math::{Quat, Vec2, Vec3};
use concordia_reflect::Reflect;
use concordia_script_guest::EntityId;
use serde::{Deserialize, Serialize};

/// The engine's `Transform`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "Transform", default)]
pub struct Transform {
    /// Position.
    pub translation: Vec3,
    /// Orientation.
    pub rotation: Quat,
    /// Scale.
    pub scale: Vec3,
}

impl Default for Transform {
    fn default() -> Self {
        Self::yawed(Vec3::ZERO, 0.0)
    }
}

impl Transform {
    /// An unscaled transform at `at`, turned `yaw` radians about +y (Godot's `rotation.y`).
    pub fn yawed(at: Vec3, yaw: f64) -> Self {
        let half = yaw * 0.5;
        Self {
            translation: at,
            rotation: Quat::from_xyzw(
                0.0,
                concordia_script_guest::math::sin(half) as f32,
                0.0,
                concordia_script_guest::math::cos(half) as f32,
            ),
            scale: Vec3::ONE,
        }
    }
}

/// The engine's `ActionValue`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ActionValue")]
pub enum ActionValue {
    /// Button state.
    Button(bool),
    /// One axis.
    Axis1d(f32),
    /// Two axes.
    Axis2d(Vec2),
    /// A ray.
    Ray {
        /// Start point.
        origin: Vec3,
        /// Unit direction.
        direction: Vec3,
    },
}

/// The engine's `ActionState`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ActionState")]
pub struct ActionState {
    /// Held at the end of the tick.
    pub pressed: bool,
    /// Pressed during the tick.
    pub just_pressed: bool,
    /// Released during the tick.
    pub just_released: bool,
    /// The value.
    pub value: ActionValue,
}

/// The engine's `InputActions`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "InputActions", default)]
pub struct InputActions {
    /// Watched action names.
    pub watch: Vec<String>,
    /// Their states this tick.
    pub states: BTreeMap<String, ActionState>,
}

impl InputActions {
    /// Whether `action` is held (Godot's `Input.is_action_pressed`).
    pub fn pressed(&self, action: &str) -> bool {
        self.states.get(action).is_some_and(|s| s.pressed)
    }
}

/// The engine's `CharacterMotion`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "CharacterMotion", default)]
pub struct CharacterMotion {
    /// Meters per second.
    pub velocity: Vec3,
}

/// The engine's `Mobility`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "Mobility")]
pub enum Mobility {
    /// Watches it move.
    #[default]
    Auto,
    /// Moves once.
    Static,
    /// Moves often.
    Movable,
}

/// The engine's `MeshRenderer` (only ever removed: Godot's `hide()`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "MeshRenderer", default)]
pub struct MeshRenderer {
    /// The mesh (an asset reference).
    pub mesh: String,
    /// The material (an asset reference).
    pub material: String,
    /// Casts shadows.
    pub cast_shadows: bool,
    /// The shadow cache hint.
    pub mobility: Mobility,
}

/// The engine's `AudioEmitter`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "AudioEmitter", default)]
pub struct AudioEmitter {
    /// The cue (an asset reference).
    pub cue: String,
    /// Sounding: a one-shot cue plays each time this turns true.
    pub playing: bool,
    /// Extra volume in decibels.
    pub volume_db: f32,
    /// Pitch multiplier (1: as authored).
    pub pitch: f32,
    /// The bus it plays on instead of the cue's (none: the cue's).
    pub bus: Option<String>,
}

impl Default for AudioEmitter {
    fn default() -> Self {
        Self {
            cue: String::new(),
            playing: false,
            volume_db: 0.0,
            pitch: 1.0,
            bus: None,
        }
    }
}

/// The engine's `ContactBegan` signal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ContactBegan")]
pub struct ContactBegan {
    /// The other entity.
    pub other: EntityId,
    /// One of them is a sensor.
    pub sensor: bool,
}
