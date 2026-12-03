//! `RigInstance` (12.6b): the component that runs a rig on a skinned entity.

use std::collections::BTreeMap;

use concordia_assets::AssetRef;
use concordia_reflect::{Reflect, RegistryError, TypeRegistry};
use serde::{Deserialize, Serialize};

use crate::format::Value;

/// Where a rig's result goes (ADR-0262 item 6).
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Default,
    Serialize,
    Deserialize,
    Reflect,
)]
pub enum RigMode {
    /// Drawn only: `rig.present` writes `PresentedPose` (never hashed; gameplay can't read it).
    #[default]
    Presentation,
    /// Gameplay reads it: `rig.solve` writes the hashed `Pose` in `FrameEnd`.
    Simulation,
}

/// Runs `rig` on this entity's skeleton (its `Skinned` skin) after its animation, with these
/// control values and parameters, blended in by `weight`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Animation")]
#[serde(deny_unknown_fields)]
pub struct RigInstance {
    /// The rig (`asset:<id>` of a `.rig.ron`).
    pub rig: AssetRef,
    /// Presentation (default) or Simulation.
    #[serde(default)]
    pub mode: RigMode,
    /// Control values by name, in each control's space (unset controls keep their initial value).
    #[serde(default)]
    pub controls: BTreeMap<String, Value>,
    /// Parameter values by name (unset parameters keep their default).
    #[serde(default)]
    pub params: BTreeMap<String, Value>,
    /// How much of the solved pose replaces the input pose (0: none, 1: all).
    #[serde(default = "one")]
    #[reflect(range(min = 0.0, max = 1.0))]
    pub weight: f32,
}

fn one() -> f32 {
    1.0
}

impl RigInstance {
    /// `rig` in Presentation mode at full weight, with no values set.
    pub fn new(rig: AssetRef) -> Self {
        Self {
            rig,
            mode: RigMode::default(),
            controls: BTreeMap::new(),
            params: BTreeMap::new(),
            weight: 1.0,
        }
    }

    /// This instance in `mode`.
    #[must_use]
    pub fn with_mode(mut self, mode: RigMode) -> Self {
        self.mode = mode;
        self
    }

    /// Whether `rig.solve` (Simulation) runs it.
    pub fn is_simulation(&self) -> bool {
        self.mode == RigMode::Simulation
    }
}

/// Registers `RigInstance` (with `RigMode` and the rig's `Value`) and `RigClipPlayer`.
pub fn register_types(registry: &mut TypeRegistry) -> Result<(), RegistryError> {
    concordia_terra::register_component::<RigInstance>(registry)?;
    concordia_terra::register_component::<crate::engine::RigClipPlayer>(registry)
}
