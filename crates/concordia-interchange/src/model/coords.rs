//! Declared coordinate systems: handedness, up, forward and units.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// A coordinate system. `forward` is the way cameras and lights look along.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxCoordSys {
    /// Right- or left-handed.
    pub handedness: Handedness,
    /// The up axis.
    pub up: Axis,
    /// The axis cameras and lights look along.
    pub forward: Axis,
    /// Metres per unit (0.01 for centimetres).
    pub meters_per_unit: f64,
}

/// Handedness of a coordinate system.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum Handedness {
    /// Right-handed.
    Right,
    /// Left-handed.
    Left,
}

/// A signed axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum Axis {
    /// +X.
    PosX,
    /// -X.
    NegX,
    /// +Y.
    PosY,
    /// -Y.
    NegY,
    /// +Z.
    PosZ,
    /// -Z.
    NegZ,
}

impl Axis {
    /// The axis as a unit vector.
    pub fn vector(self) -> [f64; 3] {
        match self {
            Self::PosX => [1.0, 0.0, 0.0],
            Self::NegX => [-1.0, 0.0, 0.0],
            Self::PosY => [0.0, 1.0, 0.0],
            Self::NegY => [0.0, -1.0, 0.0],
            Self::PosZ => [0.0, 0.0, 1.0],
            Self::NegZ => [0.0, 0.0, -1.0],
        }
    }
}

impl IxCoordSys {
    /// Engine space: right-handed, +Y up, cameras look down -Z, metres (glTF's convention).
    pub const ENGINE: Self = Self {
        handedness: Handedness::Right,
        up: Axis::PosY,
        forward: Axis::NegZ,
        meters_per_unit: 1.0,
    };

    /// Godot 4: the same as engine space.
    pub const GODOT: Self = Self::ENGINE;

    /// Unity: left-handed, +Y up, +Z forward, metres.
    pub const UNITY: Self = Self {
        handedness: Handedness::Left,
        up: Axis::PosY,
        forward: Axis::PosZ,
        meters_per_unit: 1.0,
    };

    /// Unreal: left-handed, +Z up, +X forward, centimetres.
    pub const UNREAL: Self = Self {
        handedness: Handedness::Left,
        up: Axis::PosZ,
        forward: Axis::PosX,
        meters_per_unit: 0.01,
    };
}

impl Default for IxCoordSys {
    fn default() -> Self {
        Self::ENGINE
    }
}

/// A local transform: translation, rotation and scale.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxTrs {
    /// Translation, in document units.
    pub translation: [f64; 3],
    /// Rotation quaternion as [x, y, z, w].
    pub rotation: [f64; 4],
    /// Per-axis scale.
    pub scale: [f64; 3],
}

impl IxTrs {
    /// No translation, rotation or scale.
    pub const IDENTITY: Self = Self {
        translation: [0.0; 3],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
    };
}

impl Default for IxTrs {
    fn default() -> Self {
        Self::IDENTITY
    }
}
