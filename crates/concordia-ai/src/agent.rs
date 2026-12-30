//! Actors during play (M23a 23a.1, ADR-0303): the switch that turns an actor's intelligence off
//! and on, setting up brains that appear in play, and telling an actor something.

use std::collections::{BTreeMap, BTreeSet};

use concordia_core::id::EntityId;
use concordia_core::rng::{SimRng, processor_seed};
use concordia_reflect::Reflect;
use concordia_terra::{Phase, Schedule, SystemCtx, View, Without, processor};
use serde::{Deserialize, Serialize};

use crate::chase::{Home, settle_homes};
use crate::engine::{base_seed, stream};
use crate::perception::{SENSE, switched_off};
use crate::profile::Given;
use crate::{BbValue, Blackboard, Brain, BtState, Memory, Perceiver, Settings, Trees};
use concordia_scene::builtin::Transform;

/// The `ai.prepare` processor's name.
pub const PREPARE: &str = "ai.prepare";

/// An actor's intelligence, as the game's scripts control it. An entity without one is on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Agent", category = "AI", default)]
#[serde(default)]
pub struct Agent {
    /// Off: it stops its task, senses nothing and decides nothing. It keeps its blackboard and
    /// memory; on again, it decides from the top of its tree.
    pub enabled: bool,
    /// Its behavior profile, a `.profile.ron` path (empty: none). It fills the actor's AI
    /// components; what is set on them differently wins.
    pub profile: String,
    /// The profile's variants it has on, lowest first.
    pub variants: Vec<String>,
    /// Settings over all of those, until they are cleared.
    pub overrides: Settings,
}

impl Default for Agent {
    fn default() -> Self {
        Self {
            enabled: true,
            profile: String::new(),
            variants: Vec::new(),
            overrides: Settings::default(),
        }
    }
}

/// Signal: the game tells an actor something, by writing a blackboard key its tree declares.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(signal, name = "ai.Tell", category = "AI", default)]
pub struct AiTell {
    /// The key.
    pub key: String,
    /// Its new value (`None` clears it).
    pub value: BbValue,
}

/// The tree each brain ran last tick, and for which profile, so a swap can stop what the old one was doing. Derived from
/// `ai.Brain`, so it isn't hashed.
#[derive(Debug, Clone, Default)]
pub struct RunningTrees {
    trees: BTreeMap<EntityId, (String, String)>,
    /// The [`Trees::revision`] they ran at.
    revision: u64,
}

impl RunningTrees {
    /// Notes that `id` runs `tree` for `profile`; the tree it ran before, if either was another.
    pub(crate) fn note(&mut self, id: EntityId, tree: &str, profile: &str) -> Option<String> {
        match self.trees.get_mut(&id) {
            Some((old, of)) if old == tree && of == profile => None,
            Some(old) => Some(std::mem::replace(old, (tree.to_owned(), profile.to_owned())).0),
            None => {
                self.trees.insert(id, (tree.to_owned(), profile.to_owned()));
                None
            }
        }
    }

    /// Forgets brains that `keep` doesn't hold.
    pub(crate) fn retain(&mut self, keep: &BTreeSet<EntityId>) {
        self.trees.retain(|id, _| keep.contains(id));
    }

    /// Whether brains were applied since the last call, up to `revision`.
    pub(crate) fn applied(&mut self, revision: u64) -> bool {
        std::mem::replace(&mut self.revision, revision) != revision
    }
}

/// Ticks `id` waits before it reacts, between `least` and `most` seconds: seeded, at least one.
pub(crate) fn seeded_delay(
    view: &View<'_>,
    ctx: &SystemCtx<'_>,
    name: &str,
    id: EntityId,
    (least, most): (f32, f32),
) -> u64 {
    let seed = processor_seed(base_seed(view), ctx.tick.0, name);
    let least = least.max(0.0);
    let extra = (most - least).max(0.0) * SimRng::new(seed).fork(stream(id)).next_f32();
    (((least + extra) / ctx.dt).round() as u64).max(1)
}

