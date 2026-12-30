//! Lag compensation (M22 22.3c, ADR-0462): a server's recent poses of its moving bodies and
//! characters, and queries that find them where a player saw them.
//!
//! The live Jolt world never changes for such a query. Moving bodies are looked for in a second
//! world, which is never stepped: the *ghosts*, put at the poses of that moment. The query runs on
//! the live world without them and on the ghosts alone, and the hits are merged.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::num::NonZeroUsize;

use concordia_core::id::EntityId;
use concordia_core::math::Quat;
use concordia_core::math::Vec3;
use concordia_scene::builtin::Transform;
use concordia_terra::{Moment, PlayerViews, Rewind, Seen, SimClock, World};

use super::{PhysicsRuntime, RayHit, moving_pose, nearest_first};
use crate::components::{BodyKind, CharacterController};
use crate::error::PhysicsError;
use crate::query::{QueryFilter, QueryShape, Trace};

/// The most poses kept over all ticks (about 17 MB); past it the oldest ticks go first.
const MAX_POSES: usize = 1 << 18;

/// Where every moving body and character stood at the end of a tick, in entity order.
#[derive(Debug)]
struct Poses {
    tick: u64,
    at: Vec<(EntityId, Transform)>,
}

impl Poses {
    fn of(&self, entity: EntityId) -> Option<&Transform> {
        let found = self.at.binary_search_by_key(&entity, |(e, _)| *e).ok()?;
        Some(&self.at[found].1)
    }
}

/// The poses a query may go back to.
#[derive(Debug)]
pub(super) struct History {
    views: PlayerViews,
    /// Oldest first.
    ticks: VecDeque<Poses>,
    /// What each character's ghost is made from.
    controllers: BTreeMap<EntityId, CharacterController>,
    /// Seconds in a tick.
    dt: f32,
    ghosts: Option<Box<PhysicsRuntime>>,
    /// What the ghosts show, and the newest tick when they were put there.
    placed: Option<(Seen, u64)>,
}

impl History {
    fn new(views: PlayerViews) -> Self {
        Self {
            views,
            ticks: VecDeque::new(),
            controllers: BTreeMap::new(),
            dt: 0.0,
            ghosts: None,
            placed: None,
        }
    }

    /// The live world's bodies may have changed: the ghosts are put in place again.
    pub(super) fn disturb(&mut self) {
        self.placed = None;
    }

    /// Adds a tick's poses, and drops the ones no query may go back to.
    fn push(&mut self, poses: Poses) {
        if self.ticks.back().is_some_and(|p| p.tick >= poses.tick) {
            self.ticks.clear();
        }
        let oldest = poses
            .tick
            .saturating_sub(self.views.cap_ticks().saturating_add(1));
        self.ticks.push_back(poses);
        while self.ticks.front().is_some_and(|p| p.tick < oldest) {
            self.ticks.pop_front();
        }
        let mut kept: usize = self.ticks.iter().map(|p| p.at.len()).sum();
        while kept > MAX_POSES && self.ticks.len() > 1 {
            kept -= self.ticks.pop_front().map_or(0, |p| p.at.len());
        }
    }

    /// Where a player that saw `seen` had each entity: between the two ticks around the moment,
    /// or, for one that spawned since but that it had heard of, where it spawned.
    fn poses_at(&self, seen: Seen) -> BTreeMap<EntityId, Transform> {
        let after = self.ticks.partition_point(|p| p.tick <= seen.at.tick());
        let mut out = BTreeMap::new();
        if let Some(from) = after.checked_sub(1).and_then(|i| self.ticks.get(i)) {
            let to = self.ticks.get(after);
            let between = |entity, a: &Transform| match to {
                Some(to) => self.between(a, to.of(entity), (from.tick, to.tick), seen.at),
                None => *a,
            };
            out.extend(from.at.iter().map(|(e, a)| (*e, between(*e, a))));
        }
        let heard = self.ticks.range(after..);
        for poses in heard.take_while(|p| p.tick <= seen.newest) {
            for (entity, first) in &poses.at {
                out.entry(*entity).or_insert(*first);
            }
        }
        out
    }

    /// The pose at `at`, which is between tick `from` (pose `a`) and tick `to` (pose `b`).
    fn between(
        &self,
        a: &Transform,
        b: Option<&Transform>,
        (from, to): (u64, u64),
        at: Moment,
    ) -> Transform {
        let ticks = to.saturating_sub(from).max(1) as f32;
        match b {
            Some(b) if !a.jumps_to(b, ticks * self.dt) => {
                a.toward(b, (at.ticks() - from as f64) as f32 / ticks)
            }
            _ => *a,
        }
    }
}

