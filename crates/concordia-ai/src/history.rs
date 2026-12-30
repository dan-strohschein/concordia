//! What each actor decided lately, and why (M23a 23a.7): `ai.history` reads it from a running game
//! without stepping it. It is a resource outside the world's hash, so watching changes nothing.

use std::collections::{BTreeMap, VecDeque};

use concordia_api::{ApiError, CallCtx, Engine, EntityRef, Method};
use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::module::play;
use crate::{BbValue, Blackboard};

/// Entries kept for each actor.
const MOST: usize = 256;

/// Moments kept for each actor.
const MOST_MOMENTS: usize = 256;

/// How long an actor that is gone is remembered, in ticks (a minute at 60 Hz).
pub(crate) const HISTORY_TICKS: u64 = 3600;

/// How far back an entry that repeats is looked for.
const RECENT: usize = 8;

/// Something a tree did, as its [`TaskHost`](crate::TaskHost) hears of it.
#[derive(Debug, Clone, PartialEq)]
pub enum Happened {
    /// A node chose a child.
    Chose {
        /// The node.
        node: u32,
        /// The child's number under it.
        child: u32,
        /// How: `selector`, `utility` or `random`.
        how: &'static str,
        /// Every option's score (utility selectors).
        scores: Vec<f32>,
    },
    /// A task started and goes on.
    Started(u32),
    /// A task ended by itself.
    Ended {
        /// The task.
        node: u32,
        /// Whether it went well.
        success: bool,
    },
    /// A task was stopped early.
    Stopped {
        /// The task.
        node: u32,
        /// What stopped it.
        why: &'static str,
    },
}

/// One thing an actor did.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.HistoryEntry")]
pub struct HistoryEntry {
    /// When, in ticks.
    pub tick: u64,
    /// When it last did the same again.
    pub last_tick: u64,
    /// How many times it did.
    pub times: u32,
    /// The tree's node.
    pub node: u32,
    /// The node's kind.
    pub kind: String,
    /// What the brain's author calls the node.
    #[serde(default)]
    pub name: String,
    /// `chose`, `started`, `succeeded`, `failed` or `stopped`.
    pub event: String,
    /// The child chosen.
    pub child: Option<u32>,
    /// Every option's score, for a utility selector's choice.
    pub scores: Vec<f32>,
    /// Why, when the engine knows.
    pub why: String,
}

impl HistoryEntry {
    /// `about` is the node's kind and name.
    pub(crate) fn new(
        tick: u64,
        happened: Happened,
        about: (String, String),
        reason: &str,
    ) -> Self {
        let (node, event, child, scores, why) = match happened {
            Happened::Chose {
                node,
                child,
                how,
                scores,
            } => (node, "chose", Some(child), scores, how),
            Happened::Started(node) => (node, "started", None, Vec::new(), ""),
            Happened::Ended { node, success } => {
                let event = if success { "succeeded" } else { "failed" };
                (node, event, None, Vec::new(), reason)
            }
            Happened::Stopped { node, why } => (node, "stopped", None, Vec::new(), why),
        };
        Self {
            tick,
            last_tick: tick,
            times: 1,
            node,
            kind: about.0,
            name: about.1,
            event: event.to_owned(),
            child,
            scores,
            why: why.to_owned(),
        }
    }

    fn same_as(&self, other: &Self) -> bool {
        (self.node, self.child) == (other.node, other.child)
            && (&self.event, &self.why) == (&other.event, &other.why)
    }
}

/// Something an actor learned, changed its mind about or forgot. Positions are left out: they
/// change all the time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.KeyChange")]
pub struct KeyChange {
    /// The blackboard key.
    pub key: String,
    /// Its value before (`None`: unset).
    pub was: BbValue,
    /// Its value from then on (`None`: unset).
    pub now: BbValue,
}

/// A tick at which something changed for an actor: what it did or learned, and what ran from then
/// on.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Moment")]
pub struct Moment {
    /// When, in ticks.
    pub tick: u64,
    /// The nodes running from then on, root first.
    pub running: Vec<u32>,
    /// What it did in that tick, in order.
    pub did: Vec<HistoryEntry>,
    /// What it learned or forgot since the moment before.
    pub learned: Vec<KeyChange>,
}

