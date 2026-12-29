//! Taking turns (M23a 23a.3, ADR-0300): a pool is a named limit on any entity, and `TakeTurn` runs
//! its branch only while the actor holds a turn from one. Only the game knows what a turn is for.

use std::collections::{BTreeMap, BTreeSet};

use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use concordia_scene::builtin::Transform;
use concordia_terra::{Phase, Schedule, SystemCtx, View, processor};
use serde::{Deserialize, Serialize};

use crate::engine::THINK;
use crate::perception::switched_off;
use crate::{Agent, Brain};

/// The `ai.turns` processor's name.
pub const TURNS: &str = "ai.turns";

/// Who goes first when a pool is full.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum TurnOrder {
    /// Whoever has waited longest: a strict queue, so cheap turns never pass a costly one.
    #[default]
    Fair,
    /// Whoever is closest to the pool's entity; a turn that doesn't fit is passed over.
    Nearest,
}

/// A named limit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct TurnPool {
    /// The most that turns held at once may cost together (0: nobody gets one).
    pub limit: u32,
    /// Who goes first.
    pub order: TurnOrder,
    /// Seconds before a held turn is taken back and its branch stops (0: never).
    pub hold_seconds: f32,
}

impl Default for TurnPool {
    fn default() -> Self {
        Self {
            limit: 1,
            order: TurnOrder::Fair,
            hold_seconds: 10.0,
        }
    }
}

/// The turns others may take with this entity, by pool name.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.TurnPools", category = "AI", default)]
#[serde(default)]
pub struct TurnPools {
    /// The pools.
    pub pools: BTreeMap<String, TurnPool>,
}

/// A turn someone waits for or holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub struct Turn {
    /// The `TakeTurn` node.
    pub node: u32,
    /// The entity whose pool it is.
    pub on: EntityId,
    /// The pool's name.
    pub pool: String,
    /// What it costs.
    pub cost: u32,
    /// The tick it was asked for, or once held, given.
    pub since: u64,
}

/// An actor's turns (added with its first `TakeTurn`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Turns", category = "AI", default)]
pub struct Turns {
    /// Turns it waits for.
    pub waiting: Vec<Turn>,
    /// Turns it holds.
    pub held: Vec<Turn>,
    /// A turn was given or taken back this tick, so the actor thinks at once.
    pub news: bool,
}

impl Turns {
    /// Whether node `node` holds a turn.
    pub(crate) fn holds(&self, node: u32) -> bool {
        self.held.iter().any(|t| t.node == node)
    }

    /// Whether `wanted` is held already; if not, notes in `asked` that it is wanted, keeping its
    /// place in the queue.
    pub(crate) fn take(&self, asked: &mut Vec<Turn>, mut wanted: Turn) -> bool {
        let same = |t: &Turn| {
            (t.node, t.on, t.cost) == (wanted.node, wanted.on, wanted.cost) && t.pool == wanted.pool
        };
        if self.held.iter().any(same) {
            return true;
        }
        if !asked.iter().any(same) {
            if let Some(t) = self.waiting.iter().find(|t| same(t)) {
                wanted.since = t.since;
            }
            asked.push(wanted);
        }
        false
    }
}

/// Adds `ai.turns` to `PostPhysics`, before `ai.think`.
pub(crate) fn add_turns(schedule: &mut Schedule) {
    let mut warned = BTreeSet::new();
    schedule.add_processor(
        processor(TURNS, Phase::PostPhysics)
            .writes::<Turns>()
            .reads::<TurnPools>()
            .reads::<Transform>()
            .reads::<Agent>()
            .reads::<Brain>()
            .before(THINK)
            .run(move |view: &mut View<'_>, ctx: &SystemCtx<'_>| {
                hand_out(view, ctx, &mut warned);
            }),
    );
}

/// One entity's pool.
type PoolKey = (EntityId, String);

/// Takes back what ended, then gives out what fits, in one serial step.
fn hand_out(view: &mut View<'_>, ctx: &SystemCtx<'_>, warned: &mut BTreeSet<PoolKey>) {
    let mut before: BTreeMap<EntityId, Turns> = BTreeMap::new();
    if let Ok(q) = view.query::<&Turns>() {
        q.for_each(|id, t| {
            if !(t.waiting.is_empty() && t.held.is_empty()) {
                before.insert(id, t.clone());
            }
        });
    }
    if before.is_empty() {
        return;
    }
    let mut pools = BTreeMap::new();
    if let Ok(q) = view.query::<&TurnPools>() {
        q.for_each(|id, p| {
            pools.insert(id, p.clone());
        });
    }
    let pool_of = |t: &Turn| pools.get(&t.on).and_then(|p| p.pools.get(&t.pool));
    let mut turns = before.clone();
    let idle = idle_actors(view, &turns);
    for (id, t) in &mut turns {
        take_back(view, ctx, t, idle.contains(id), pool_of);
    }
    let places = places(view, &turns);
    for (key, mut queue) in queues(&turns) {
        let pool = pools.get(&key.0).and_then(|p| p.pools.get(&key.1));
        if pool.is_none() && warned.insert(key.clone()) {
            tracing::warn!(target: "concordia::ai", entity = %key.0, pool = key.1, "no such pool in this entity's ai.TurnPools, so there is no limit");
        }
        sort(&mut queue, pool, &places);
        let mut used = spent(&turns, &key);
        for (id, wanted) in queue {
            if let Some(pool) = pool {
                if wanted.cost > pool.limit {
                    if pool.limit > 0 && warned.insert(key.clone()) {
                        tracing::warn!(target: "concordia::ai", entity = %key.0, pool = key.1, cost = wanted.cost, limit = pool.limit, "this turn costs more than the pool's limit, so nobody ever gets it");
                    }
                    continue;
                }
                if used + u64::from(wanted.cost) > u64::from(pool.limit) {
                    match pool.order {
                        TurnOrder::Fair => break,
                        TurnOrder::Nearest => continue,
                    }
                }
            }
            used += u64::from(wanted.cost);
            if let Some(t) = turns.get_mut(&id) {
                give(t, &wanted, ctx.tick.0);
            }
        }
    }
    turns.retain(|id, t| before.get(id) != Some(t));
    let changed: Vec<EntityId> = turns.keys().copied().collect();
    if let Ok(q) = view.query::<&mut Turns>() {
        q.for_each_of(&changed, |id, t| {
            if let Some(new) = turns.remove(&id) {
                *t = new;
            }
        });
    }
}

