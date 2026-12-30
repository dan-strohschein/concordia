//! Brains in the world (M4 4.12b, M3, M4, M6, M7): components, the `ai.think` processor and the
//! engine's task host. Agents change the world only through commands (nav targets, animation
//! triggers, facing) and signals, so a tick's result never depends on the thread count.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, PoisonError};

use concordia_core::external::{ExternalInputs, ExternalRecord};
use std::time::Instant;

use concordia_anim::AnimGraphPlayer;
use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use concordia_core::rng::{SimRng, processor_seed};
use concordia_nav::{NavAgent, NavArrived, NavMeshes, NavPathFailed};
use concordia_reflect::Reflect;
use concordia_scene::builtin::Transform;
use concordia_terra::{
    CommandBuffer, Component, Phase, Schedule, SystemCtx, View, World, processor,
};
use serde::{Deserialize, Serialize};

use crate::agent::{RunningTrees, add_prepare};
use crate::asking::{Ask, Asking, Queries, QueryCursor, QueryStats, add_queries};
use crate::call::{AiCalled, add_calls};
use crate::chase::{Chase, Home};
use crate::choosing::{Using, WantedAction};
use crate::circle::{Spot, Standing, add_places};
use crate::danger::{Alarms, Danger, add_dangers, dangers};
use crate::facing::{Moves, add_facing, turned};
use crate::group::{Member, add_groups, mates};
use crate::history::{HISTORY_TICKS, Happened, History, HistoryEntry, Thought};
use crate::llm::{
    LlmPoll, LlmRequest, LlmService, Pending, PlannerRequest, action_schema, validate_reply,
};
use crate::loading::Inbox;
use crate::moves::{Moving, Route, Step, is_move};
use crate::perception::{AiDamaged, switched_off};
use crate::profile::{Given, Profiles, add_profiles};
use crate::query::Place;
use crate::scorer::Scorer;
use crate::settings::{Actions, Following};
use crate::tick::{PlaceNow, WantedPlace, WantedTurn, stop};
use crate::turns::{Turn, Turns, add_turns};
use crate::{
    Acting, Agent, AiActAborted, AiActDone, AiActStarted, AiTell, BbValue, BehaviorTree,
    Blackboard, BtState, Memory, NodeKind, Pace, Status, TaskHost, TaskKind, Ticker,
};

/// The `ai.think` processor's name.
pub const THINK: &str = "ai.think";

/// An agent: the behavior tree it runs (a project path: `ai/guard.bt.ron`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.Brain", category = "AI", default)]
pub struct Brain {
    /// The tree.
    pub tree: String,
}

/// Signal: an agent chose (a selector's child, a utility or random pick) or started a task (D8).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(signal, name = "ai.Decision", category = "AI", default)]
pub struct AiDecision {
    /// The node (its index in the tree).
    pub node: u32,
    /// The child chosen (0 for a task).
    pub choice: u32,
    /// `selector`, `utility`, `random` or `task`.
    pub reason: String,
    /// What the chosen node is (`MoveTo`, `Selector`, …).
    pub kind: String,
}

/// Signal: an agent casts a skill (graphs or scripts make it happen).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(signal, name = "ai.Cast", category = "AI", default)]
pub struct AiCast {
    /// The skill.
    pub skill: String,
    /// Its target, if the key held one.
    pub target: Option<EntityId>,
}

/// Signal: an agent asks a graph to run.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(signal, name = "ai.Run", category = "AI", default)]
pub struct AiRun {
    /// The graph module.
    pub graph: String,
}

/// The loaded behavior trees, by project path, and the ones that failed to load (with why).
#[derive(Debug, Clone, Default)]
pub struct Trees {
    trees: Arc<BTreeMap<String, Arc<BehaviorTree>>>,
    failed: Arc<BTreeMap<String, String>>,
    scorers: Arc<BTreeMap<String, Scorer>>,
    /// What the trees changed at `revision` were before.
    replaced: Arc<BTreeMap<String, Arc<BehaviorTree>>>,
    revision: u64,
}

impl Trees {
    /// From `(path, tree)` pairs.
    pub fn from_trees(trees: impl IntoIterator<Item = (String, BehaviorTree)>) -> Self {
        Self::with_failures(trees.into_iter().collect(), BTreeMap::new())
    }

    /// Loaded trees and failures by path.
    pub fn with_failures(
        trees: BTreeMap<String, BehaviorTree>,
        failed: BTreeMap<String, String>,
    ) -> Self {
        Self {
            trees: Arc::new(trees.into_iter().map(|(k, t)| (k, Arc::new(t))).collect()),
            failed: Arc::new(failed),
            ..Self::default()
        }
    }

    /// With the Function graphs the trees score with, by project path.
    #[must_use]
    pub fn with_scorers(mut self, scorers: BTreeMap<String, Scorer>) -> Self {
        self.scorers = Arc::new(scorers);
        self
    }

    /// Taking over from `before`, whose changed trees it remembers.
    pub(crate) fn after(mut self, before: &Self) -> Self {
        let changed = before.trees.iter().filter(|(path, old)| {
            let new = self.trees.get(*path);
            new.is_some_and(|new| new != *old)
        });
        let replaced: BTreeMap<_, _> = changed.map(|(p, t)| (p.clone(), t.clone())).collect();
        self.revision = before.revision + u64::from(!replaced.is_empty());
        self.replaced = Arc::new(replaced);
        self
    }

    /// Counts the times trees changed during play.
    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    /// The tree at `path` before the last change, if that change was to it.
    pub(crate) fn replaced(&self, path: &str) -> Option<&Arc<BehaviorTree>> {
        self.replaced.get(path)
    }

    /// The tree at `path`, or why there is none.
    pub fn get(&self, path: &str) -> Result<&Arc<BehaviorTree>, String> {
        self.trees
            .get(path)
            .ok_or_else(|| match self.failed.get(path) {
                Some(reason) => format!("{path} didn't load: {reason}"),
                None => format!(
                    "no behavior tree {path} is loaded; list trees that first appear in play in [ai] preload"
                ),
            })
    }
}

/// The last tick's thinking (not hashed: it holds wall time).
#[derive(Debug, Clone, Copy, Default)]
pub struct AiStats {
    /// Agents that re-thought.
    pub thought: u32,
    /// Microseconds `ai.think` took.
    pub micros: u64,
}

