//! Gameplay's navigation requests (M21 21.46): rebuilding navmeshes at run time, Unreal's
//! `UNavigationSystemV1::Build` (Godot's `NavigationRegion3D.bake_navigation_mesh`). The nav
//! module registers and serves them.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// A signal: rebuild navigation. Raised on a `NavMeshVolume`'s entity, that volume's navmesh is
/// rebuilt; on any other entity (the world context), every volume's. Every tile is rebuilt,
/// changed or not, within the nav module's per-tick tile budget, from the next tick; queries keep
/// the last navmesh until the new one is complete.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(signal, category = "Navigation", default)]
#[serde(default, deny_unknown_fields)]
pub struct RebuildNavigation {}
