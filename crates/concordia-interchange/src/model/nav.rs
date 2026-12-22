//! Navigation (since 1.3): where navmeshes are built, areas that cost or block, and agents.

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// A navmesh built inside a box centred on the node, from the static colliders it holds, for
/// one agent size (lengths in document units).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxNavVolume {
    /// Half the box's size along each axis.
    pub half_extents: [f64; 3],
    /// Agent radius: walls are kept this far away.
    pub agent_radius: f64,
    /// Agent height: the clearance a walkable surface needs.
    pub agent_height: f64,
    /// Tallest step an agent climbs.
    pub agent_max_climb: f64,
    /// Steepest walkable slope, degrees.
    pub agent_max_slope_deg: f64,
    /// Voxel size on the ground plane.
    pub cell_size: f64,
    /// Voxel height.
    pub cell_height: f64,
    /// How far outlines may cut inside walls, in cells.
    pub edge_max_error: f64,
    /// Travel cost multiplier inside the volume (1: normal).
    #[serde(default = "one")]
    pub travel_cost: f64,
    /// The navmesh's own polygons, used as they are instead of a rebuild (since 1.68).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub baked: Option<IxNavBaked>,
}

/// A navmesh's baked polygons (since 1.68): vertices about the node (document units) and convex
/// polygons of 3 or more vertex indices each.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxNavBaked {
    /// The vertices.
    pub vertices: Vec<[f64; 3]>,
    /// The polygons, each its vertices' indices around its outline.
    pub polygons: Vec<Vec<u32>>,
}

fn one() -> f64 {
    1.0
}

/// A box (centred on the node, axis-aligned) whose walkable ground is blocked or costs more.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxNavArea {
    /// Half the box's size along each axis.
    pub half_extents: [f64; 3],
    /// Travel cost multiplier (≥ 1); none blocks the area.
    #[serde(default)]
    pub cost: Option<f64>,
}

/// An agent that walks navmesh paths (lengths in document units, speeds per second).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct IxNavAgent {
    /// Agent radius.
    pub radius: f64,
    /// Agent height.
    pub height: f64,
    /// Walking speed.
    pub max_speed: f64,
    /// A path corner counts as reached within this distance.
    pub path_desired_distance: f64,
    /// The target counts as reached within this distance.
    pub target_desired_distance: f64,
    /// Farther than this from its path, the agent plans again.
    pub path_max_distance: f64,
}