/// Where the time-slicing rotation resumes.
#[derive(Debug, Clone, Copy, Default)]
pub struct AiCursor(pub usize);

/// `[ai]` settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AiConfig {
    /// Agents that re-think a tick (the rest keep running their tasks).
    pub agents_per_tick: u32,
    /// Perceivers that look a tick (sight rays serialize on physics; all still hear and feel).
    pub sight_per_tick: u32,
    /// Position-query points judged a tick.
    pub query_points_per_tick: u32,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            agents_per_tick: 64,
            sight_per_tick: 64,
            query_points_per_tick: 256,
        }
    }
}

/// Inserts the resources `ai.think` keeps (call once on a play world).
pub fn insert_ai_resources(world: &mut World) {
    world.insert_resource(AiStats::default());
    world.insert_resource(AiCursor::default());
    world.insert_resource(RunningTrees::default());
    world.insert_resource(QueryCursor::default());
    world.insert_resource(QueryStats::default());
    if world.resource::<Queries>().is_none() {
        world.insert_resource(Queries::default());
    }
    world.insert_resource(crate::perception::SenseCursor::default());
    if world.resource::<Trees>().is_none() {
        world.insert_resource(Trees::default());
    }
    if world.resource::<History>().is_none() {
        world.insert_resource(History::default());
    }
    if world.resource::<Profiles>().is_none() {
        world.insert_resource(Profiles::default());
    }
    if world.resource::<LlmService>().is_none() {
        world.insert_resource(LlmService::default());
    }
    if world.resource::<ExternalInputs>().is_none() {
        world.insert_resource(ExternalInputs::default());
    }
}

/// Adds `ai.profiles`, `ai.prepare`, `ai.sense`, `ai.calls`, `ai.groups`, `ai.query`, `ai.turns`, `ai.places`,
/// `ai.dangers`, `ai.face` and
/// then `ai.think` to `PostPhysics`.
pub fn add_ai_processors(schedule: &mut Schedule, config: AiConfig) {
    add_ai_processors_with(schedule, config, None);
}

/// [`add_ai_processors`], with profiles edited during play arriving through `inbox`.
pub(crate) fn add_ai_processors_with(
    schedule: &mut Schedule,
    config: AiConfig,
    inbox: Option<Arc<Inbox>>,
) {
    add_profiles(schedule, inbox);
    add_prepare(schedule);
    crate::perception::add_perception(schedule, config);
    add_queries(schedule, config);
    add_turns(schedule);
    add_groups(schedule);
    add_places(schedule);
    add_calls(schedule);
    add_dangers(schedule);
    add_facing(schedule);
    schedule.add_processor(
        processor(THINK, Phase::PostPhysics)
            .reads::<Brain>()
            .writes::<Blackboard>()
            .writes::<BtState>()
            .reads::<Transform>()
            .reads::<NavAgent>()
            .reads::<AnimGraphPlayer>()
            .reads::<Agent>()
            .reads::<Given>()
            .reads::<Acting>()
            .reads::<Asking>()
            .reads::<Turns>()
            .reads::<Standing>()
            .reads::<Member>()
            .reads::<Moves>()
            .reads::<Moving>()
            .reads::<Route>()
            .reads::<Danger>()
            .reads::<Alarms>()
            .reads_resource::<NavMeshes>()
            .reads_resource::<Queries>()
            .reads::<Memory>()
            .reads::<Following>()
            .reads::<Chase>()
            .reads::<Home>()
            .reads::<Actions>()
            .reads::<Using>()
            .receives::<AiDamaged>()
            .receives::<AiActDone>()
            .receives::<NavArrived>()
            .receives::<NavPathFailed>()
            .reads_resource::<Trees>()
            .reads_resource::<SimRng>()
            .writes_resource::<AiStats>()
            .writes_resource::<History>()
            .writes_resource::<AiCursor>()
            .writes_resource::<RunningTrees>()
            .reads_resource::<LlmService>()
            .writes_resource::<ExternalInputs>()
            .server_only()
            .run(move |view: &mut View<'_>, ctx: &SystemCtx<'_>| think(view, ctx, config)),
    );
}

/// What every agent's host reads (shared, read only).
pub(crate) struct Shared {
    transforms: BTreeMap<EntityId, Transform>,
    navs: BTreeMap<EntityId, NavAgent>,
    anims: BTreeMap<EntityId, AnimGraphPlayer>,
    /// Agents that arrived: for which goal, and whether only at the closest reachable point.
    pub(crate) arrived: BTreeMap<EntityId, (Vec3, bool)>,
    /// Agents without a path, and to which goal.
    pub(crate) failed: BTreeMap<EntityId, Vec3>,
    /// The game's answers to actions.
    done: BTreeMap<EntityId, Vec<AiActDone>>,
    chosen: BTreeSet<EntityId>,
    /// Agents whose intelligence is off.
    off: BTreeSet<EntityId>,
    /// Agents whose tree was swapped, with the one they ran before (none: it hadn't loaded).
    swapped: BTreeMap<EntityId, Option<Arc<BehaviorTree>>>,
    /// The chosen agents' actions and memories.
    acting: BTreeMap<EntityId, Acting>,
    asking: BTreeMap<EntityId, Asking>,
    turns: BTreeMap<EntityId, Turns>,
    standing: BTreeMap<EntityId, Standing>,
    /// Everyone in a group.
    members: BTreeMap<EntityId, Member>,
    moves: BTreeMap<EntityId, Moves>,
    moving: BTreeMap<EntityId, Moving>,
    pub(crate) routes: BTreeMap<EntityId, Route>,
    pub(crate) dangers: BTreeMap<EntityId, (Danger, Transform)>,
    pub(crate) alarms: BTreeMap<EntityId, Alarms>,
    pub(crate) meshes: NavMeshes,
    queries: Queries,
    pub(crate) memories: BTreeMap<EntityId, Memory>,
    pub(crate) following: BTreeMap<EntityId, Following>,
    chases: BTreeMap<EntityId, Chase>,
    pub(crate) homes: BTreeMap<EntityId, Home>,
    pub(crate) actions: BTreeMap<EntityId, Actions>,
    using: BTreeMap<EntityId, Using>,
    /// Who was hurt this tick, and by whom.
    pub(crate) hurt: BTreeSet<(EntityId, EntityId)>,
    trees: Trees,
    pub(crate) seed: u64,
    pub(crate) tick: u64,
    pub(crate) dt: f32,
    llm: LlmService,
    external: ExternalInputs,
    /// External outputs applied this tick (appended to the world's log, in order, afterwards).
    applied: Mutex<Vec<ExternalRecord>>,
    /// What each agent did this tick.
    history: Mutex<Vec<Thought>>,
}