/// How a rewound query splits: what the live world and the ghosts leave out.
struct Split {
    /// Everything that moves but the player's own.
    live: Vec<EntityId>,
    /// The player's own, and what the player didn't see.
    ghosts: Vec<EntityId>,
}

impl PhysicsRuntime {
    /// Keeps where `world`'s moving bodies and characters are at the end of a tick of `dt`
    /// seconds, for queries as a player saw them. Without [`PlayerViews`] in `world` (no server,
    /// or rewinding is off) it keeps nothing.
    pub fn record_poses(&mut self, world: &World, dt: f32) {
        let Some(views) = world.resource::<PlayerViews>() else {
            self.history = None;
            return;
        };
        let poses = Poses {
            tick: world.resource::<SimClock>().map_or(0, |c| c.tick.0),
            at: self
                .moving()
                .into_iter()
                .filter_map(|e| Some((e, moving_pose(world, e)?)))
                .collect(),
        };
        let history = self
            .history
            .get_or_insert_with(|| Box::new(History::new(views.clone())));
        history.views = views.clone();
        history.dt = dt;
        let characters = &self.characters;
        history
            .controllers
            .retain(|e, _| characters.contains_key(e));
        for entity in characters.keys() {
            if let Some(c) = world.get::<CharacterController>(*entity)
                && history.controllers.get(entity) != Some(c)
            {
                history.controllers.insert(*entity, c.clone());
            }
        }
        history.push(poses);
        history.disturb();
    }

    /// Bodies that can move, and characters.
    fn moving(&self) -> BTreeSet<EntityId> {
        self.bodies
            .iter()
            .filter(|(_, t)| t.source.body.kind != BodyKind::Static)
            .map(|(entity, _)| *entity)
            .chain(self.characters.keys().copied())
            .collect()
    }

    /// [`trace`](Self::trace) for the player `trace.filter.seen_by` names, if any.
    pub(crate) fn trace_as_seen(&mut self, trace: &Trace) -> Result<Vec<RayHit>, PhysicsError> {
        let now = Trace {
            filter: at_present(&trace.filter),
            ..trace.clone()
        };
        let Some(split) = self.go_back(trace.filter.seen_by)? else {
            return self.trace(&now);
        };
        let with = |left_out: &[EntityId], multi| Trace {
            filter: ignoring(&now.filter, left_out),
            multi,
            ..now.clone()
        };
        let mut hits = self.trace(&with(&split.live, trace.multi))?;
        if let Some(ghosts) = self.ghosts() {
            // Every ghost's hit, so that ties don't depend on what moved before.
            hits.extend(ghosts.trace(&with(&split.ghosts, true))?);
        }
        nearest_first(&mut hits);
        if !trace.multi {
            hits.truncate(1);
        }
        Ok(hits)
    }

    /// [`overlap`](Self::overlap) for the player `filter.seen_by` names, if any.
    pub(crate) fn overlap_as_seen(
        &mut self,
        shape: QueryShape,
        at: Vec3,
        rotation: Quat,
        filter: &QueryFilter,
    ) -> Result<Vec<EntityId>, PhysicsError> {
        let now = at_present(filter);
        let Some(split) = self.go_back(filter.seen_by)? else {
            return self.overlap(shape, at, rotation, &now);
        };
        let mut found = self.overlap(shape, at, rotation, &ignoring(&now, &split.live))?;
        if let Some(ghosts) = self.ghosts() {
            found.extend(ghosts.overlap(shape, at, rotation, &ignoring(&now, &split.ghosts))?);
        }
        found.sort_unstable();
        found.dedup();
        Ok(found)
    }

    fn ghosts(&self) -> Option<&PhysicsRuntime> {
        self.history.as_ref()?.ghosts.as_deref()
    }

    /// Puts the ghosts where `player` saw them; `None` when the present is the answer (no player,
    /// or this isn't a server that rewinds).
    fn go_back(&mut self, player: Option<u16>) -> Result<Option<Split>, PhysicsError> {
        let Some(player) = player else {
            return Ok(None);
        };
        let Some(mut history) = self.history.take() else {
            return Ok(None);
        };
        let result = self.place(&mut history, player);
        self.history = Some(history);
        result.map(Some)
    }

