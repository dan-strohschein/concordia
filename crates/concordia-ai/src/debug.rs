//! The AI's debug layers (M23a 23a.7), drawn on the ground around each actor: what it senses, what
//! it remembers, its turns, its places, and how it judges where to stand. They only read the world.

use concordia_api::{DebugGeometry, DebugLine, DebugTriangle};
use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_scene::builtin::Transform;
use concordia_terra::World;

use crate::engine::Trees;
use crate::facing::yaw_of;
use crate::query::on_circle;
use crate::{Agent, Brain, Chase, Memory, NodeKind, Perceiver, Queries, Standing, TaskKind, Turns};

/// Sight cones and hearing: green, or red while it senses someone.
pub const SENSES_LAYER: &str = "ai_senses";
/// A line to each thing it remembers, fading with the memory, and where it searches.
pub const MEMORY_LAYER: &str = "ai_memory";
/// A line to whoever it holds a turn with (orange) or waits for one (pale yellow).
pub const TURNS_LAYER: &str = "ai_turns";
/// Circles actors share, and each one's place on them.
pub const PLACES_LAYER: &str = "ai_places";
/// The points of its position queries: green is good, red was dropped.
pub const QUERIES_LAYER: &str = "ai_queries";

/// Every layer.
pub(crate) const LAYERS: [&str; 5] = [
    SENSES_LAYER,
    MEMORY_LAYER,
    TURNS_LAYER,
    PLACES_LAYER,
    QUERIES_LAYER,
];

/// How far the drawings float above the ground, in metres.
const LIFT: f32 = 0.05;

/// Actors whose queries are drawn: judging every point is slow.
const QUERY_ACTORS: usize = 8;

/// Actors whose senses are drawn: more cones can't be told apart.
const SENSES_ACTORS: usize = 8;

type Rgba = [f32; 4];

const CALM: Rgba = [0.2, 0.8, 0.3, 0.8];
const ALERT: Rgba = [0.95, 0.2, 0.15, 0.9];
const HEARING: Rgba = [0.25, 0.5, 0.95, 0.5];
const MEMORY: [f32; 3] = [0.85, 0.3, 0.9];
const SEARCH: Rgba = [0.95, 0.9, 0.2, 0.9];
const HOLDS: Rgba = [1.0, 0.45, 0.05, 1.0];
const WAITS: Rgba = [0.95, 0.9, 0.5, 0.45];
const PLACE: Rgba = [0.2, 0.85, 0.9, 0.9];

/// The geometry of `layer` (none: nothing to draw).
pub fn geometry(world: &World, layer: &str) -> Option<DebugGeometry> {
    let mut pen = Pen::default();
    match layer {
        SENSES_LAYER => senses(world, &mut pen),
        MEMORY_LAYER => memories(world, &mut pen),
        TURNS_LAYER => turns(world, &mut pen),
        PLACES_LAYER => places(world, &mut pen),
        QUERIES_LAYER => queries(world, &mut pen),
        _ => return None,
    }
    let drawn = !pen.0.lines.is_empty() || !pen.0.triangles.is_empty();
    drawn.then_some(pen.0)
}

#[derive(Default)]
struct Pen(DebugGeometry);

impl Pen {
    fn line(&mut self, from: Vec3, to: Vec3, color: Rgba) {
        let up = Vec3::Y * LIFT;
        self.0.lines.push(DebugLine {
            from: from + up,
            to: to + up,
            color,
        });
    }

    /// Part of a circle, from angle `from` through `sweep` radians.
    fn arc(&mut self, center: Vec3, radius: f32, from: f32, sweep: f32, color: Rgba) {
        for (a, b) in steps(from, sweep) {
            let (a, b) = (on_circle(center, radius, a), on_circle(center, radius, b));
            self.line(a, b, color);
        }
    }

    fn circle(&mut self, center: Vec3, radius: f32, color: Rgba) {
        self.arc(center, radius, 0.0, std::f32::consts::TAU, color);
    }

    fn cross(&mut self, at: Vec3, size: f32, color: Rgba) {
        for d in [Vec3::new(size, 0.0, size), Vec3::new(size, 0.0, -size)] {
            self.line(at - d, at + d, color);
        }
    }

    /// A slice of a disc.
    fn fan(&mut self, center: Vec3, radius: f32, from: f32, sweep: f32, [r, g, b, _]: Rgba) {
        let up = Vec3::Y * LIFT;
        for (a, b2) in steps(from, sweep) {
            let edge = |angle| on_circle(center, radius, angle) + up;
            self.0.triangles.push(DebugTriangle {
                points: [center + up, edge(a), edge(b2)],
                color: [r, g, b, 0.12],
            });
        }
    }
}