fn think(view: &mut View<'_>, ctx: &SystemCtx<'_>, config: AiConfig) {
    let start = Instant::now();
    let Some(shared) = gather(view, ctx, config) else {
        return;
    };
    let thought = shared.chosen.len() as u32;
    if let Ok(query) = view.query::<(&Brain, &mut Blackboard, &mut BtState)>() {
        query.par_for_each_deferred(
            ctx.jobs,
            NonZeroUsize::new(32).unwrap_or(NonZeroUsize::MIN),
            |commands, id, (brain, bb, state)| {
                if shared.chosen.contains(&id) {
                    think_one(&shared, commands, id, brain, bb, state);
                }
            },
        );
    }
    let mut applied = shared
        .applied
        .into_inner()
        .unwrap_or_else(PoisonError::into_inner);
    applied.sort_by(|a, b| a.source.cmp(&b.source));
    if let Ok(log) = view.resource_mut::<ExternalInputs>() {
        for r in applied {
            log.apply(r.tick, &r.source, &r.payload);
        }
    }
    let did = shared.history.into_inner();
    let did = did.unwrap_or_else(PoisonError::into_inner);
    remember(view, shared.tick, shared.swapped.keys(), did);
    if let Ok(stats) = view.resource_mut::<AiStats>() {
        *stats = AiStats {
            thought,
            micros: start.elapsed().as_micros() as u64,
        };
    }
}

/// Keeps what every agent did and learned this tick; `swapped` have another tree.
fn remember<'a>(
    view: &mut View<'_>,
    tick: u64,
    swapped: impl Iterator<Item = &'a EntityId>,
    did: Vec<Thought>,
) {
    let Ok(history) = view.resource_mut::<History>() else {
        return;
    };
    let mut history = std::mem::take(history);
    swapped.for_each(|id| history.restart(*id));
    for thought in did {
        history.add(tick, thought);
    }
    if let Ok(q) = view.query::<&Blackboard>() {
        q.for_each(|id, bb| history.learn(tick, id, bb));
    }
    history.forget_before(tick.saturating_sub(HISTORY_TICKS));
    if let Ok(kept) = view.resource_mut::<History>() {
        *kept = history;
    }
}

/// Everything agents read this tick, and who re-thinks (the rotation's next agents, plus every
/// agent whose task heard back: a signal lasts one tick).
fn gather(view: &mut View<'_>, ctx: &SystemCtx<'_>, config: AiConfig) -> Option<Shared> {
    let trees = view.resource::<Trees>().ok()?.clone();
    let seed = base_seed(view);
    let mut transforms = BTreeMap::new();
    view.query::<&Transform>().ok()?.for_each(|id, t| {
        transforms.insert(id, *t);
    });
    let mut navs = BTreeMap::new();
    view.query::<&NavAgent>().ok()?.for_each(|id, n| {
        navs.insert(id, n.clone());
    });
    let mut anims = BTreeMap::new();
    view.query::<&AnimGraphPlayer>().ok()?.for_each(|id, a| {
        anims.insert(id, a.clone());
    });
    let arrived: BTreeMap<EntityId, (Vec3, bool)> = view
        .signals::<NavArrived>()
        .ok()?
        .iter()
        .map(|(id, a)| (*id, (a.target, a.partial)))
        .collect();
    let failed: BTreeMap<EntityId, Vec3> = view
        .signals::<NavPathFailed>()
        .ok()?
        .iter()
        .map(|(id, s)| (*id, s.target))
        .collect();
    let mut done: BTreeMap<EntityId, Vec<AiActDone>> = BTreeMap::new();
    for (id, answer) in view.signals::<AiActDone>().ok()? {
        done.entry(*id).or_default().push(answer.clone());
    }
    let off = switched_off(view);
    let swapped = swapped_trees(view, &trees)?;
    let mut agents = Vec::new();
    view.query::<&Brain>().ok()?.for_each(|id, _| {
        if !off.contains(&id) {
            agents.push(id);
        }
    });
    agents.sort();
    let cursor = view.resource::<AiCursor>().map_or(0, |c| c.0);
    let n = agents.len();
    let take = (config.agents_per_tick as usize).min(n);
    let mut chosen: BTreeSet<EntityId> =
        (0..take).map(|k| agents[(cursor + k) % n.max(1)]).collect();
    chosen.extend(
        agents
            .iter()
            .filter(|a| arrived.contains_key(a) || failed.contains_key(a) || done.contains_key(a)),
    );
    if let Ok(q) = view.query::<&Asking>() {
        q.for_each(|id, asking| {
            if asking.any_done() && !off.contains(&id) {
                chosen.insert(id);
            }
        });
    }
    if let Ok(q) = view.query::<&Turns>() {
        q.for_each(|id, turns| {
            if turns.news && !off.contains(&id) {
                chosen.insert(id);
            }
        });
    }
    let hurt: BTreeSet<(EntityId, EntityId)> = view
        .signals::<AiDamaged>()
        .ok()?
        .iter()
        .map(|(id, by)| (*id, by.source))
        .collect();
    // A blow ends a rest at once, whoever's turn it is to think.
    if !hurt.is_empty()
        && let Ok(q) = view.query::<&Chase>()
    {
        q.for_each(|id, chase| {
            let ends = chase.rests.iter().any(|r| hurt.contains(&(id, r.from)));
            if ends && !off.contains(&id) {
                chosen.insert(id);
            }
        });
    }
    if let Ok(q) = view.query::<&Alarms>() {
        q.for_each(|id, alarms| {
            if !off.contains(&id) && alarms.noticed(ctx.tick.0).next().is_some() {
                chosen.insert(id);
            }
        });
    }
    // Stopping isn't time-sliced: an actor switched off or given another tree stops this tick.
    chosen.extend(swapped.keys());
    chosen.extend(still_running(view, &off));
    if let Ok(c) = view.resource_mut::<AiCursor>() {
        c.0 = if n == 0 { 0 } else { (cursor + take) % n };
    }
    let acting = components_of::<Acting>(view, &chosen);
    let asking = components_of::<Asking>(view, &chosen);
    let turns = components_of::<Turns>(view, &chosen);
    let standing = components_of::<Standing>(view, &chosen);
    let moves = components_of::<Moves>(view, &chosen);
    let moving = components_of::<Moving>(view, &chosen);
    let alarms = components_of::<Alarms>(view, &chosen);
    let dangers = dangers(view);
    let mut routes = BTreeMap::new();
    view.query::<&Route>().ok()?.for_each(|id, r| {
        routes.insert(id, r.clone());
    });
    let mut members = BTreeMap::new();
    view.query::<&Member>().ok()?.for_each(|id, m| {
        members.insert(id, m.clone());
    });
    let memories = components_of::<Memory>(view, &chosen);
    let following = components_of::<Following>(view, &chosen);
    let chases = components_of::<Chase>(view, &chosen);
    let homes = components_of::<Home>(view, &chosen);
    let actions = components_of::<Actions>(view, &chosen);
    let using = components_of::<Using>(view, &chosen);
    Some(Shared {
        transforms,
        navs,
        anims,
        arrived,
        failed,
        done,
        chosen,
        off,
        swapped,
        acting,
        asking,
        turns,
        standing,
        members,
        moves,
        moving,
        routes,
        dangers,
        alarms,
        meshes: view.resource::<NavMeshes>().cloned().unwrap_or_default(),
        queries: view.resource::<Queries>().cloned().unwrap_or_default(),
        memories,
        following,
        chases,
        homes,
        actions,
        using,
        hurt,
        trees,
        seed,
        tick: ctx.tick.0,
        dt: ctx.dt,
        llm: view.resource::<LlmService>().cloned().unwrap_or_default(),
        external: view
            .resource::<ExternalInputs>()
            .cloned()
            .unwrap_or_default(),
        applied: Mutex::new(Vec::new()),
        history: Mutex::new(Vec::new()),
    })
}

