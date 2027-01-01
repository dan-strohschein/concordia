//! `crowd.grid`: the snapshot of last tick's state.

use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_nav::{CrowdAgent, NavAgent};
use concordia_physics::{CharacterController, CharacterMotion};
use concordia_scene::builtin::Transform;
use concordia_terra::{QueryFilter, SystemCtx, View, With, Without};

use super::CHUNK;
use crate::grid::{CrowdGrid, GridEntry};
use crate::processors::standing;
use crate::state::CrowdState;

/// `crowd.grid`: the snapshot of last tick's state, and states for new crowd agents.
pub(crate) fn grid_step(view: &mut View<'_>, ctx: &SystemCtx<'_>) {
    let mut entries = agents::<Without<CharacterController>>(view, ctx, false);
    let bodies = agents::<With<CharacterController>>(view, ctx, true);
    let mut ids: Vec<EntityId> = bodies.iter().map(|e| e.id).collect();
    ids.sort_unstable();
    entries.extend(bodies);
    entries.extend(characters(view, &ids));
    give_states(view);
    let cell = widest_range(view, ctx);
    if let Ok(grid) = view.resource_mut::<CrowdGrid>() {
        let last = std::mem::take(grid);
        *grid = last.renewed(entries, if cell > 0.0 { cell } else { 1.0 });
    }
}

/// The entries of the crowd agents that pass `F`.
fn agents<F: QueryFilter>(view: &mut View<'_>, ctx: &SystemCtx<'_>, solid: bool) -> Vec<GridEntry> {
    type Agent<'a> = (&'a NavAgent, &'a Transform, &'a CrowdState);
    let Ok(query) = view.query_filtered::<Agent<'_>, (With<CrowdAgent>, F)>() else {
        return Vec::new();
    };
    query.par_gather(ctx.jobs, CHUNK, |entries, id, (agent, t, state)| {
        entries.push(GridEntry {
            id,
            position: t.translation,
            radius: agent.radius,
            height: agent.height,
            velocity: state.velocity,
            desired_velocity: state.desired_velocity,
            solid,
            crowd: true,
        });
    })
}

/// The entries of the characters not among `agents`, the sorted ids of those with a body (in id
/// order).
fn characters(view: &mut View<'_>, agents: &[EntityId]) -> Vec<GridEntry> {
    let mut out = Vec::new();
    if let Ok(query) = view.query::<(&CharacterController, &Transform)>() {
        query.for_each(|id, (c, t)| {
            if agents.binary_search(&id).is_err() {
                out.push(GridEntry {
                    id,
                    position: t.translation,
                    radius: c.radius,
                    height: c.height,
                    velocity: Vec3::ZERO,
                    desired_velocity: Vec3::ZERO,
                    solid: true,
                    crowd: false,
                });
            }
        });
    }
    out.sort_by_key(|e| e.id);
    let ids: Vec<EntityId> = out.iter().map(|e| e.id).collect();
    if let Ok(query) = view.query::<&CharacterMotion>() {
        query.for_each_of(&ids, |id, m| {
            if let Ok(i) = ids.binary_search(&id) {
                out[i].velocity = m.velocity;
            }
        });
    }
    out
}

/// The widest `collision_query_range` of any crowd agent (0 without one).
fn widest_range(view: &mut View<'_>, ctx: &SystemCtx<'_>) -> f32 {
    let Ok(query) = view.query::<&CrowdAgent>() else {
        return 0.0;
    };
    let rising = query.par_gather(ctx.jobs, CHUNK, |widest: &mut Vec<f32>, _, tuning| {
        let range = tuning.collision_query_range;
        if widest.last().is_none_or(|w| range > *w) {
            widest.push(range);
        }
    });
    rising.into_iter().fold(0.0, f32::max)
}

/// Queues a standing state for each crowd agent without one (it joins from the next tick).
pub(crate) fn give_states(view: &mut View<'_>) {
    let mut missing = Vec::new();
    type Agent<'a> = (&'a NavAgent, &'a CrowdAgent, &'a Transform);
    if let Ok(query) = view.query_filtered::<Agent<'_>, Without<CrowdState>>() {
        query.for_each(|id, (_, _, t)| missing.push((id, t.translation)));
    }
    if let Ok(commands) = view.commands() {
        for (id, at) in missing {
            commands.insert(id, standing(at));
        }
    }
}