/// `sweep` radians from `from`, in steps of at most 10 degrees.
fn steps(from: f32, sweep: f32) -> impl Iterator<Item = (f32, f32)> {
    let n = (sweep.to_degrees() / 10.0).ceil().max(1.0);
    let step = sweep / n;
    (0..n as u32).map(move |k| (from + step * k as f32, from + step * (k + 1) as f32))
}

fn at(world: &World, id: EntityId) -> Option<Vec3> {
    world.get::<Transform>(id).map(|t| t.translation)
}

/// Every entity with a `C` and a place, but for those switched off.
fn actors<C: concordia_terra::Component>(
    world: &World,
) -> impl Iterator<Item = (EntityId, &C, Vec3)> {
    let mut ids: Vec<EntityId> = world.entities_with::<C>().collect();
    ids.sort();
    ids.into_iter()
        .filter(|id| world.get::<Agent>(*id).is_none_or(|a| a.enabled))
        .filter_map(|id| Some((id, world.get::<C>(id)?, at(world, id)?)))
}

fn senses(world: &World, pen: &mut Pen) {
    let now = world
        .resource::<concordia_terra::SimClock>()
        .map_or(0, |c| c.tick.0);
    for (id, senses, center) in actors::<Perceiver>(world).take(SENSES_ACTORS) {
        let memory = world.get::<Memory>(id);
        let alert = memory.is_some_and(|m| m.entries.iter().any(|e| now <= e.last_tick + 15));
        let color = if alert { ALERT } else { CALM };
        let radius = senses.sight_range;
        if radius > 0.0 && senses.sight_fov > 0.0 {
            let sweep = senses.sight_fov.min(360.0).to_radians();
            let from = world.get::<Transform>(id).map_or(0.0, yaw_of) - sweep / 2.0;
            pen.fan(center, radius, from, sweep, color);
            pen.arc(center, radius, from, sweep, color);
            for edge in [from, from + sweep] {
                pen.line(center, on_circle(center, radius, edge), color);
            }
        }
        if senses.hearing_range > 0.0 {
            pen.circle(center, senses.hearing_range, HEARING);
        }
    }
}

fn memories(world: &World, pen: &mut Pen) {
    let [r, g, b] = MEMORY;
    for (_, memory, center) in actors::<Memory>(world) {
        for known in &memory.entries {
            let color = [r, g, b, 0.15 + 0.85 * known.strength.clamp(0.0, 1.0)];
            let there = Vec3::from_array(known.position);
            pen.line(center, there, color);
            pen.cross(there, 0.25, color);
        }
    }
    for (_, chase, center) in actors::<Chase>(world) {
        if let Some(search) = &chase.search {
            pen.circle(Vec3::from_array(search.around), 0.5, SEARCH);
            if let Some(goal) = search.goal {
                pen.line(center, Vec3::from_array(goal), SEARCH);
            }
        }
    }
}

fn turns(world: &World, pen: &mut Pen) {
    for (_, turns, center) in actors::<Turns>(world) {
        for (list, color) in [(&turns.held, HOLDS), (&turns.waiting, WAITS)] {
            for there in list.iter().filter_map(|t| at(world, t.on)) {
                pen.line(center, there, color);
            }
        }
        if !turns.held.is_empty() {
            pen.circle(center, 0.6, HOLDS);
        }
    }
}

fn places(world: &World, pen: &mut Pen) {
    let [r, g, b, _] = PLACE;
    for (_, standing, center) in actors::<Standing>(world) {
        for spot in &standing.spots {
            if let Some(around) = at(world, spot.around) {
                pen.circle(around, spot.radius, [r, g, b, 0.3]);
            }
            if let Some(place) = spot.at.map(Vec3::from_array) {
                pen.circle(place, 0.3, PLACE);
                pen.line(center, place, PLACE);
            }
        }
    }
}

fn queries(world: &World, pen: &mut Pen) {
    let (Some(trees), Some(queries)) = (world.resource::<Trees>(), world.resource::<Queries>())
    else {
        return;
    };
    let asked = |brain: &Brain| {
        let tree = trees.get(&brain.tree).ok()?;
        tree.nodes.iter().find_map(|n| match &n.kind {
            NodeKind::Task(TaskKind::FindPosition { query, .. }) => queries.get(query).ok(),
            _ => None,
        })
    };
    let asking = actors::<Brain>(world).filter_map(|(id, brain, _)| Some((id, asked(brain)?)));
    for (id, query) in asking.take(QUERY_ACTORS) {
        let Ok(points) = crate::module::judge_all(world, id, query) else {
            continue;
        };
        let best = points.iter().map(|p| p.score).fold(1e-6, f32::max);
        for point in points {
            let good = point.score / best;
            let (size, color) = match point.dropped {
                Some(_) => (0.08, [0.9, 0.15, 0.1, 0.5]),
                None => (0.1 + 0.15 * good, [1.0 - good, 0.9, 0.1, 0.9]),
            };
            pen.cross(Vec3::from_array(point.position), size, color);
        }
    }
}
