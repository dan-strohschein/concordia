//! Running position queries (M23a 23a.2, ADR-0301): `ai.query` judges a fixed number of points a
//! tick, so many actors asking at once can't make one long frame.

use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_nav::{NavAgent, NavMeshes};
use concordia_physics::PhysicsQueries;
use concordia_reflect::Reflect;
use concordia_terra::{Phase, Schedule, View, processor};
use serde::{Deserialize, Serialize};

use crate::engine::THINK;
use crate::query::{Level, Places};
use crate::{AiConfig, PositionQuery};

/// The `ai.query` processor's name.
pub const QUERY: &str = "ai.query";

/// The loaded position queries by project path, and the ones that failed to load (with why).
#[derive(Debug, Clone, Default)]
pub struct Queries(Arc<BTreeMap<String, Result<Arc<PositionQuery>, String>>>);

impl Queries {
    /// From each path's query or failure.
    pub fn new(queries: impl IntoIterator<Item = (String, Result<PositionQuery, String>)>) -> Self {
        let shared = queries.into_iter().map(|(path, q)| (path, q.map(Arc::new)));
        Self(Arc::new(shared.collect()))
    }

    /// The query at `path`, or why there is none.
    pub fn get(&self, path: &str) -> Result<&Arc<PositionQuery>, String> {
        match self.0.get(path) {
            Some(Ok(query)) => Ok(query),
            Some(Err(why)) => Err(format!("{path} didn't load: {why}")),
            None => Err(format!("no position query {path} is loaded")),
        }
    }
}

/// The best point so far.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.BestPoint")]
pub struct BestPoint {
    /// Where.
    pub position: [f32; 3],
    /// Its score.
    pub score: f32,
}

/// A running position query.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Ask")]
pub struct Ask {
    /// The task node that asked.
    pub node: u32,
    /// The query's project path.
    pub query: String,
    /// The places it is about, as they were when it started.
    pub places: Places,
    /// The next point to judge.
    pub next: u32,
    /// The best point so far.
    pub best: Option<BestPoint>,
    /// Every point is judged.
    pub done: bool,
}

/// The position queries an actor waits for (added with its first `FindPosition`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Asking", category = "AI", default)]
pub struct Asking {
    /// Queries without an answer taken yet.
    pub waiting: Vec<Ask>,
}

impl Asking {
    pub(crate) fn of(&self, node: u32) -> Option<&Ask> {
        self.waiting.iter().find(|a| a.node == node)
    }

    /// Drops task `node`'s query; whether there was one.
    pub(crate) fn end(&mut self, node: u32) -> bool {
        let before = self.waiting.len();
        self.waiting.retain(|a| a.node != node);
        self.waiting.len() != before
    }

    pub(crate) fn any_done(&self) -> bool {
        self.waiting.iter().any(|a| a.done)
    }
}

/// The actor whose query ran out of budget last tick: it goes first.
#[derive(Debug, Clone, Copy, Default)]
pub struct QueryCursor(Option<EntityId>);

/// The last tick's position queries.
#[derive(Debug, Clone, Copy, Default)]
pub struct QueryStats {
    /// Points judged.
    pub points: u32,
}

/// Adds `ai.query` to `PostPhysics`, before `ai.think`.
pub(crate) fn add_queries(schedule: &mut Schedule, config: AiConfig) {
    schedule.add_processor(
        processor(QUERY, Phase::PostPhysics)
            .writes::<Asking>()
            .reads::<NavAgent>()
            .reads_resource::<Queries>()
            .reads_resource::<NavMeshes>()
            .reads_resource::<PhysicsQueries>()
            .writes_resource::<QueryCursor>()
            .writes_resource::<QueryStats>()
            .before(THINK)
            .server_only()
            .run(move |view: &mut View<'_>, _| run_queries(view, config.query_points_per_tick)),
    );
}

/// Who asks something unanswered, from the cursor on.
fn askers(view: &mut View<'_>) -> Vec<EntityId> {
    let mut ids = Vec::new();
    if let Ok(q) = view.query::<&Asking>() {
        q.for_each(|id, asking| {
            if asking.waiting.iter().any(|a| !a.done) {
                ids.push(id);
            }
        });
    }
    ids.sort();
    let first = view.resource::<QueryCursor>().ok().and_then(|c| c.0);
    let start = first.map_or(0, |f| ids.partition_point(|id| *id < f));
    ids.rotate_left(start);
    ids
}

fn run_queries(view: &mut View<'_>, budget: u32) {
    let ids = askers(view);
    let mut left = budget;
    let mut stopped_at = None;
    if !ids.is_empty() {
        let queries = view.resource::<Queries>().cloned().unwrap_or_default();
        let meshes = view.resource::<NavMeshes>().cloned().unwrap_or_default();
        let physics = view.resource::<PhysicsQueries>().ok().cloned();
        let mut agents = BTreeMap::new();
        if let Ok(q) = view.query::<&NavAgent>() {
            q.for_each_of(&ids, |id, agent| {
                agents.insert(id, agent.clone());
            });
        }
        if let Ok(q) = view.query::<&mut Asking>() {
            q.for_each_of(&ids, |id, asking| {
                for ask in asking.waiting.iter_mut().filter(|a| !a.done) {
                    if left == 0 {
                        stopped_at = stopped_at.or(Some(id));
                        return;
                    }
                    let at = Vec3::from_array(ask.places.me.position);
                    let level = Level::around(at, agents.get(&id), &meshes, physics.as_ref());
                    advance(ask, &queries, &level, &mut left);
                }
                if asking.waiting.iter().any(|a| !a.done) {
                    stopped_at = stopped_at.or(Some(id));
                }
            });
        }
    }
    if let Ok(cursor) = view.resource_mut::<QueryCursor>() {
        cursor.0 = stopped_at;
    }
    if let Ok(stats) = view.resource_mut::<QueryStats>() {
        stats.points = budget - left;
    }
}

/// Judges up to `left` of a query's points, keeping the best (ties: the earlier point).
fn advance(ask: &mut Ask, queries: &Queries, level: &Level<'_>, left: &mut u32) {
    let Ok(query) = queries.get(&ask.query) else {
        ask.done = true;
        return;
    };
    let points = query.points(&ask.places);
    for point in points.iter().skip(ask.next as usize).take(*left as usize) {
        let judged = query.judge(ask.next, *point, &ask.places, level);
        ask.next += 1;
        *left -= 1;
        if judged.dropped.is_none() && ask.best.is_none_or(|b| judged.score > b.score) {
            ask.best = Some(BestPoint {
                position: judged.position,
                score: judged.score,
            });
        }
    }
    ask.done = ask.next as usize >= points.len();
}
