//! Collision layers (0..=15) and masks, and per-object collision groups (M21 21.95).

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// A collision layer, 0..=15 (validated by [`PhysicsLayer::new`] and by the runtime).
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
#[serde(transparent)]
pub struct PhysicsLayer(pub u8);

impl PhysicsLayer {
    /// Number of layers.
    pub const COUNT: u8 = 16;

    /// The layer, if below [`Self::COUNT`].
    pub fn new(layer: u8) -> Option<Self> {
        (layer < Self::COUNT).then_some(Self(layer))
    }

    /// The index, if valid.
    pub fn index(self) -> Option<u8> {
        (self.0 < Self::COUNT).then_some(self.0)
    }
}

/// A set of layers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LayerMask(pub u16);

impl LayerMask {
    /// Every layer.
    pub const ALL: Self = Self(u16::MAX);
    /// No layer.
    pub const NONE: Self = Self(0);

    /// The mask with `layer` added.
    pub fn with(self, layer: PhysicsLayer) -> Self {
        Self(self.0 | bit(layer))
    }

    /// The mask with `layer` removed.
    pub fn without(self, layer: PhysicsLayer) -> Self {
        Self(self.0 & !bit(layer))
    }

    /// True if `layer` is in the mask.
    pub fn contains(self, layer: PhysicsLayer) -> bool {
        self.0 & bit(layer) != 0
    }
}

fn bit(layer: PhysicsLayer) -> u16 {
    layer.index().map_or(0, |i| 1 << i)
}

/// Per-object collision groups (M21 21.95, ADR-0528): the 32 groups an object is in and the 32
/// it scans. Two objects with groups interact when either's `mask` has a group of the other's
/// `member` (Godot's `CollisionObject3D` `collision_layer`/`collision_mask`; Unreal's one object
/// channel can't hold several). Applied on top of the layer pairs; no groups interacts with all.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Physics", default)]
#[serde(default, deny_unknown_fields)]
pub struct CollisionGroups {
    /// The groups the object is in, bit `n` for group `n`.
    pub member: u32,
    /// The groups it scans.
    pub mask: u32,
}

impl CollisionGroups {
    /// In every group, scanning every group (what an object without groups is).
    pub const ALL: Self = Self {
        member: u32::MAX,
        mask: u32::MAX,
    };

    /// True if objects with groups `a` and `b` (none: [`Self::ALL`]) interact.
    pub fn interact(a: Option<Self>, b: Option<Self>) -> bool {
        let (a, b) = (a.unwrap_or(Self::ALL), b.unwrap_or(Self::ALL));
        a.mask & b.member != 0 || b.mask & a.member != 0
    }
}