/// The world's seed, as processors derive theirs from it.
pub(crate) fn base_seed(view: &View<'_>) -> u64 {
    view.resource::<SimRng>().ok().map_or(0, |r| {
        u64::from_le_bytes(r.seed()[..8].try_into().unwrap_or_default())
    })
}

/// Notes every brain's tree; those with another tree or profile than last tick, or whose tree was
/// applied again, with their old tree.
fn swapped_trees(
    view: &mut View<'_>,
    trees: &Trees,
) -> Option<BTreeMap<EntityId, Option<Arc<BehaviorTree>>>> {
    let mut running = std::mem::take(view.resource_mut::<RunningTrees>().ok()?);
    let applied = running.applied(trees.revision());
    let mut profiles = BTreeMap::new();
    view.query::<&Given>().ok()?.for_each(|id, given| {
        profiles.insert(id, given.profile.clone());
    });
    let mut swapped = BTreeMap::new();
    let mut brains = BTreeSet::new();
    view.query::<&Brain>().ok()?.for_each(|id, brain| {
        brains.insert(id);
        let other = running.note(id, &brain.tree, profiles.get(&id).map_or("", |p| p));
        let path = other.as_deref().unwrap_or(&brain.tree);
        let edited = trees.replaced(path).filter(|_| applied);
        if other.is_some() || edited.is_some() {
            let old = edited.or_else(|| trees.get(path).ok());
            swapped.insert(id, old.cloned());
        }
    });
    running.retain(&brains);
    *view.resource_mut::<RunningTrees>().ok()? = running;
    Some(swapped)
}

/// The agents of `off` whose tree still runs something.
fn still_running(view: &mut View<'_>, off: &BTreeSet<EntityId>) -> Vec<EntityId> {
    let ids: Vec<EntityId> = off.iter().copied().collect();
    let mut running = Vec::new();
    if let Ok(q) = view.query::<&BtState>() {
        q.for_each_of(&ids, |id, state| {
            if state.nodes.iter().any(|n| n.running) {
                running.push(id);
            }
        });
    }
    running
}

/// Copies of component `T` of `ids`.
fn components_of<T: Component + Clone>(
    view: &mut View<'_>,
    ids: &BTreeSet<EntityId>,
) -> BTreeMap<EntityId, T> {
    let ids: Vec<EntityId> = ids.iter().copied().collect();
    let mut out = BTreeMap::new();
    if let Ok(q) = view.query::<&T>() {
        q.for_each_of(&ids, |id, value| {
            out.insert(id, value.clone());
        });
    }
    out
}

/// One agent's tick: it stops what a switch or swap ended, then its tree runs over its blackboard
/// and its decisions go out as signals.
fn think_one(
    shared: &Shared,
    commands: &mut CommandBuffer,
    id: EntityId,
    brain: &Brain,
    bb: &mut Blackboard,
    state: &mut BtState,
) {
    let mut host = EngineHost::new(shared, commands, id);
    let before = state.running();
    host.end_rests();
    let off = shared.off.contains(&id);
    if let Some(old) = shared.swapped.get(&id) {
        if let Some(old) = old {
            stop(old, state, &mut host);
            host.report(old, None);
        }
        host.turns.held.clear();
        host.standing.spots.clear();
        host.moving.steps.clear();
        host.chase = Chase::default();
        host.using.picked.clear();
        *state = BtState::default();
        if let Ok(tree) = shared.trees.get(&brain.tree) {
            bb.rebase(tree);
        }
    }
    if let Ok(tree) = shared.trees.get(&brain.tree) {
        if off {
            stop(tree, state, &mut host);
        } else {
            run_tree(shared, &mut host, tree, bb, state);
        }
        let running = state.running();
        if running != before || !host.happened.is_empty() {
            host.report(tree, Some(running));
        }
    }
    host.settle(state);
    host.finish();
}