    fn place(&self, history: &mut History, player: u16) -> Result<Split, PhysicsError> {
        let Rewind { seen, own } = history.views.rewind(player).inspect_err(|refused| {
            tracing::debug!(target: "concordia::physics", "query not rewound: {refused}");
        })?;
        let newest = history.ticks.back().map_or(0, |p| p.tick);
        if history.placed != Some((seen, newest)) {
            self.place_ghosts(history, seen)?;
            history.placed = Some((seen, newest));
        }
        let ghosts = history.ghosts.as_deref();
        let is_own = |e: &EntityId| own.contains(e);
        let unseen = ghosts.map(|g| g.hidden.iter().copied()).into_iter();
        Ok(Split {
            live: self.moving().into_iter().filter(|e| !is_own(e)).collect(),
            ghosts: own.iter().copied().chain(unseen.flatten()).collect(),
        })
    }

    /// Makes the ghosts the live moving bodies and characters, at their poses of `seen`. One that
    /// wasn't there then, or is gone from the world now, is hidden.
    fn place_ghosts(&self, history: &mut History, seen: Seen) -> Result<(), PhysicsError> {
        let poses = history.poses_at(seen);
        let mut ghosts = match history.ghosts.take() {
            Some(ghosts) => ghosts,
            None => Box::new(Self::new(self.settings.clone(), NonZeroUsize::MIN)?),
        };
        let still_here = |e: &EntityId| history.ticks.back().is_some_and(|p| p.of(*e).is_some());
        ghosts.hidden.clear();
        ghosts.drop_missing(self);
        for entity in self.moving() {
            match poses.get(&entity).filter(|_| still_here(&entity)) {
                Some(pose) => {
                    self.place_ghost(&mut ghosts, entity, pose, history.controllers.get(&entity));
                }
                None => {
                    ghosts.hidden.insert(entity);
                }
            }
        }
        ghosts.settle();
        history.ghosts = Some(ghosts);
        Ok(())
    }

    /// Removes this ghost world's bodies and characters that `live` has no longer, or has remade.
    fn drop_missing(&mut self, live: &PhysicsRuntime) {
        let stale = |entity: &EntityId, source: &super::Source| {
            live.bodies.get(entity).is_none_or(|t| t.source != *source)
        };
        let gone: Vec<EntityId> = self
            .bodies
            .iter()
            .filter(|(e, t)| stale(e, &t.source))
            .map(|(e, _)| *e)
            .collect();
        for entity in gone {
            if let Some(tracked) = self.bodies.remove(&entity) {
                self.jolt.remove(tracked.id);
                self.users.remove(&tracked.user);
            }
        }
        self.characters
            .retain(|e, _| live.characters.contains_key(e));
        let users = &mut self.users;
        self.character_users.retain(|e, user| {
            let kept = live.characters.contains_key(e);
            if !kept {
                users.remove(user);
            }
            kept
        });
    }

    /// Puts `entity`'s ghost at `pose`, making it first if it has none; one that can't be made is
    /// hidden.
    fn place_ghost(
        &self,
        ghosts: &mut PhysicsRuntime,
        entity: EntityId,
        pose: &Transform,
        controller: Option<&CharacterController>,
    ) {
        let mut result = Ok(());
        if let Some(live) = self.bodies.get(&entity) {
            result = match ghosts.bodies.get(&entity).map(|t| t.id) {
                Some(id) => {
                    ghosts.move_ghost(id, pose);
                    Ok(())
                }
                None => ghosts.create_body(entity, pose, live.source.clone(), Default::default()),
            };
        }
        if let Some(c) = controller.filter(|_| self.characters.contains_key(&entity)) {
            let feet = pose.translation + pose.rotation * c.offset;
            result = result.and(ghosts.sync_character(entity, feet, c, None));
            ghosts.unsettled += 1;
        }
        if let Err(reason) = result {
            tracing::warn!(target: "concordia::physics", %entity, reason, "body not rewound");
            ghosts.hidden.insert(entity);
        }
    }

    fn move_ghost(&mut self, id: crate::jolt::BodyId, pose: &Transform) {
        let moved = self
            .jolt
            .state(id)
            .is_none_or(|s| s.position != pose.translation || s.rotation != pose.rotation);
        if moved {
            self.jolt
                .teleport(id, pose.translation, pose.rotation, true);
            self.unsettled += 1;
        }
    }
}

fn at_present(filter: &QueryFilter) -> QueryFilter {
    QueryFilter {
        seen_by: None,
        ..filter.clone()
    }
}

/// `filter`, also ignoring `more`.
fn ignoring(filter: &QueryFilter, more: &[EntityId]) -> QueryFilter {
    let mut filter = filter.clone();
    filter.ignore.extend(more);
    filter
}
