//! Navigation → `concordia-nav` (via interchange): `NavigationRegion3D` → a volume holding its
//! baked polygons as they are (M21 21.100), or, unbaked, rebuilt by Recast from the static
//! colliders (D9), `NavigationObstacle3D` that
//! affects the navmesh → a blocked area, `NavigationAgent3D` → an agent on the body it moves.

use std::collections::BTreeSet;

use concordia_interchange::{
    IxComponent, IxNavAgent, IxNavArea, IxNavBaked, IxNavVolume, ReportCategory, Severity,
};

use super::res::Res;
use crate::map::mappers::{boolean, float};
use crate::map::registry::NodeMapper;
use crate::map::view::{MappedNode, NodeView};
use crate::text::GodotVariant;

const C: ReportCategory = ReportCategory::Navigation;

/// `NavigationMesh` properties the volume takes, with Godot 4.7's defaults.
const MESH_DEFAULTS: [(&str, f64); 7] = [
    ("agent_radius", 0.5),
    ("agent_height", 1.5),
    ("agent_max_climb", 0.25),
    ("agent_max_slope", 45.0),
    ("cell_size", 0.25),
    ("cell_height", 0.25),
    ("edge_max_error", 1.3),
];

/// `NavigationMesh` properties read for the volume's bounds.
const MESH_BOUNDS: [&str; 2] = ["vertices", "polygons"];

/// Maps `NavigationRegion3D`.
pub(crate) struct NavRegion;

impl NodeMapper for NavRegion {
    fn name(&self) -> &'static str {
        "nav_region"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let travel_cost = float(node, out, C, "travel_cost", 1.0);
        if node.get("enter_cost").is_some() {
            out.reject(
                C,
                "enter_cost",
                "the engine's navmesh has travel costs only; entering the region is free",
            );
        }
        let Some(mesh) = Res::of_node(node, "navigation_mesh") else {
            let why = match node.get("navigation_mesh") {
                None => "the region has no navigation mesh, so no volume is built".to_owned(),
                Some(_) => "the navigation mesh does not resolve; no volume is built".to_owned(),
            };
            out.reject(C, "navigation_mesh", why);
            return;
        };
        let [r, h, climb, slope, cell, cell_h, edge] = MESH_DEFAULTS.map(|(k, d)| mesh.float(k, d));
        let baked = baked(&mesh, out);
        let half_extents = bounds(&mesh, h, baked.is_some(), out);
        let read: BTreeSet<&str> = MESH_DEFAULTS
            .iter()
            .map(|(k, _)| *k)
            .chain(MESH_BOUNDS)
            .collect();
        mesh.keep_unread(
            &read,
            "navigation_mesh",
            C,
            &|_| {
                (
                    Severity::Dropped,
                    "this NavigationMesh setting has no Recast build setting in the engine"
                        .to_owned(),
                )
            },
            out,
        );
        out.components.push(IxComponent::NavVolume(IxNavVolume {
            half_extents,
            agent_radius: r,
            agent_height: h,
            agent_max_climb: climb,
            agent_max_slope_deg: slope,
            cell_size: cell,
            cell_height: cell_h,
            edge_max_error: edge,
            travel_cost,
            baked,
        }));
    }
}