/// Ticks an agent's tree and raises its decisions.
fn run_tree(
    shared: &Shared,
    host: &mut EngineHost<'_>,
    tree: &BehaviorTree,
    bb: &mut Blackboard,
    state: &mut BtState,
) {
    let id = host.id;
    // A time-sliced agent catches up on the ticks it skipped.
    let skipped = match state.last_tick {
        0 => 1,
        last => shared.tick.saturating_sub(last).max(1),
    };
    state.last_tick = shared.tick;
    let mut rng = SimRng::new(processor_seed(shared.seed, shared.tick, THINK)).fork(stream(id));
    let mut decisions = Vec::new();
    let dt = shared.dt * skipped as f32;
    host.elapsed = dt;
    Ticker {
        tree,
        state,
        bb,
        host: &mut *host,
        rng: &mut rng,
        dt,
        decisions: &mut decisions,
    }
    .tick();
    for d in decisions {
        let kind = kind_name(&tree.nodes[d.choice_node(tree) as usize].kind);
        host.commands.signal(
            id,
            AiDecision {
                node: d.node,
                choice: d.choice,
                reason: d.reason,
                kind,
            },
        );
    }
}

/// A per-entity random stream.
pub(crate) fn stream(id: EntityId) -> u64 {
    let uuid = id.as_uuid();
    u64::from_le_bytes(uuid.as_bytes()[8..].try_into().unwrap_or_default())
}

/// A node kind's short name (`Selector`, `MoveTo`, …).
fn kind_name(kind: &NodeKind) -> String {
    let full = match kind {
        NodeKind::Task(task) => format!("{task:?}"),
        other => format!("{other:?}"),
    };
    full.split([' ', '{', '('])
        .next()
        .unwrap_or_default()
        .to_owned()
}

impl crate::Decision {
    /// The node the decision picked: the chosen child of a selector, or the task itself.
    fn choice_node(&self, tree: &BehaviorTree) -> u32 {
        match self.reason.as_str() {
            "task" => self.node,
            _ => tree
                .children(self.node)
                .nth(self.choice as usize)
                .unwrap_or(self.node),
        }
    }
}

/// Runs a tree's engine tasks for one agent through commands and signals.
pub(crate) struct EngineHost<'a> {
    pub(crate) id: EntityId,
    pub(crate) shared: &'a Shared,
    pub(crate) own: Option<&'a Transform>,
    commands: &'a mut CommandBuffer,
    pub(crate) nav: Option<NavAgent>,
    /// Seconds since the agent last thought.
    elapsed: f32,
    pub(crate) acting: Acting,
    acting_changed: bool,
    asking: Asking,
    asking_changed: bool,
    pub(crate) turns: Turns,
    /// Turns this think asked for.
    pub(crate) asked: Vec<Turn>,
    pub(crate) chase: Chase,
    pub(crate) using: Using,
    standing: Standing,
    pub(crate) moving: Moving,
    /// The agent's speed changed this think.
    pub(crate) pace_changed: bool,
    /// What its tree did this think, with the reason the engine gave.
    happened: Vec<(Happened, &'static str)>,
    /// Why the task now ending failed.
    why: &'static str,
}

impl<'a> EngineHost<'a> {
    fn new(shared: &'a Shared, commands: &'a mut CommandBuffer, id: EntityId) -> Self {
        Self {
            id,
            shared,
            own: shared.transforms.get(&id),
            commands,
            nav: shared.navs.get(&id).cloned(),
            elapsed: shared.dt,
            acting: shared.acting.get(&id).cloned().unwrap_or_default(),
            acting_changed: false,
            asking: shared.asking.get(&id).cloned().unwrap_or_default(),
            asking_changed: false,
            turns: shared.turns.get(&id).cloned().unwrap_or_default(),
            asked: Vec::new(),
            chase: shared.chases.get(&id).cloned().unwrap_or_default(),
            using: shared.using.get(&id).cloned().unwrap_or_default(),
            standing: shared.standing.get(&id).cloned().unwrap_or_default(),
            moving: shared.moving.get(&id).cloned().unwrap_or_default(),
            pace_changed: false,
            happened: Vec::new(),
            why: "",
        }
    }

    /// Keeps the turns and places whose branch still runs, and a spot in the queue only for turns
    /// it still wants.
    fn settle(&mut self, state: &BtState) {
        let running = |node: u32| state.nodes.get(node as usize).is_some_and(|n| n.running);
        self.turns.held.retain(|t| running(t.node));
        self.standing.spots.retain(|s| running(s.node));
        self.moving.settle(state);
        self.turns.waiting = std::mem::take(&mut self.asked);
        self.turns.news = false;
    }

    /// Fails, and says why in the actor's history.
    pub(crate) fn fail(&mut self, why: &'static str) -> Status {
        self.why = why;
        Status::Failure
    }

    /// Hands what `tree` did to the history, and what of it runs now (`None`: it is over).
    fn report(&mut self, tree: &BehaviorTree, running: Option<Vec<u32>>) {
        let tick = self.shared.tick;
        let happened = std::mem::take(&mut self.happened);
        let entries: Vec<HistoryEntry> = happened
            .into_iter()
            .map(|(what, why)| {
                let node = match &what {
                    Happened::Chose { node, .. }
                    | Happened::Started(node)
                    | Happened::Ended { node, .. }
                    | Happened::Stopped { node, .. } => *node,
                };
                let node = tree.nodes.get(node as usize);
                let about = node.map(|n| (kind_name(&n.kind), n.name.clone()));
                HistoryEntry::new(tick, what, about.unwrap_or_default(), why)
            })
            .collect();
        let log = self.shared.history.lock();
        log.unwrap_or_else(PoisonError::into_inner).push(Thought {
            id: self.id,
            entries,
            running,
        });
    }

    /// Writes back the actions, queries, turns and places it waits for or has.
    fn finish(self) {
        if self.acting_changed {
            self.commands.insert(self.id, self.acting);
        }
        if self.asking_changed {
            self.commands.insert(self.id, self.asking);
        }
        let before = self.shared.turns.get(&self.id);
        if before.map_or(self.turns != Turns::default(), |b| *b != self.turns) {
            self.commands.insert(self.id, self.turns);
        }
        let before = self.shared.chases.get(&self.id);
        if before.map_or(self.chase != Chase::default(), |b| *b != self.chase) {
            self.commands.insert(self.id, self.chase);
        }
        let before = self.shared.using.get(&self.id);
        if before.map_or(self.using != Using::default(), |b| *b != self.using) {
            self.commands.insert(self.id, self.using);
        }
        let before = self.shared.standing.get(&self.id);
        if before.map_or(self.standing != Standing::default(), |b| {
            *b != self.standing
        }) {
            self.commands.insert(self.id, self.standing);
        }
        let before = self.shared.moving.get(&self.id);
        if before.map_or(self.moving != Moving::default(), |b| *b != self.moving) {
            self.commands.insert(self.id, self.moving);
        }
    }
}

