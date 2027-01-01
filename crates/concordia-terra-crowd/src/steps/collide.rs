//! `crowd.collide`: Jacobi collision iterations.

use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_nav::NavAgent;
use concordia_terra::{SystemCtx, View};

use super::*;
use crate::collide::{Contact, ITERATIONS, displacement};
use crate::grid::CrowdGrid;
use crate::state::{CrowdState, MAX_NEIGHBOURS};

/// One agent while the crowd's collisions are resolved.
struct Body {
    id: EntityId,
    slot: usize,
    radius: f32,
    desired: Vec3,
    candidate: Vec3,
    /// A physics agent's pushes so far (a surface agent's stay zero).
    correction: Vec3,
    /// The slots of who it collides with, then empty places.
    contacts: [Option<u32>; MAX_NEIGHBOURS],
}

/// `crowd.collide`: Jacobi iterations, each reading only the previous iteration's candidates. Far
/// agents are pushed only when due; in between they are where the grid has them.
pub(crate) fn collide_step(view: &mut View<'_>, ctx: &SystemCtx<'_>) {
    let grid = view.resource::<CrowdGrid>().cloned().unwrap_or_default();
    let mut bodies = bodies(view, ctx, &grid);
    let mut places: Vec<Vec3> = grid.entries().iter().map(|e| e.position).collect();
    for _ in 0..ITERATIONS {
        for body in &bodies {
            places[body.slot] = body.candidate;
        }
        ctx.jobs.par_chunks_mut(&mut bodies, CHUNK, |_, part| {
            for body in part {
                push_apart(body, &places, &grid);
            }
        });
    }
    let mut pushed = vec![None; grid.entries().len()];
    for body in &bodies {
        pushed[body.slot] = Some((body.candidate, body.correction));
    }
    let Ok(query) = view.query::<(&NavAgent, &mut CrowdState)>() else {
        return;
    };
    query.par_for_each(ctx.jobs, CHUNK, |id, (_, state)| {
        if let Some((candidate, correction)) = grid.slot(id).and_then(|slot| pushed[slot]) {
            state.candidate = candidate;
            state.correction = correction;
        }
    });
}

/// Every due agent in the grid, with who it collides with.
fn bodies(view: &mut View<'_>, ctx: &SystemCtx<'_>, grid: &CrowdGrid) -> Vec<Body> {
    let Ok(query) = view.query::<(&NavAgent, &CrowdState)>() else {
        return Vec::new();
    };
    query.par_gather(ctx.jobs, CHUNK, |bodies, id, (agent, state)| {
        let Some(slot) = grid.slot(id) else { return };
        let physics = grid.entries()[slot].solid;
        bodies.push(Body {
            id,
            slot,
            radius: agent.radius,
            desired: state.desired_velocity,
            candidate: state.candidate,
            correction: state.correction,
            contacts: contacts(grid, &state.neighbours, physics),
        });
    })
}

/// One iteration's push for `body`, everyone standing at `places` (by slot).
fn push_apart(body: &mut Body, places: &[Vec3], grid: &CrowdGrid) {
    let physics = grid.entries()[body.slot].solid;
    let contacts = body.contacts.iter().flatten().map(|&slot| {
        let other = &grid.entries()[slot as usize];
        Contact {
            id: other.id,
            position: places[slot as usize],
            radius: other.radius,
            whole: !physics && other.solid,
        }
    });
    let push = displacement(body.id, body.candidate, body.radius, body.desired, contacts);
    body.candidate += push;
    if physics {
        body.correction += push;
    }
}

/// Who an agent collides with: a surface agent with everyone near (taking the whole push from a
/// solid), a physics agent only with other physics crowd agents (Jolt doesn't keep them apart).
fn contacts(
    grid: &CrowdGrid,
    neighbours: &[EntityId],
    physics: bool,
) -> [Option<u32>; MAX_NEIGHBOURS] {
    let collides = |slot: &usize| {
        let other = &grid.entries()[*slot];
        !physics || (other.crowd && other.solid)
    };
    let mut near = neighbours
        .iter()
        .filter_map(|n| grid.slot(*n))
        .filter(collides);
    std::array::from_fn(|_| near.next().map(|slot| slot as u32))
}