/// The navmesh's baked polygons (M21 21.100; Godot uses them as they are, Unreal's static
/// navmesh): `None` when it has none, or when they don't hold together (reported).
fn baked(mesh: &Res<'_>, out: &mut MappedNode) -> Option<IxNavBaked> {
    let Some(GodotVariant::PackedVector3Array(vertices)) = mesh.get("vertices") else {
        return None;
    };
    let polygons: Option<Vec<Vec<u32>>> = match mesh.get("polygons") {
        Some(GodotVariant::Array(items)) => items.iter().map(polygon).collect(),
        _ => None,
    };
    let polygons = polygons.filter(|p| {
        !vertices.is_empty()
            && !p.is_empty()
            && p.iter()
                .all(|q| q.len() >= 3 && q.iter().all(|i| (*i as usize) < vertices.len()))
    });
    let Some(polygons) = polygons else {
        out.reject(
            C,
            "navigation_mesh/polygons",
            "the baked polygons don't name 3 or more of its vertices each; Recast rebuilds the \
             navmesh from the static colliders inside the volume (D9) instead",
        );
        return None;
    };
    out.note(
        Severity::Info,
        C,
        "navigation_mesh",
        "navigation_mesh",
        format!(
            "the {} baked polygons are the navmesh as they are (Unreal's static navmesh, never \
             rebuilt from the colliders), as Godot uses them",
            polygons.len()
        ),
    );
    Some(IxNavBaked {
        vertices: vertices.clone(),
        polygons,
    })
}

/// One `PackedInt32Array` polygon's vertex indices (`None` if any is negative).
fn polygon(item: &GodotVariant) -> Option<Vec<u32>> {
    match item {
        GodotVariant::PackedInt32Array(v) => v.iter().map(|i| u32::try_from(*i).ok()).collect(),
        _ => None,
    }
}

/// Half extents of a box about the node holding the navmesh's vertices, plus the agent's
/// height above them (the engine's volume is centred on its entity); `baked` polygons are the
/// navmesh whatever the box.
fn bounds(mesh: &Res<'_>, agent_height: f64, baked: bool, out: &mut MappedNode) -> [f64; 3] {
    let vertices = match mesh.get("vertices") {
        Some(GodotVariant::PackedVector3Array(v)) if !v.is_empty() => v.as_slice(),
        _ => {
            out.note(
                Severity::Approximated,
                C,
                "navigation_mesh",
                "navigation_mesh",
                "the navigation mesh is not baked (Godot has none until a script bakes or sets \
                 one; a script may set its polygons as NavMeshVolume.baked): Recast builds it \
                 from the static colliders inside the volume (D9), with the same agent and cell \
                 sizes",
            );
            out.note(
                Severity::Approximated,
                C,
                "navigation_mesh/vertices",
                "navmesh_bounds",
                "the navigation mesh is not baked, so the volume is the engine's default size",
            );
            return [50.0, 10.0, 50.0];
        }
    };
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for v in vertices {
        for i in 0..3 {
            lo[i] = lo[i].min(v[i]);
            hi[i] = hi[i].max(v[i]);
        }
    }
    let reach = |i: usize| lo[i].abs().max(hi[i].abs());
    let half = [reach(0), reach(1) + agent_height, reach(2)];
    if !baked && (0..3).any(|i| (lo[i] + hi[i]).abs() > 1e-9) {
        out.note(
            Severity::Approximated,
            C,
            "navigation_mesh/vertices",
            "navmesh_bounds",
            format!(
                "the navmesh spans {lo:?}..{hi:?} about the region; the engine's volume is centred \
                 on its entity, so it covers ±{half:?} and may take in more ground"
            ),
        );
    }
    half
}

/// Maps `NavigationObstacle3D`: one that affects the navmesh blocks its footprint.
pub(crate) struct NavObstacle;

impl NodeMapper for NavObstacle {
    fn name(&self) -> &'static str {
        "nav_obstacle"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let height = float(node, out, C, "height", 1.0);
        let affects = boolean(node, out, C, "affect_navigation_mesh", false);
        let avoidance = boolean(node, out, C, "avoidance_enabled", true);
        if avoidance && (node.get("radius").is_some() || !affects) {
            out.note(
                Severity::Dropped,
                C,
                "avoidance_enabled",
                "avoidance",
                "the engine has no avoidance obstacles (agents avoid each other only); the \
                 obstacle's radius and velocity are kept in provenance",
            );
        }
        if !affects {
            return;
        }
        let Some(half) = footprint(node, height) else {
            out.reject(
                C,
                "vertices",
                "an obstacle affects the navmesh through its vertices; it has none",
            );
            return;
        };
        if node.get("carve_navigation_mesh").is_some() {
            out.note(
                Severity::Approximated,
                C,
                "carve_navigation_mesh",
                "carve_navigation_mesh",
                "blocked areas are always eroded by the agent radius in the engine",
            );
        }
        out.components.push(IxComponent::NavArea(IxNavArea {
            half_extents: half,
            cost: None,
        }));
    }
}