/// Moving and turning.
impl EngineHost<'_> {
    /// The point a key names: a `Vec3`, or an entity's position.
    fn point(&self, bb: &Blackboard, key: &str) -> Option<Vec3> {
        match bb.get(key)? {
            BbValue::Vec3(v) => Some(Vec3::from_array(*v)),
            BbValue::Entity(e) => self.shared.transforms.get(e).map(|t| t.translation),
            _ => None,
        }
    }

    /// Whether it arrived at its present goal this tick (true: only as near as it can get). An
    /// arrival at an earlier goal doesn't count.
    pub(crate) fn arrival(&self) -> Option<bool> {
        let (goal, partial) = self.shared.arrived.get(&self.id)?;
        self.aims_at(*goal).then_some(*partial)
    }

    /// Whether there turned out to be no way to its present goal.
    pub(crate) fn path_failed(&self) -> bool {
        let goal = self.shared.failed.get(&self.id);
        goal.is_some_and(|g| self.aims_at(*g))
    }

    fn aims_at(&self, goal: Vec3) -> bool {
        self.nav.as_ref().is_none_or(|n| n.target == Some(goal))
    }

    /// Whether the agent already stands within its arrival distance of `p` (navigation would
    /// never raise `NavArrived` for it).
    pub(crate) fn already_at(&self, p: Vec3) -> bool {
        match (self.nav.as_ref(), self.own) {
            (Some(nav), Some(own)) => nav.near(own.translation, p, nav.target_desired_distance),
            _ => false,
        }
    }

    /// Sets how fast it goes from its next goal on, if its `ai.Moves` says.
    pub(crate) fn set_pace(&mut self, pace: Pace) {
        let speed = self.shared.moves.get(&self.id).map_or(0.0, |m| match pace {
            Pace::Walk => m.walk,
            Pace::Run => m.run,
        });
        if let Some(nav) = self.nav.as_mut()
            && speed > 0.0
            && nav.max_speed != speed
        {
            nav.max_speed = speed;
            self.pace_changed = true;
        }
    }

    pub(crate) fn set_nav_target(&mut self, target: Option<Vec3>) -> bool {
        let Some(nav) = self.nav.as_mut() else {
            return false;
        };
        nav.target = target;
        let nav = nav.clone();
        self.commands.insert(self.id, nav);
        true
    }

    /// Where the agent believes a key's target is: where it last sensed an entity it remembers,
    /// else [`Self::point`].
    pub(crate) fn believed_point(&self, bb: &Blackboard, key: &str) -> Option<Vec3> {
        let remembered = match bb.get(key)? {
            BbValue::Entity(e) => self
                .shared
                .memories
                .get(&self.id)
                .and_then(|m| m.entries.iter().find(|r| r.entity == *e)),
            _ => None,
        };
        match remembered {
            Some(r) => Some(Vec3::from_array(r.position)),
            None => self.point(bb, key),
        }
    }

    /// Walks after a target that may move. At the place it last sensed a target that has gone, it
    /// waits until its memory fades.
    pub(crate) fn keep_up(&mut self, bb: &Blackboard, key: &str) -> Status {
        let Some(goal) = self.believed_point(bb, key) else {
            self.set_nav_target(None);
            return self.fail("it has no target");
        };
        if self.point(bb, key).is_some_and(|p| self.already_at(p)) {
            self.set_nav_target(None);
            return Status::Success;
        }
        let Some(nav) = self.nav.as_ref() else {
            return Status::Failure;
        };
        let aimed = nav
            .target
            .is_some_and(|t| nav.near(t, goal, nav.target_desired_distance));
        if !aimed {
            self.set_nav_target(Some(goal));
        } else if self.arrival() == Some(true) {
            // As close as it can get, and that isn't close enough.
            self.set_nav_target(None);
            return self.fail("it can't get any closer");
        }
        Status::Running
    }

    /// Turns toward a key's target, at most `speed` degrees a second (0: at once).
    fn turn(&mut self, bb: &Blackboard, key: &str, speed: f32, seconds: f32) -> Status {
        let (Some(p), Some(own)) = (self.point(bb, key), self.own) else {
            return Status::Failure;
        };
        let step = match speed == 0.0 {
            true => std::f32::consts::TAU,
            false => speed.to_radians() * seconds,
        };
        let Some((yaw, there)) = turned(own, p, step) else {
            return Status::Success;
        };
        let mut t = *own;
        t.rotation = Quat::from_rotation_y(yaw);
        self.commands.insert(self.id, t);
        if there {
            Status::Success
        } else {
            Status::Running
        }
    }
}

/// Position queries (ADR-0301).
impl EngineHost<'_> {
    /// Where the agent believes a key's entity or point is, and where it faces.
    fn place_of(&self, bb: &Blackboard, key: &str) -> Option<Place> {
        let position = self.believed_point(bb, key)?;
        match bb.get(key)? {
            BbValue::Entity(e) => {
                let t = self.shared.transforms.get(e)?;
                Some(Place::entity(*e, position, t.rotation))
            }
            _ => Some(Place::point(position)),
        }
    }

    fn start_query(&mut self, node: u32, path: &str, bb: &Blackboard) -> Status {
        let (Ok(query), Some(own)) = (self.shared.queries.get(path), self.own) else {
            return Status::Failure;
        };
        let me = Place::of(self.id, own);
        let mates = mates(self.id, &self.shared.members)
            .filter_map(|m| self.shared.transforms.get(&m))
            .map(|t| t.translation.to_array())
            .collect();
        let Ok(places) = query.places(me, mates, |key| self.place_of(bb, key)) else {
            return Status::Failure;
        };
        self.asking.waiting.push(Ask {
            node,
            query: path.to_owned(),
            places,
            next: 0,
            best: None,
            done: false,
        });
        self.asking_changed = true;
        Status::Running
    }

    fn await_query(&mut self, node: u32, key: &str, bb: &mut Blackboard) -> Status {
        let best = match self.asking.of(node) {
            None => return Status::Failure,
            Some(ask) if !ask.done => return Status::Running,
            Some(ask) => ask.best,
        };
        self.drop_query(node);
        match best.map(|b| bb.set(key, BbValue::Vec3(b.position))) {
            Some(Ok(())) => Status::Success,
            _ => Status::Failure,
        }
    }

    fn drop_query(&mut self, node: u32) {
        self.asking_changed |= self.asking.end(node);
    }
}

