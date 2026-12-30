//! Following someone by the rules of an `ai.Following` (M23a 23a.6, ADR-0303): what an actor does
//! when it loses sight of them, when it gives up, and where its home is. Without one, a follower
//! goes to where it last sensed its target and never gives up.

use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_nav::sideways;
use concordia_reflect::Reflect;
use concordia_scene::builtin::Transform;
use concordia_terra::{View, Without};
use serde::{Deserialize, Serialize};

use crate::engine::EngineHost;
use crate::{BbType, BbValue, Blackboard, Following, Given, Limit, LostSight, Status};

/// The `Vec3` blackboard key that holds an actor's home, if its tree declares it.
pub const HOME: &str = "home";

/// Seconds since it last sensed someone after which an actor has lost sight of them. (Actors take
/// turns looking, so a few ticks mean nothing.)
const LOST_AFTER: f32 = 0.5;

/// A chase taken up again within this many seconds is still the same one.
const SAME_CHASE: f32 = 1.0;

/// Where an actor belongs. `ai.prepare` puts it where an actor with a profile first appeared; a
/// script may move it.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Home", category = "AI", default)]
#[serde(default)]
pub struct Home {
    /// The place, in world space.
    pub position: [f32; 3],
}

/// Someone an actor leaves alone for a while.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Rest")]
pub struct Rest {
    /// Whom.
    pub from: EntityId,
    /// The tick it ends.
    pub until: u64,
}

/// A search for someone lost from sight.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Searching")]
pub struct Searching {
    /// Where they were last sensed.
    pub around: [f32; 3],
    /// The tick it began.
    pub since: u64,
    /// Where it looks now.
    pub goal: Option<[f32; 3]>,
}

/// The chase of an actor with an `ai.Following` (added with its first).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Chase", category = "AI", default)]
pub struct Chase {
    /// Whom it follows, or followed last.
    pub target: Option<EntityId>,
    /// The tick it began.
    pub since: u64,
    /// The last tick it went on.
    pub last: u64,
    /// Its search, once it lost them.
    pub search: Option<Searching>,
    /// It searched in vain for whom it last sensed on this tick.
    pub searched: Option<u64>,
    /// Those it gave up on.
    pub rests: Vec<Rest>,
}

/// Gives actors with a profile their home, and writes it on the blackboards that ask for it.
pub(crate) fn settle_homes(view: &mut View<'_>) {
    let mut homeless = Vec::new();
    if let Ok(q) = view.query_filtered::<(&Given, &Transform), Without<Home>>() {
        q.for_each(|id, (_, t)| {
            let position = t.translation.to_array();
            homeless.push((id, Home { position }));
        });
    }
    if let Ok(commands) = view.commands() {
        for (id, home) in homeless {
            commands.insert(id, home);
        }
    }
    if let Ok(q) = view.query::<(&Home, &mut Blackboard)>() {
        q.for_each(|_, (home, bb)| {
            let value = BbValue::Vec3(home.position);
            if bb.keys.get(HOME) == Some(&BbType::Vec3) && bb.get(HOME) != Some(&value) {
                let _ = bb.set(HOME, value);
            }
        });
    }
}