impl Moment {
    /// Whether it shows nothing that `last` doesn't: the same steps ran and did the same.
    fn repeats(&self, last: &Self) -> bool {
        self.learned.is_empty()
            && self.running == last.running
            && self.did.len() <= last.did.len()
            && self.did.iter().zip(&last.did).all(|(a, b)| a.same_as(b))
    }

    /// Takes in `next` when both only follow the same changing numbers.
    fn follow(&mut self, next: &Self) -> bool {
        let number = |v: &BbValue| matches!(v, BbValue::Float(_) | BbValue::Int(_));
        let numbers = |m: &Self| m.did.is_empty() && m.learned.iter().all(|c| number(&c.now));
        let same = self.running == next.running
            && self.learned.len() == next.learned.len()
            && (self.learned.iter().zip(&next.learned)).all(|(a, b)| a.key == b.key);
        let follows = same && numbers(self) && numbers(next);
        if follows {
            self.tick = next.tick;
            for (mine, theirs) in self.learned.iter_mut().zip(&next.learned) {
                mine.now = theirs.now.clone();
            }
        }
        follows
    }
}

/// What one think did.
#[derive(Debug)]
pub(crate) struct Thought {
    pub id: EntityId,
    pub entries: Vec<HistoryEntry>,
    /// What runs now (`None`: this was the end of another tree).
    pub running: Option<Vec<u32>>,
}

/// One actor's last while.
#[derive(Debug, Clone, Default)]
struct Kept {
    entries: VecDeque<HistoryEntry>,
    moments: VecDeque<Moment>,
    /// Its blackboard when last looked at, without positions.
    known: BTreeMap<String, BbValue>,
    /// That blackboard's version (`None`: not looked at yet).
    version: Option<u64>,
    /// When it was last there, in ticks.
    seen: u64,
}

impl Kept {
    /// What changed on its blackboard since the last look.
    fn learn(&mut self, bb: &Blackboard) -> Vec<KeyChange> {
        if self.version == Some(bb.version()) {
            return Vec::new();
        }
        let lasting = bb.values.iter();
        let now: BTreeMap<String, BbValue> = lasting
            .filter(|(_, v)| !matches!(v, BbValue::Vec3(_)))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let was = std::mem::replace(&mut self.known, now);
        if self.version.replace(bb.version()).is_none() {
            return Vec::new();
        }
        let mut keys: Vec<&String> = was.keys().chain(self.known.keys()).collect();
        keys.sort_unstable();
        keys.dedup();
        let value = |of: &BTreeMap<String, BbValue>, key| of.get(key).cloned().unwrap_or_default();
        let changes = keys.into_iter().map(|key| KeyChange {
            key: key.clone(),
            was: value(&was, key),
            now: value(&self.known, key),
        });
        changes.filter(|c| c.was != c.now).collect()
    }

    fn note(&mut self, moment: Moment) {
        if let Some(last) = self.moments.back_mut()
            && (moment.repeats(last) || last.follow(&moment))
        {
            return;
        }
        self.moments.push_back(moment);
        if self.moments.len() > MOST_MOMENTS {
            self.moments.pop_front();
        }
    }
}

/// The last while of every actor (not hashed).
#[derive(Debug, Clone, Default)]
pub struct History(BTreeMap<EntityId, Kept>);

impl History {
    /// Adds what an actor's think did.
    pub(crate) fn add(&mut self, tick: u64, thought: Thought) {
        let Thought {
            id,
            entries,
            running,
        } = thought;
        if let Some(running) = running {
            let did = entries.clone();
            self.0.entry(id).or_default().note(Moment {
                tick,
                running,
                did,
                learned: Vec::new(),
            });
        }
        self.count(id, entries);
    }

    /// Notes what `id` learned since the last look. What it did in the same tick is the same moment.
    pub(crate) fn learn(&mut self, tick: u64, id: EntityId, bb: &Blackboard) {
        let kept = self.0.entry(id).or_default();
        kept.seen = tick;
        let learned = kept.learn(bb);
        if learned.is_empty() {
            return;
        }
        match kept.moments.back_mut() {
            Some(last) if last.tick == tick => last.learned = learned,
            last => {
                let running = last.map(|m| m.running.clone()).unwrap_or_default();
                kept.note(Moment {
                    tick,
                    running,
                    did: Vec::new(),
                    learned,
                });
            }
        }
    }