/// Acting together (ADR-0300).
impl EngineHost<'_> {
    fn call_out(&mut self, topic: &str, about_key: &str, bb: &Blackboard) -> Status {
        let about = match bb.get(about_key) {
            Some(BbValue::Entity(e)) => Some(*e),
            _ => None,
        };
        if !about_key.is_empty() && about.is_none() {
            return Status::Failure;
        }
        let believed = self.believed_point(bb, about_key);
        let call = AiCalled {
            topic: topic.to_owned(),
            about,
            about_position: believed.map(|p| p.to_array()),
            ..AiCalled::default()
        };
        self.commands.signal(self.id, call);
        Status::Success
    }

    fn share(&mut self, key: &str, group_key: &str, bb: &Blackboard) -> Status {
        let member = self.shared.members.get(&self.id);
        let Some(group) = member.and_then(|m| m.group) else {
            return Status::Failure;
        };
        let tell = AiTell {
            key: group_key.to_owned(),
            value: bb.get(key).cloned().unwrap_or_default(),
        };
        self.commands.signal(group, tell);
        Status::Success
    }
}

/// Actions the game carries out (ADR-0302).
impl EngineHost<'_> {
    pub(crate) fn start_act(
        &mut self,
        node: u32,
        action: &str,
        target_key: &str,
        bb: &Blackboard,
    ) -> Status {
        let target = match bb.get(target_key) {
            Some(BbValue::Entity(e)) => Some(*e),
            _ => None,
        };
        if !target_key.is_empty() && target.is_none() {
            return Status::Failure;
        }
        let act = self.acting.start(node, action, self.shared.tick);
        self.acting_changed = true;
        self.commands.signal(
            self.id,
            AiActStarted {
                act,
                action: action.to_owned(),
                target,
            },
        );
        Status::Running
    }

    pub(crate) fn await_act(&mut self, node: u32, limit_seconds: f32) -> Status {
        let Some(waiting) = self.acting.of(node) else {
            return Status::Failure;
        };
        let answers = self.shared.done.get(&self.id);
        if let Some(answer) = answers.and_then(|a| a.iter().find(|d| d.act == waiting.act)) {
            let success = answer.success;
            if let Some(ended) = self.acting.end(node) {
                self.cool(&ended.action);
            }
            self.acting_changed = true;
            return match success {
                true => Status::Success,
                false => self.fail("the game said it failed"),
            };
        }
        let waited = self.shared.tick.saturating_sub(waiting.started) as f32 * self.shared.dt;
        if limit_seconds > 0.0 && waited + 1e-4 >= limit_seconds {
            tracing::warn!(target: "concordia::ai", entity = %self.id, action = %waiting.action, limit_seconds, "the game never answered this act with ai.ActDone; it fails");
            self.drop_act(node);
            return self.fail("the game never answered");
        }
        Status::Running
    }

    /// Stops waiting for `node`'s action and tells the game.
    pub(crate) fn drop_act(&mut self, node: u32) {
        if let Some(w) = self.acting.end(node) {
            self.acting_changed = true;
            self.cool(&w.action);
            self.commands.signal(
                self.id,
                AiActAborted {
                    act: w.act,
                    action: w.action,
                },
            );
        }
    }
}

impl EngineHost<'_> {
    /// Who asked (the source of the answer in the external log).
    fn source(&self, node: u32) -> String {
        format!("llm:{}:{node}", self.id)
    }

    /// Starts a plan: asks the provider (live), or waits for the recorded answer (replay).
    fn submit(
        &mut self,
        node: u32,
        goal: &str,
        deadline_ticks: u32,
        options: &[String],
        bb: &Blackboard,
    ) -> Status {
        let deadline = self.shared.tick + u64::from(deadline_ticks);
        let ticket = match (
            &self.shared.llm.provider,
            self.shared.external.is_playback(),
        ) {
            (_, true) => None,
            (Some(provider), false) => Some(provider.submit(LlmRequest::Planner(PlannerRequest {
                goal: goal.to_owned(),
                observation: serde_json::to_value(bb).unwrap_or_default(),
                action_schema: action_schema(options),
            }))),
            (None, false) => return Status::Failure,
        };
        self.shared
            .llm
            .pending()
            .insert((self.id, node), Pending { ticket, deadline });
        Status::Running
    }

    /// Checks a plan: a valid answer writes its action; an invalid, failed or late one fails.
    fn answer(&mut self, node: u32, options: &[String], key: &str, bb: &mut Blackboard) -> Status {
        let Some(pending) = self.shared.llm.pending().get(&(self.id, node)).copied() else {
            return Status::Failure;
        };
        let source = self.source(node);
        let tick = self.shared.tick;
        let payload = match (pending.ticket, &self.shared.llm.provider) {
            (None, _) => self
                .shared
                .external
                .recorded(tick, &source)
                .map(str::to_owned),
            (Some(ticket), Some(provider)) => match provider.poll(ticket) {
                LlmPoll::Pending => None,
                LlmPoll::Ready(text) => Some(text),
                LlmPoll::Failed(reason) => Some(format!("!error: {reason}")),
            },
            (Some(_), None) => Some("!error: no provider".to_owned()),
        };
        let Some(payload) = payload else {
            if tick >= pending.deadline {
                self.shared.llm.pending().remove(&(self.id, node));
                tracing::warn!(target: "concordia::ai", entity = %self.id, node, "plan timed out; the tree falls back");
                return Status::Failure;
            }
            return Status::Running;
        };
        self.shared.llm.pending().remove(&(self.id, node));
        self.shared
            .applied
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(ExternalRecord {
                tick,
                source,
                payload: payload.clone(),
            });
        match validate_reply(&payload, options).map(|action| bb.set(key, BbValue::Text(action))) {
            Ok(Ok(())) => Status::Success,
            Ok(Err(e)) => {
                tracing::warn!(target: "concordia::ai", entity = %self.id, node, error = %e, "plan key not written");
                Status::Failure
            }
            Err(why) => {
                tracing::warn!(target: "concordia::ai", entity = %self.id, node, %why, "invalid plan; the tree falls back");
                Status::Failure
            }
        }
    }
}

