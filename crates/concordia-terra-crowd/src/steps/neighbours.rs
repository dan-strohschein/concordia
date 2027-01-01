//! `crowd.neighbours`: the nearest agents and characters in range.

use concordia_core::id::EntityId;
use concordia_nav::CrowdAgent;
use concordia_terra::{SystemCtx, View};

use super::*;
use crate::grid::{CrowdGrid, GridEntry};
use crate::state::{CrowdState, MAX_NEIGHBOURS};
use crate::steer::flat;

/// `crowd.neighbours`: everyone in range, overlapping in height, nearest first (ties by id).
pub(crate) fn neighbours_step(view: &mut View<'_>, ctx: &SystemCtx<'_>) {
    let grid = view.resource::<CrowdGrid>().cloned().unwrap_or_default();
    let Ok(query) = view.query::<(&CrowdAgent, &mut CrowdState)>() else {
        return;
    };
    query.par_for_each(ctx.jobs, CHUNK, |id, (tuning, state)| {
        state.neighbours.clear();
        if let Some(me) = grid.get(id) {
            let near = nearest(&grid, me, tuning.collision_query_range);
            state
                .neighbours
                .extend(near.into_iter().flatten().map(|(_, id)| id));
        }
    });
}

/// DetourCrowd's `getNeighbours`, taking everything in range rather than the grid's first 32:
/// each with its distance squared, nearest first, then empty places.
fn nearest(
    grid: &CrowdGrid,
    me: &GridEntry,
    range: f32,
) -> [Option<(f32, EntityId)>; MAX_NEIGHBOURS] {
    let mut found = [None; MAX_NEIGHBOURS];
    for o in grid.around(me.position, range) {
        let d2 = flat(me.position - o.position).length_squared();
        let level = (me.position.y - o.position.y).abs() < (me.height + o.height) * 0.5;
        if d2 <= range * range && level && o.id != me.id {
            keep_nearest(&mut found, (d2, o.id));
        }
    }
    found
}

/// Puts `new` in its place in `found` (ties by id); the last one falls out of a full list.
fn keep_nearest(found: &mut [Option<(f32, EntityId)>], new: (f32, EntityId)) {
    let after = |held: &Option<(f32, EntityId)>| {
        held.is_none_or(|(d2, id)| new.0.total_cmp(&d2).then(new.1.cmp(&id)).is_lt())
    };
    if let Some(at) = found.iter().position(after) {
        found[at..].rotate_right(1);
        found[at] = Some(new);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u64) -> EntityId {
        format!("018bcfe5-6800-7000-a424-{n:012x}").parse().unwrap()
    }

    fn entry(n: u64, x: f32, y: f32) -> GridEntry {
        GridEntry {
            id: id(n),
            position: Vec3::new(x, y, 0.0),
            radius: 0.25,
            height: 1.8,
            velocity: Vec3::ZERO,
            desired_velocity: Vec3::ZERO,
            solid: false,
            crowd: true,
        }
    }

    #[test]
    fn neighbours_are_the_nearest_six_by_distance_then_id() {
        // Ten others around agent 1 at x = 0: 9 and 8 at 0.5 m (a tie, so 8 first), then 0.8, 1.0,
        // 1.2, 1.5 and 2.0 m; 7 at 3.0 m is seventh; 20 is out of the 3.6 m range; 21 is 1 m
        // away but 1.9 m up (not overlapping: |Δy| ≥ 1.8). The nearest six, by (distance², id).
        let me = entry(1, 0.0, 0.0);
        let others = [
            entry(2, 2.0, 0.0),
            entry(3, -1.5, 0.0),
            entry(4, 1.2, 0.0),
            entry(5, -1.0, 0.0),
            entry(6, 0.8, 0.0),
            entry(7, 3.0, 0.0),
            entry(8, -0.5, 0.0),
            entry(9, 0.5, 0.0),
            entry(20, 3.7, 0.0),
            entry(21, 1.0, 1.9),
        ];
        let grid = CrowdGrid::new([&[me][..], &others].concat(), 3.6);
        let want: Vec<EntityId> = [8, 9, 6, 5, 4, 3].into_iter().map(id).collect();
        let found = nearest(&grid, &me, 3.6).into_iter().flatten();
        assert!(found.map(|(_, id)| id).eq(want));
    }
}