/// Those of `turns` that are switched off or have no brain.
fn idle_actors(view: &mut View<'_>, turns: &BTreeMap<EntityId, Turns>) -> BTreeSet<EntityId> {
    let mut idle: BTreeSet<EntityId> = turns.keys().copied().collect();
    let off = switched_off(view);
    if let Ok(q) = view.query::<&Brain>() {
        q.for_each(|id, _| {
            if !off.contains(&id) {
                idle.remove(&id);
            }
        });
    }
    idle
}

/// Drops an idle actor's turns, turns with entities that are gone, and those held too long.
fn take_back<'p>(
    view: &View<'_>,
    ctx: &SystemCtx<'_>,
    turns: &mut Turns,
    idle: bool,
    pool_of: impl Fn(&Turn) -> Option<&'p TurnPool>,
) {
    let held = turns.held.len();
    turns.waiting.retain(|t| !idle && view.contains(t.on));
    turns.held.retain(|t| {
        let limit = pool_of(t).map_or(0.0, |p| p.hold_seconds);
        let seconds = ctx.tick.0.saturating_sub(t.since) as f32 * ctx.dt;
        let over = limit > 0.0 && seconds + 1e-4 >= limit;
        !idle && !over && view.contains(t.on)
    });
    turns.news |= turns.held.len() != held;
}

/// Who waits, by pool, in entity order.
fn queues(turns: &BTreeMap<EntityId, Turns>) -> BTreeMap<PoolKey, Vec<(EntityId, Turn)>> {
    let mut queues: BTreeMap<PoolKey, Vec<(EntityId, Turn)>> = BTreeMap::new();
    for (id, t) in turns {
        for wanted in &t.waiting {
            let key = (wanted.on, wanted.pool.clone());
            queues.entry(key).or_default().push((*id, wanted.clone()));
        }
    }
    queues
}

/// What the turns held from pool `key` cost together.
fn spent(turns: &BTreeMap<EntityId, Turns>, key: &PoolKey) -> u64 {
    let held = turns.values().flat_map(|t| &t.held);
    held.filter(|t| t.on == key.0 && t.pool == key.1)
        .map(|t| u64::from(t.cost))
        .sum()
}

/// Where everyone who waits, and everything they wait for, is.
fn places(view: &mut View<'_>, turns: &BTreeMap<EntityId, Turns>) -> BTreeMap<EntityId, Vec3> {
    let mut ids: BTreeSet<EntityId> = BTreeSet::new();
    for (id, t) in turns.iter().filter(|(_, t)| !t.waiting.is_empty()) {
        ids.insert(*id);
        ids.extend(t.waiting.iter().map(|w| w.on));
    }
    let ids: Vec<EntityId> = ids.into_iter().collect();
    let mut places = BTreeMap::new();
    if let Ok(q) = view.query::<&Transform>() {
        q.for_each_of(&ids, |id, t| {
            places.insert(id, t.translation);
        });
    }
    places
}

/// Puts a pool's queue in its order (ties: who waited longest, then entity order).
fn sort(
    queue: &mut [(EntityId, Turn)],
    pool: Option<&TurnPool>,
    places: &BTreeMap<EntityId, Vec3>,
) {
    let distance = |id: &EntityId, t: &Turn| match (places.get(id), places.get(&t.on)) {
        (Some(a), Some(b)) => a.distance(*b),
        _ => f32::INFINITY,
    };
    queue.sort_by_key(|(id, t)| (t.since, *id, t.node));
    if pool.is_some_and(|p| p.order == TurnOrder::Nearest) {
        queue.sort_by(|(a, t), (b, u)| distance(a, t).total_cmp(&distance(b, u)));
    }
}

fn give(turns: &mut Turns, wanted: &Turn, tick: u64) {
    turns.waiting.retain(|t| t != wanted);
    turns.held.push(Turn {
        since: tick,
        ..wanted.clone()
    });
    turns.news = true;
}