    /// Forgets `id`'s moments: another tree numbers its nodes anew.
    pub(crate) fn restart(&mut self, id: EntityId) {
        if let Some(kept) = self.0.get_mut(&id) {
            kept.moments.clear();
        }
    }

    /// Adds what `id` did. What it did a moment ago too is only counted.
    fn count(&mut self, id: EntityId, entries: Vec<HistoryEntry>) {
        let kept = &mut self.0.entry(id).or_default().entries;
        for entry in entries {
            let again = kept.iter_mut().rev().take(RECENT);
            match again.into_iter().find(|e| e.same_as(&entry)) {
                Some(known) => {
                    known.times += 1;
                    known.last_tick = entry.tick;
                    known.scores = entry.scores;
                }
                None => kept.push_back(entry),
            }
        }
        while kept.len() > MOST {
            kept.pop_front();
        }
    }

    /// Forgets actors that are gone since before `tick`.
    pub(crate) fn forget_before(&mut self, tick: u64) {
        self.0.retain(|_, kept| kept.seen >= tick);
    }

    /// `id`'s moments since `tick`, oldest first, after the one it was in at `tick`.
    pub fn moments(&self, id: EntityId, tick: u64) -> impl Iterator<Item = &Moment> {
        let moments = self.0.get(&id).map(|k| &k.moments);
        let first = moments.map_or(0, |m| m.partition_point(|m| m.tick <= tick));
        moments
            .into_iter()
            .flat_map(move |m| m.iter().skip(first.saturating_sub(1)))
    }

    /// What `id` knows since its last moment, without positions.
    pub fn knows(&self, id: EntityId) -> Option<&BTreeMap<String, BbValue>> {
        self.0.get(&id).map(|k| &k.known)
    }

    /// What `id` did since `tick`, oldest first.
    pub fn since(&self, id: EntityId, tick: u64) -> impl Iterator<Item = &HistoryEntry> {
        let entries = self.0.get(&id).into_iter().flat_map(|k| &k.entries);
        entries.filter(move |e| e.last_tick >= tick)
    }
}

/// What an actor in play decided in its last few seconds, and why: choices with their scores, and
/// how its tasks ended; and moment by moment, what ran and what it learned. Reads a running game without stepping or changing it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiHistory;

/// Parameters of `ai.history`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiHistoryParams {
    /// The actor.
    pub entity: EntityRef,
    /// How far back (default 5 seconds; at most the last 256 entries are kept).
    #[serde(default)]
    pub seconds: Option<f32>,
}

/// Result of `ai.history`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiHistoryResult {
    /// The tick now.
    pub tick: u64,
    /// What it did, oldest first. What repeats is counted.
    pub entries: Vec<HistoryEntry>,
    /// Every moment something changed, oldest first (at most the last 256 of its present tree). The
    /// first may be older than asked: it held when the time asked for began.
    pub moments: Vec<Moment>,
    /// What it knows now, without positions. Take back each moment's `learned` to go back.
    pub knows: BTreeMap<String, BbValue>,
}

impl Method for AiHistory {
    const NAME: &'static str = "ai.history";
    const MUTATES: bool = false;
    type Params = AiHistoryParams;
    type Result = AiHistoryResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: AiHistoryParams,
    ) -> Result<AiHistoryResult, ApiError> {
        let world = play(engine)?;
        let id = p.entity.resolve(world)?;
        let clock = world.resource::<concordia_terra::SimClock>();
        let (tick, hz) = clock.map_or((0, 60), |c| (c.tick.0, c.rate.hz()));
        let back = (p.seconds.unwrap_or(5.0).max(0.0) * hz as f32) as u64;
        let since = tick.saturating_sub(back);
        let history = world.resource::<History>().cloned().unwrap_or_default();
        Ok(AiHistoryResult {
            tick,
            entries: history.since(id, since).cloned().collect(),
            moments: history.moments(id, since).cloned().collect(),
            knows: history.knows(id).cloned().unwrap_or_default(),
        })
    }
}