/// Half extents of the obstacle's outline (x, z) and its height (y) about the node.
fn footprint(node: &NodeView<'_>, height: f64) -> Option<[f64; 3]> {
    let Some(GodotVariant::PackedVector3Array(v)) = node.get("vertices") else {
        return None;
    };
    let reach = |i: usize| v.iter().map(|p| p[i].abs()).fold(0.0, f64::max);
    (!v.is_empty()).then(|| [reach(0), height, reach(2)])
}

/// `NavigationAgent3D` properties with Godot 4.7's defaults, in `IxNavAgent` order.
const AGENT_DEFAULTS: [(&str, f64); 6] = [
    ("radius", 0.5),
    ("height", 1.0),
    ("max_speed", 10.0),
    ("path_desired_distance", 1.0),
    ("target_desired_distance", 1.0),
    ("path_max_distance", 5.0),
];

/// Maps `NavigationAgent3D` onto the body it moves (its `CharacterBody3D` parent), else itself.
pub(crate) struct NavAgentMapper;

impl NodeMapper for NavAgentMapper {
    fn name(&self) -> &'static str {
        "nav_agent"
    }

    fn map(&self, node: &NodeView<'_>, out: &mut MappedNode) {
        let [
            radius,
            height,
            max_speed,
            path_desired,
            target_desired,
            path_max,
        ] = AGENT_DEFAULTS.map(|(k, d)| float(node, out, C, k, d));
        if node.get("target_position").is_some() {
            out.rejected.push("target_position".to_owned());
            out.note(
                Severity::NeedsAgent,
                C,
                "target_position",
                "target_position",
                "a Godot agent moves only when a script follows get_next_path_position(); the \
                 engine's NavAgent walks its character controller to NavAgent.target, so the \
                 translated script sets it",
            );
        }
        avoidance(node, out);
        let agent = IxComponent::NavAgent(IxNavAgent {
            radius,
            height,
            max_speed,
            path_desired_distance: path_desired,
            target_desired_distance: target_desired,
            path_max_distance: path_max,
        });
        // The engine's agent drives the character controller on its own entity.
        match node.parent_type {
            Some(t) if node.ctx.is_a(t, "CharacterBody3D") => out.parent_components.push(agent),
            _ => out.components.push(agent),
        }
    }
}

/// `avoidance_enabled` and `debug_enabled` (M21 21.111), read and reported: Godot's avoidance
/// only offers a safe velocity through `velocity_computed` to a script that sets `velocity`, so
/// it moves nothing by itself; the engine's twin, `CrowdAgent`, steers the agent itself, so it
/// is left for a translated script that uses the safe velocity to add.
fn avoidance(node: &NodeView<'_>, out: &mut MappedNode) {
    if boolean(node, out, C, "avoidance_enabled", false) {
        out.note(
            Severity::Info,
            C,
            "avoidance_enabled",
            "avoidance_enabled",
            "Godot's avoidance only hands a script that sets velocity a safe one \
             (velocity_computed); the engine's CrowdAgent steers the agent itself, so it is not \
             added: a translated script that follows velocity_computed adds a CrowdAgent",
        );
    }
    if boolean(node, out, C, "debug_enabled", false) {
        out.note(
            Severity::Info,
            C,
            "debug_enabled",
            "debug_enabled",
            "the agent's path draws in the engine's navigation debug layer",
        );
    }
}