/// Actors with a brain that is switched on.
pub(crate) fn thinking(view: &mut View<'_>) -> BTreeSet<EntityId> {
    let off = switched_off(view);
    let mut able = BTreeSet::new();
    if let Ok(q) = view.query::<&Brain>() {
        q.for_each(|id, _| {
            if !off.contains(&id) {
                able.insert(id);
            }
        });
    }
    able
}

/// Adds `ai.prepare` to `PostPhysics`, before `ai.sense`.
pub(crate) fn add_prepare(schedule: &mut Schedule) {
    let mut warned = BTreeSet::new();
    schedule.add_processor(
        processor(PREPARE, Phase::PostPhysics)
            .reads::<Brain>()
            .reads::<BtState>()
            .reads::<Perceiver>()
            .reads::<Memory>()
            .reads::<Given>()
            .reads::<Home>()
            .reads::<Transform>()
            .writes::<Blackboard>()
            .receives::<AiTell>()
            .reads_resource::<Trees>()
            .before(SENSE)
            .server_only()
            .run(move |view: &mut View<'_>, _| {
                set_up_brains(view, &mut warned);
                set_up_memories(view);
                settle_homes(view);
                hear_tells(view);
            }),
    );
}

/// Gives a brain that appeared in play its blackboard and state; it thinks from the next tick.
fn set_up_brains(view: &mut View<'_>, warned: &mut BTreeSet<String>) {
    let mut without_blackboard = Vec::new();
    if let Ok(q) = view.query_filtered::<&Brain, Without<Blackboard>>() {
        q.for_each(|id, b| without_blackboard.push((id, b.tree.clone())));
    }
    let mut without_state = Vec::new();
    if let Ok(q) = view.query_filtered::<&Brain, Without<BtState>>() {
        q.for_each(|id, b| without_state.push((id, b.tree.clone())));
    }
    if without_blackboard.is_empty() && without_state.is_empty() {
        return;
    }
    let trees = view.resource::<Trees>().cloned().unwrap_or_default();
    let Ok(commands) = view.commands() else {
        return;
    };
    for (id, path) in without_blackboard {
        match trees.get(&path) {
            Ok(tree) => commands.insert(id, Blackboard::for_tree(tree)),
            Err(reason) if warned.insert(path) => {
                tracing::warn!(target: "concordia::ai", entity = %id, %reason, "this brain can't think");
            }
            Err(_) => {}
        }
    }
    for (id, path) in without_state {
        if let Ok(tree) = trees.get(&path) {
            commands.insert(id, BtState::new(tree));
        }
    }
}

/// Gives a perceiver that appeared in play its memory.
fn set_up_memories(view: &mut View<'_>) {
    let mut ids = Vec::new();
    if let Ok(q) = view.query_filtered::<&Perceiver, Without<Memory>>() {
        q.for_each(|id, _| ids.push(id));
    }
    if let Ok(commands) = view.commands() {
        for id in ids {
            commands.insert(id, Memory::default());
        }
    }
}

/// Writes what the game told its actors, in the order it was raised.
fn hear_tells(view: &mut View<'_>) {
    let mut told: BTreeMap<EntityId, Vec<AiTell>> = BTreeMap::new();
    for (id, tell) in view.signals::<AiTell>().unwrap_or_default() {
        told.entry(*id).or_default().push(tell.clone());
    }
    if told.is_empty() {
        return;
    }
    let ids: Vec<EntityId> = told.keys().copied().collect();
    if let Ok(q) = view.query::<&mut Blackboard>() {
        q.for_each_of(&ids, |id, bb| {
            for tell in told.remove(&id).unwrap_or_default() {
                if let Err(error) = bb.set(&tell.key, tell.value) {
                    tracing::warn!(target: "concordia::ai", entity = %id, %error, "ai.Tell ignored");
                }
            }
        });
    }
}
