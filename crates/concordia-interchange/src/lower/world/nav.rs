//! Navigation → `concordia-nav`: build volumes (with a cost area for a dear region), areas and
//! agents.

use concordia_core::math::Vec3;
use concordia_nav::{NavAgent, NavArea, NavAreaKind, NavBakedMesh, NavMeshVolume};

use super::super::ctx::Ctx;
use super::super::entity::{Lowered, named};
use crate::model::{IxNavAgent, IxNavArea, IxNavVolume};
use crate::report::{ReportCategory, SourceRef};

const C: ReportCategory = ReportCategory::Navigation;

fn vec3(v: [f64; 3]) -> Vec3 {
    Vec3::new(v[0] as f32, v[1] as f32, v[2] as f32)
}

/// A build volume, plus a cost area over it when travel costs more than 1.
pub(crate) fn volume(v: &IxNavVolume, at: &SourceRef, ctx: &mut Ctx<'_>) -> Lowered {
    let half = vec3(v.half_extents.map(|e| e.abs()));
    let volume = NavMeshVolume {
        half_extents: half,
        agent_radius: ctx.clamp(C, at, "agent_radius", v.agent_radius, (0.0, 50.0)),
        agent_height: ctx.clamp(C, at, "agent_height", v.agent_height, (0.1, 100.0)),
        agent_max_climb: ctx.clamp(C, at, "agent_max_climb", v.agent_max_climb, (0.0, 10.0)),
        agent_max_slope_deg: ctx.clamp(
            C,
            at,
            "agent_max_slope",
            v.agent_max_slope_deg,
            (1.0, 89.0),
        ),
        cell_size: ctx.clamp(C, at, "cell_size", v.cell_size, (0.01, 10.0)),
        cell_height: ctx.clamp(C, at, "cell_height", v.cell_height, (0.01, 10.0)),
        edge_max_error: ctx.clamp(C, at, "edge_max_error", v.edge_max_error, (0.0, 3.0)),
        baked: v.baked.as_ref().map(|b| NavBakedMesh {
            vertices: b.vertices.iter().map(|p| vec3(*p)).collect(),
            polygons: b.polygons.clone(),
        }),
        ..NavMeshVolume::default()
    };
    let mut out = vec![named(volume)];
    if v.travel_cost > 1.0 {
        let cost = ctx.clamp(C, at, "travel_cost", v.travel_cost, (1.0, 1000.0));
        out.push(named(NavArea {
            half_extents: half,
            kind: NavAreaKind::Cost { cost },
        }));
    }
    Lowered::Mapped(out)
}

/// A blocked or costed area.
pub(crate) fn area(a: &IxNavArea, at: &SourceRef, ctx: &mut Ctx<'_>) -> Lowered {
    let kind = match a.cost {
        None => NavAreaKind::Blocked,
        Some(c) => NavAreaKind::Cost {
            cost: ctx.clamp(C, at, "cost", c, (1.0, 1000.0)),
        },
    };
    Lowered::Mapped(vec![named(NavArea {
        half_extents: vec3(a.half_extents.map(|e| e.abs())),
        kind,
    })])
}

/// An agent without a target (scripts set it).
pub(crate) fn agent(a: &IxNavAgent, at: &SourceRef, ctx: &mut Ctx<'_>) -> Lowered {
    let mut positive = |field: &str, v: f64| ctx.clamp(C, at, field, v, (1e-3, 1e4));
    Lowered::Mapped(vec![named(NavAgent {
        target: None,
        max_speed: positive("max_speed", a.max_speed),
        radius: positive("radius", a.radius),
        height: positive("height", a.height),
        path_desired_distance: positive("path_desired_distance", a.path_desired_distance),
        target_desired_distance: positive("target_desired_distance", a.target_desired_distance),
        path_max_distance: positive("path_max_distance", a.path_max_distance),
        volume: None,
    })])
}
