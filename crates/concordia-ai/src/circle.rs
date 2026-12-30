//! Places around something (M23a 23a.3, ADR-0300): `TakePlace` shares out evenly spaced spots on a
//! circle, in the order the actors already stand around it, so nobody crosses to reach theirs.

use std::collections::BTreeMap;

use concordia_core::id::EntityId;
use concordia_core::math::{Vec3, portable};
use concordia_nav::{NavAgent, NavMeshes};
use concordia_reflect::Reflect;
use concordia_scene::builtin::Transform;
use concordia_terra::{Phase, Schedule, View, processor};
use serde::{Deserialize, Serialize};

use crate::agent::thinking;
use crate::engine::THINK;
use crate::query::{Level, on_circle};
use crate::{Agent, Brain};

/// The `ai.places` processor's name.
pub const PLACES: &str = "ai.places";

/// Shares of the radius tried, outermost first, until a spot is on the navmesh.
const PULL_IN: [f32; 4] = [1.0, 0.75, 0.5, 0.25];

/// A place an actor has on a circle.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Spot")]
pub struct Spot {
    /// The `TakePlace` node.
    pub node: u32,
    /// What the circle is around.
    pub around: EntityId,
    /// Its radius in metres.
    pub radius: f32,
    /// Where the place is now (none until the next tick).
    pub at: Option<[f32; 3]>,
}

/// An actor's places (added with its first `TakePlace`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Standing", category = "AI", default)]
pub struct Standing {
    /// The places.
    pub spots: Vec<Spot>,
}

/// Adds `ai.places` to `PostPhysics`, before `ai.think`.
pub(crate) fn add_places(schedule: &mut Schedule) {
    schedule.add_processor(
        processor(PLACES, Phase::PostPhysics)
            .writes::<Standing>()
            .reads::<Transform>()
            .reads::<NavAgent>()
            .reads::<Agent>()
            .reads::<Brain>()
            .reads_resource::<NavMeshes>()
            .before(THINK)
            .server_only()
            .run(|view: &mut View<'_>, _| share_out(view)),
    );
}

fn share_out(view: &mut View<'_>) {
    let mut before: BTreeMap<EntityId, Standing> = BTreeMap::new();
    if let Ok(q) = view.query::<&Standing>() {
        q.for_each(|id, s| {
            if !s.spots.is_empty() {
                before.insert(id, s.clone());
            }
        });
    }
    if before.is_empty() {
        return;
    }
    let able = thinking(view);
    let mut at: BTreeMap<EntityId, Vec3> = BTreeMap::new();
    if let Ok(q) = view.query::<&Transform>() {
        q.for_each(|id, t| {
            at.insert(id, t.translation);
        });
    }
    let mut standing = before.clone();
    for (id, s) in &mut standing {
        s.spots.retain(|spot| {
            able.contains(id) && at.contains_key(id) && at.contains_key(&spot.around)
        });
    }
    let meshes = view.resource::<NavMeshes>().cloned().unwrap_or_default();
    let agents = nav_agents(view, &standing);
    for ((around, radius), standers) in circles(&standing) {
        let center = at[&around];
        let radius = f32::from_bits(radius);
        for (id, k, angle) in even_spots(&standers, center, &at) {
            let level = Level::around(at[&id], agents.get(&id), &meshes, None);
            let spot = walkable(&level, center, radius, angle);
            if let Some(s) = standing.get_mut(&id) {
                s.spots[k].at = Some(spot.to_array());
            }
        }
    }
    standing.retain(|id, s| before.get(id) != Some(s));
    let changed: Vec<EntityId> = standing.keys().copied().collect();
    if let Ok(q) = view.query::<&mut Standing>() {
        q.for_each_of(&changed, |id, s| {
            if let Some(new) = standing.remove(&id) {
                *s = new;
            }
        });
    }
}

fn nav_agents(
    view: &mut View<'_>,
    standing: &BTreeMap<EntityId, Standing>,
) -> BTreeMap<EntityId, NavAgent> {
    let ids: Vec<EntityId> = standing.keys().copied().collect();
    let mut agents = BTreeMap::new();
    if let Ok(q) = view.query::<&NavAgent>() {
        q.for_each_of(&ids, |id, a| {
            agents.insert(id, a.clone());
        });
    }
    agents
}

/// Who stands on each circle: a centre and a radius (its bits), then actors and their spot's index.
type Circles = BTreeMap<(EntityId, u32), Vec<(EntityId, usize)>>;

fn circles(standing: &BTreeMap<EntityId, Standing>) -> Circles {
    let mut circles = Circles::new();
    for (id, s) in standing {
        for (k, spot) in s.spots.iter().enumerate() {
            let key = (spot.around, spot.radius.to_bits());
            circles.entry(key).or_default().push((*id, k));
        }
    }
    circles
}

/// An evenly spaced angle for each stander, in the order they stand now, turned so that together
/// they move as little as possible.
fn even_spots(
    standers: &[(EntityId, usize)],
    center: Vec3,
    at: &BTreeMap<EntityId, Vec3>,
) -> Vec<(EntityId, usize, f32)> {
    let mut order: Vec<(f32, EntityId, usize)> = standers
        .iter()
        .map(|(id, k)| {
            let d = at[id] - center;
            (portable::atan2f(d.x, d.z), *id, *k)
        })
        .collect();
    order.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let step = std::f32::consts::TAU / order.len().max(1) as f32;
    let (mut sin, mut cos) = (0.0, 0.0);
    for (i, (angle, ..)) in order.iter().enumerate() {
        let off = angle - i as f32 * step;
        sin += portable::sinf(off);
        cos += portable::cosf(off);
    }
    let turn = portable::atan2f(sin, cos);
    order
        .iter()
        .enumerate()
        .map(|(i, (_, id, k))| (*id, *k, turn + i as f32 * step))
        .collect()
}

/// The spot at `angle`, pulled in until it is on the navmesh (left alone if it never is).
fn walkable(level: &Level<'_>, center: Vec3, radius: f32, angle: f32) -> Vec3 {
    PULL_IN
        .iter()
        .find_map(|share| level.snap(on_circle(center, radius * share, angle)))
        .unwrap_or_else(|| on_circle(center, radius, angle))
}
