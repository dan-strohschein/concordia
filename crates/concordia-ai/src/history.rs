//! What each actor decided lately, and why (M23a 23a.7): `ai.history` reads it from a running game
//! without stepping it. It is a resource outside the world's hash, so watching changes nothing.

use std::collections::{BTreeMap, VecDeque};

use concordia_api::{ApiError, CallCtx, Engine, EntityRef, Method};
use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::module::play;

/// Entries kept for each actor.
const MOST: usize = 256;

/// How long an actor that does nothing new is remembered, in ticks (a minute at 60 Hz).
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

/// The last entries of every actor (not hashed).
#[derive(Debug, Clone, Default)]
pub struct History(BTreeMap<EntityId, VecDeque<HistoryEntry>>);

impl History {
    /// Adds what `id` did. What it did a moment ago too is only counted.
    pub(crate) fn add(&mut self, id: EntityId, entries: Vec<HistoryEntry>) {
        let kept = self.0.entry(id).or_default();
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

    /// Forgets actors that did nothing new since `tick` (they may be gone).
    pub(crate) fn forget_before(&mut self, tick: u64) {
        self.0
            .retain(|_, kept| kept.iter().any(|e| e.last_tick >= tick));
    }

    /// What `id` did since `tick`, oldest first.
    pub fn since(&self, id: EntityId, tick: u64) -> impl Iterator<Item = &HistoryEntry> {
        let entries = self.0.get(&id).into_iter().flatten();
        entries.filter(move |e| e.last_tick >= tick)
    }
}

/// What an actor in play decided in its last few seconds, and why: choices with their scores, and
/// how its tasks ended. Reads a running game without stepping or changing it.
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
    /// What it did, oldest first.
    pub entries: Vec<HistoryEntry>,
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
        let history = world.resource::<History>();
        let entries = history.into_iter();
        Ok(AiHistoryResult {
            tick,
            entries: entries
                .flat_map(|h| h.since(id, tick.saturating_sub(back)))
                .cloned()
                .collect(),
        })
    }
}
