//! Forming groups by place, and joining a group's path: pure functions for `steps/groups.rs`.

use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_nav::{NavAgentState, NavMesh};

use crate::corridor::{MAX_CORRIDOR, merge_end_moved, merge_start_shortcut};
use crate::steps::MAX_VISITED;

/// Splits `agents` into groups of at most `size`, each a compact patch: halved at the median of
/// the wider side until small enough. Ties go by id, so the order given never matters.
pub(crate) fn by_place(agents: &mut [(EntityId, Vec3)], size: u32) -> Vec<&mut [(EntityId, Vec3)]> {
    let groups = agents.len().div_ceil(size.max(1) as usize);
    if groups <= 1 {
        agents.sort_by_key(|(id, _)| *id);
        return if agents.is_empty() {
            Vec::new()
        } else {
            vec![agents]
        };
    }
    let (min, max) = agents.iter().fold(
        (Vec3::INFINITY, Vec3::NEG_INFINITY),
        |(min, max), (_, at)| (min.min(*at), max.max(*at)),
    );
    let wide = max - min;
    let along = |at: Vec3| if wide.x >= wide.z { at.x } else { at.z };
    // Whole groups go to each half, so few are left part-filled.
    let left = groups / 2;
    let middle = agents.len() * left / groups;
    agents.select_nth_unstable_by(middle, |a, b| {
        along(a.1).total_cmp(&along(b.1)).then(a.0.cmp(&b.0))
    });
    let (a, b) = agents.split_at_mut(middle);
    let mut out = by_place(a, size);
    out.extend(by_place(b, size));
    out
}

/// The middle of `places` (zero when there are none).
pub(crate) fn middle(places: impl Iterator<Item = Vec3>) -> Vec3 {
    let (sum, count) = places.fold((Vec3::ZERO, 0u32), |(sum, n), at| (sum + at, n + 1));
    sum / count.max(1) as f32
}

/// A member's way along its group's path: its corridor and where it ends.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Joined {
    pub corridor: Vec<u64>,
    pub end: Vec3,
}

/// How a member standing at `from` on polygon `poly` walks its group's planned `path` and ends
/// `place` beside its end. `None` when it can't reach the path by walking straight along the
/// surface (it must plan for itself).
pub(crate) fn join(
    mesh: &NavMesh,
    path: &NavAgentState,
    (from, poly): (Vec3, u64),
    place: Vec3,
) -> Option<Joined> {
    let (start, end) = (*path.waypoints.first()?, *path.waypoints.last()?);
    let corridor = match path.corridor.iter().rposition(|p| *p == poly) {
        Some(i) => path.corridor[i..].to_vec(),
        None => {
            let moved = mesh
                .move_along_surface(poly, from, start, MAX_VISITED)
                .ok()?;
            let meets = moved.visited.iter().any(|v| path.corridor.contains(v));
            meets.then(|| merge_start_shortcut(&path.corridor, &moved.visited))?
        }
    };
    let moved = mesh
        .move_along_surface(*corridor.last()?, end, end + place, MAX_VISITED)
        .ok()?;
    let corridor = merge_end_moved(&corridor, &moved.visited);
    let last = *corridor.last()?;
    if corridor.len() >= MAX_CORRIDOR || moved.visited.last() != Some(&last) {
        return None;
    }
    let height = mesh.poly_height(last, moved.position).ok().flatten();
    let end = Vec3::new(moved.position.x, height.unwrap_or(end.y), moved.position.z);
    Some(Joined { corridor, end })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(n: u64, x: f32, z: f32) -> (EntityId, Vec3) {
        let id = format!("018bcfe5-6800-7000-a424-{n:012x}").parse().unwrap();
        (id, Vec3::new(x, 0.0, z))
    }

    #[test]
    fn groups_are_compact_patches_whatever_the_order_given() {
        // A 20 × 10 field of agents 1 m apart in groups of at most 50: four patches, and halving
        // the wider side twice makes each 5 × 10.
        let field: Vec<_> = (0..200)
            .map(|i| agent(i, (i % 20) as f32, (i / 20) as f32))
            .collect();
        let groups = |mut agents: Vec<(EntityId, Vec3)>| -> Vec<Vec<(EntityId, Vec3)>> {
            by_place(&mut agents, 50)
                .into_iter()
                .map(|g| g.to_vec())
                .collect()
        };
        let made = groups(field.clone());
        assert_eq!(made.iter().map(Vec::len).collect::<Vec<_>>(), [50; 4]);
        for group in &made {
            let xs = group.iter().map(|(_, at)| at.x);
            let (min, max) = (xs.clone().fold(f32::MAX, f32::min), xs.fold(0.0, f32::max));
            assert!(max - min <= 4.0, "{min}..{max}");
        }
        assert_eq!(groups(field.into_iter().rev().collect()), made);
    }

    #[test]
    fn a_group_never_exceeds_its_size() {
        for (n, size, want) in [
            (0, 5, 0),
            (1, 5, 1),
            (5, 5, 1),
            (6, 5, 2),
            (101, 10, 11),
            (3, 0, 3),
        ] {
            let mut agents: Vec<_> = (0..n).map(|i| agent(i, i as f32, 0.0)).collect();
            let groups = by_place(&mut agents, size);
            assert_eq!(groups.len(), want, "{n} by {size}");
            assert!(
                groups
                    .iter()
                    .all(|g| g.len() <= size.max(1) as usize && !g.is_empty())
            );
        }
    }
}