impl TaskHost for EngineHost<'_> {
    fn start(&mut self, node: u32, task: &TaskKind, bb: &mut Blackboard) -> Status {
        match task {
            TaskKind::Plan {
                goal,
                deadline_ticks,
                options,
                ..
            } => self.submit(node, goal, *deadline_ticks, options, bb),
            TaskKind::MoveTo { key, follow, pace } => {
                self.set_pace(*pace);
                match (*follow, self.point(bb, key)) {
                    (true, _) => self.follow(bb, key),
                    (false, Some(p)) if self.already_at(p) => Status::Success,
                    (false, Some(p)) if self.set_nav_target(Some(p)) => Status::Running,
                    _ => Status::Failure,
                }
            }
            TaskKind::PlayAnim { trigger } => match self.shared.anims.get(&self.id) {
                Some(anim) => {
                    let mut anim = anim.clone();
                    anim.triggers.push(trigger.clone());
                    self.commands.insert(self.id, anim);
                    Status::Success
                }
                None => Status::Failure,
            },
            // It turns from this tick on, however long ago the agent last thought.
            TaskKind::FaceTarget { key, turn_speed } => {
                let status = self.turn(bb, key, *turn_speed, self.shared.dt);
                if status == Status::Running && self.shared.moves.contains_key(&self.id) {
                    self.moving.note(Step {
                        node,
                        turns_itself: true,
                        ..Step::default()
                    });
                }
                status
            }
            TaskKind::FindPosition { query, .. } => self.start_query(node, query, bb),
            TaskKind::Call { topic, about_key } => self.call_out(topic, about_key, bb),
            TaskKind::Share { key, group_key } => self.share(key, group_key, bb),
            TaskKind::Act {
                action, target_key, ..
            } => match self.allows(action) {
                true => self.start_act(node, action, target_key, bb),
                false => self.fail("the action is off or cooling down"),
            },
            TaskKind::UseAction {
                target_key,
                approach,
                ..
            } => {
                let approach = *approach;
                self.start_use(
                    node,
                    WantedAction {
                        target_key,
                        approach,
                    },
                    bb,
                )
            }
            TaskKind::CastSkill { skill, target_key } => {
                let target = match bb.get(target_key) {
                    Some(BbValue::Entity(e)) => Some(*e),
                    _ => None,
                };
                self.commands.signal(
                    self.id,
                    AiCast {
                        skill: skill.clone(),
                        target,
                    },
                );
                Status::Success
            }
            TaskKind::RunGraph { graph } => {
                self.commands.signal(
                    self.id,
                    AiRun {
                        graph: graph.clone(),
                    },
                );
                Status::Success
            }
            task if is_move(task) => self.run_move(node, task, bb, true),
            // Host-defined tasks have no engine form.
            _ => Status::Failure,
        }
    }

    fn update(&mut self, node: u32, task: &TaskKind, bb: &mut Blackboard) -> Status {
        match task {
            TaskKind::Plan { options, key, .. } => self.answer(node, options, key, bb),
            TaskKind::MoveTo {
                key, follow: true, ..
            } => self.follow(bb, key),
            TaskKind::MoveTo { .. } if self.path_failed() => self.fail("there is no way there"),
            TaskKind::MoveTo { .. } if self.arrival().is_some() => Status::Success,
            TaskKind::MoveTo { .. } => Status::Running,
            TaskKind::FaceTarget { key, turn_speed } => {
                self.turn(bb, key, *turn_speed, self.elapsed)
            }
            TaskKind::FindPosition { key, .. } => self.await_query(node, key, bb),
            TaskKind::Act { limit_seconds, .. } => self.await_act(node, *limit_seconds),
            TaskKind::UseAction {
                target_key,
                approach,
                limit_seconds,
            } => {
                let approach = *approach;
                let wanted = WantedAction {
                    target_key,
                    approach,
                };
                self.go_on_using(node, wanted, *limit_seconds, bb)
            }
            task if is_move(task) => self.run_move(node, task, bb, false),
            _ => Status::Failure,
        }
    }

    fn abort(&mut self, node: u32, task: &TaskKind) {
        match task {
            TaskKind::MoveTo { .. } => {
                self.drop_search();
                self.set_nav_target(None);
            }
            TaskKind::Act { .. } => self.drop_act(node),
            TaskKind::UseAction { .. } => self.drop_use(node),
            TaskKind::FindPosition { .. } => self.drop_query(node),
            TaskKind::Plan { .. } => {
                self.shared.llm.pending().remove(&(self.id, node));
            }
            task if is_move(task) => self.halt(),
            _ => {}
        }
    }

    fn take_turn(&mut self, node: u32, wanted: WantedTurn<'_>, bb: &Blackboard) -> bool {
        let Some(BbValue::Entity(on)) = bb.get(wanted.key) else {
            return false;
        };
        let turn = Turn {
            node,
            on: *on,
            pool: wanted.pool.to_owned(),
            cost: wanted.cost,
            since: self.shared.tick,
        };
        self.turns.take(&mut self.asked, turn)
    }

    fn action_ready(&mut self, node: u32, wanted: WantedAction<'_>, bb: &Blackboard) -> bool {
        self.ready(node, wanted, bb)
    }

    fn log(&mut self, happened: Happened) {
        self.happened
            .push((happened, std::mem::take(&mut self.why)));
    }

    fn score_graph(&self, path: &str, bb: &Blackboard) -> f32 {
        let scorer = self.shared.trees.scorers.get(path);
        scorer.map_or(0.0, |s| s.score(bb))
    }

    fn has_turn(&self, node: u32) -> bool {
        self.turns.holds(node)
    }

    fn take_place(&mut self, node: u32, wanted: WantedPlace<'_>, bb: &Blackboard) -> bool {
        let Some(BbValue::Entity(around)) = bb.get(wanted.around) else {
            return false;
        };
        if self.own.is_none() || !self.shared.transforms.contains_key(around) {
            return false;
        }
        self.standing.spots.retain(|s| s.node != node);
        self.standing.spots.push(Spot {
            node,
            around: *around,
            radius: wanted.radius,
            at: None,
        });
        true
    }

    fn place(&self, node: u32) -> PlaceNow {
        match self.standing.spots.iter().find(|s| s.node == node) {
            Some(Spot { at: Some(at), .. }) => PlaceNow::At(*at),
            Some(_) => PlaceNow::Coming,
            None => PlaceNow::Gone,
        }
    }
}