impl EngineHost<'_> {
    /// Whether it lost sight of `whom`: it remembers them, but hasn't sensed them for a while.
    pub(crate) fn lost(&self, whom: EntityId) -> bool {
        self.last_sensed(whom)
            .is_some_and(|tick| self.seconds_since_tick(tick) > LOST_AFTER)
    }

    /// Whether it gave up on `whom` and rests from it.
    pub(crate) fn rests_from(&self, whom: EntityId) -> bool {
        let rests = self.chase.rests.iter();
        rests
            .filter(|r| r.from == whom)
            .any(|r| self.shared.tick < r.until && !self.hurt_by(whom))
    }

    fn hurt_by(&self, whom: EntityId) -> bool {
        self.shared.hurt.contains(&(self.id, whom))
    }

    /// Forgets rests that are over, or that being hurt ended.
    pub(crate) fn end_rests(&mut self) {
        let (tick, me, hurt) = (self.shared.tick, self.id, &self.shared.hurt);
        self.chase
            .rests
            .retain(|r| tick < r.until && !hurt.contains(&(me, r.from)));
    }

    /// Follows a key's target, by the rules of its `ai.Following` if it has one.
    pub(crate) fn follow(&mut self, bb: &Blackboard, key: &str) -> Status {
        let ruled = match self.shared.following.get(&self.id) {
            Some(rules) => self.follow_by(&rules.clone(), bb, key),
            None => None,
        };
        let status = match ruled {
            Some(Status::Failure) => {
                self.halt();
                Status::Failure
            }
            Some(status) => status,
            None if self.path_failed() => self.fail("there is no way there"),
            None => self.keep_up(bb, key),
        };
        if status == Status::Success {
            self.chase.target = None;
        }
        status
    }

    /// Stops a search whose task was dropped.
    pub(crate) fn drop_search(&mut self) {
        self.chase.search = None;
    }

    /// None: nothing in the rules stops it from keeping up.
    fn follow_by(&mut self, rules: &Following, bb: &Blackboard, key: &str) -> Option<Status> {
        let whom = match bb.get(key) {
            Some(BbValue::Entity(e)) => Some(*e),
            Some(_) => return None,
            None => None,
        };
        if let (Some(search), LostSight::Search { seconds, radius }) =
            (self.chase.search, rules.lost_sight)
        {
            let same = whom.is_none() || whom == self.chase.target;
            let sensed = whom.and_then(|w| self.last_sensed(w));
            let found = sensed.is_some_and(|tick| self.seconds_since_tick(tick) <= LOST_AFTER);
            if same && !found {
                return Some(self.search_on(search, seconds, radius, sensed));
            }
        }
        self.chase.search = None;
        let whom = whom?;
        let sensed = self.last_sensed(whom);
        if self.rests_from(whom) {
            return Some(self.fail("it gave up on them and rests"));
        }
        if sensed.is_some() && sensed == self.chase.searched {
            return Some(self.fail("it searched for them in vain"));
        }
        let under_way = self.chase.target == Some(whom)
            && self.seconds_since_tick(self.chase.last) <= SAME_CHASE;
        if self.too_far_from_home(rules) {
            if under_way {
                self.give_up_on(whom, rules);
            }
            return Some(self.fail("it is too far from home"));
        }
        if !under_way {
            self.chase.target = Some(whom);
            self.chase.since = self.shared.tick;
            self.chase.searched = None;
        }
        self.chase.last = self.shared.tick;
        if let Limit::At(seconds) = rules.after_seconds
            && self.seconds_since_tick(self.chase.since) >= seconds
        {
            self.give_up_on(whom, rules);
            return Some(self.fail("it gave up: the chase took too long"));
        }
        if !self.lost(whom) {
            return None;
        }
        match rules.lost_sight {
            LostSight::GoToLastSeen => None,
            LostSight::Stop => Some(self.fail("it lost sight of them")),
            LostSight::Search { seconds, radius } => {
                let there = self.believed_point(bb, key)?;
                if !self.already_at(there) && self.arrival().is_none() && !self.path_failed() {
                    return None;
                }
                let search = Searching {
                    around: there.to_array(),
                    since: self.shared.tick,
                    goal: None,
                };
                Some(self.search_on(search, seconds, radius, sensed))
            }
        }
    }

    /// Walks from one random point to the next around where it lost them, until time is up.
    fn search_on(
        &mut self,
        mut search: Searching,
        seconds: f32,
        radius: f32,
        sensed: Option<u64>,
    ) -> Status {
        if self.seconds_since_tick(search.since) >= seconds {
            self.chase.search = None;
            self.chase.target = None;
            self.chase.searched = sensed;
            return self.fail("it searched for them in vain");
        }
        let there = |g: [f32; 3]| self.already_at(Vec3::from_array(g));
        if search.goal.is_none_or(there) || self.arrival().is_some() || self.path_failed() {
            let around = Vec3::from_array(search.around);
            let next = self.random_point(around, radius, "ai.search");
            search.goal = next.map(|p| p.to_array());
            self.set_nav_target(next);
        }
        self.chase.search = Some(search);
        self.chase.last = self.shared.tick;
        Status::Running
    }

    fn give_up_on(&mut self, whom: EntityId, rules: &Following) {
        let ticks = (rules.rest_seconds.max(0.0) / self.shared.dt).ceil() as u64;
        self.chase.target = None;
        self.chase.rests.retain(|r| r.from != whom);
        self.chase.rests.push(Rest {
            from: whom,
            until: self.shared.tick + ticks,
        });
    }

    fn too_far_from_home(&self, rules: &Following) -> bool {
        let (Limit::At(limit), Some(home), Some(own)) =
            (rules.beyond_home, self.shared.homes.get(&self.id), self.own)
        else {
            return false;
        };
        sideways(own.translation, Vec3::from_array(home.position)) >= limit
    }

    fn last_sensed(&self, whom: EntityId) -> Option<u64> {
        let memory = self.shared.memories.get(&self.id)?;
        let entry = memory.entries.iter().find(|r| r.entity == whom)?;
        Some(entry.last_tick)
    }

    fn seconds_since_tick(&self, tick: u64) -> f32 {
        self.shared.tick.saturating_sub(tick) as f32 * self.shared.dt + 1e-4
    }
}
