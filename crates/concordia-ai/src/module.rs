//! The `ai` engine module (M4 4.12b, M1, M11): registers the AI components and signals, loads
//! every brain's tree when play starts, runs `ai.think`, and serves `ai.inspect` and `ai.trace`.

use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_api::{
    ApiError, ApiErrorKind, CallCtx, Engine, EngineModule, EntityRef, Method, MethodInfo,
    PlaySetup, WorldSel,
};
use concordia_core::id::EntityId;
use concordia_core::math::Vec3;
use concordia_nav::{NavAgent, NavMeshes};
use concordia_physics::PhysicsQueries;
use concordia_reflect::{Reflect, RegistryError, TypeRegistry};
use concordia_scene::builtin::Transform;
use concordia_terra::{World, register_component};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::engine::{
    AiCast, AiDecision, AiRun, Trees, add_ai_processors_with, insert_ai_resources,
};
use crate::group::{Member, mates};
use crate::history::AiHistory;
use crate::loading::{LiveEdits, Loaded, load_query, load_tree};
use crate::profile::SettingNow;
use crate::profile_check::AiProfileCheck;
use crate::query::{JudgedPoint, Level, Place};
use crate::{
    AiConfig, BbValue, Blackboard, Brain, BtState, LlmProvider, LlmService, NodeKind, PositionQuery,
};

/// Runtime AI for a project (`[ai]`), with an optional LLM provider the game ships (none by
/// default: `Plan` tasks then fail at once and trees fall back).
#[derive(Clone, Default)]
pub struct AiModule {
    config: AiConfig,
    provider: Option<Arc<dyn LlmProvider>>,
    preload: Vec<String>,
    live: Option<Arc<LiveEdits>>,
}

impl std::fmt::Debug for AiModule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiModule")
            .field("config", &self.config)
            .field("provider", &self.provider.is_some())
            .field("preload", &self.preload)
            .field("live", &self.live.is_some())
            .finish()
    }
}

impl AiModule {
    /// With `config`.
    pub fn new(config: AiConfig) -> Self {
        Self {
            config,
            ..Self::default()
        }
    }

    /// Also loading `trees` and profiles when play starts: actors that appear in play, or are
    /// changed, find them without reading a file.
    #[must_use]
    pub fn with_preload(mut self, trees: Vec<String>) -> Self {
        self.preload = trees;
        self
    }

    /// With profiles that follow their files during play (development only: a shipped game never
    /// reads a file in play).
    #[must_use]
    pub fn with_live_edits(mut self) -> Self {
        self.live = Some(Arc::default());
        self
    }

    /// With an LLM provider for `Plan` tasks (opt-in; a game's own choice, never a developer's
    /// subscription).
    #[must_use]
    pub fn with_provider(mut self, provider: Arc<dyn LlmProvider>) -> Self {
        self.provider = Some(provider);
        self
    }
}

impl EngineModule for AiModule {
    fn name(&self) -> &'static str {
        "ai"
    }

    fn register_types(&self, registry: &mut TypeRegistry) -> Result<(), RegistryError> {
        register_component::<Brain>(registry)?;
        register_component::<Blackboard>(registry)?;
        register_component::<BtState>(registry)?;
        register_component::<crate::Perceiver>(registry)?;
        register_component::<crate::Faction>(registry)?;
        register_component::<crate::Memory>(registry)?;
        register_component::<crate::AiNoise>(registry)?;
        register_component::<crate::AiDamaged>(registry)?;
        register_component::<crate::Agent>(registry)?;
        register_component::<crate::AiTell>(registry)?;
        register_component::<crate::Interests>(registry)?;
        register_component::<crate::Variants>(registry)?;
        register_component::<crate::Given>(registry)?;
        register_component::<crate::Following>(registry)?;
        register_component::<crate::Actions>(registry)?;
        register_component::<crate::Home>(registry)?;
        register_component::<crate::Chase>(registry)?;
        register_component::<crate::Using>(registry)?;
        registry.register::<crate::Profile>()?;
        register_component::<crate::Acting>(registry)?;
        register_component::<crate::Asking>(registry)?;
        register_component::<crate::TurnPools>(registry)?;
        register_component::<crate::Group>(registry)?;
        register_component::<crate::GroupRoles>(registry)?;
        register_component::<crate::Member>(registry)?;
        register_component::<crate::Standing>(registry)?;
        register_component::<crate::Calls>(registry)?;
        register_component::<crate::Moves>(registry)?;
        register_component::<crate::Moving>(registry)?;
        register_component::<crate::Route>(registry)?;
        register_component::<crate::Danger>(registry)?;
        register_component::<crate::Alarms>(registry)?;
        register_component::<crate::Heard>(registry)?;
        register_component::<crate::AiCalled>(registry)?;
        register_component::<crate::Turns>(registry)?;
        register_component::<crate::AiActStarted>(registry)?;
        register_component::<crate::AiActDone>(registry)?;
        register_component::<crate::AiActAborted>(registry)?;
        register_component::<AiDecision>(registry)?;
        register_component::<AiCast>(registry)?;
        register_component::<AiRun>(registry)
    }

    fn methods(&self) -> Vec<MethodInfo> {
        vec![
            MethodInfo::of::<AiInspect>(),
            MethodInfo::of::<AiTrace>(),
            MethodInfo::of::<AiQueryRun>(),
            MethodInfo::of::<AiConvert>(),
            MethodInfo::of::<AiBrainRead>(),
            MethodInfo::of::<AiApply>(),
            MethodInfo::of::<crate::AiCurveSample>(),
            MethodInfo::of::<crate::AiKeyRename>(),
            MethodInfo::of::<crate::AiProfileRead>(),
            MethodInfo::of::<crate::AiQueryRead>(),
            MethodInfo::of::<crate::AiFileEdit>(),
            MethodInfo::of::<AiProfileCheck>(),
            MethodInfo::of::<AiHistory>(),
        ]
    }

    fn debug_layers(&self) -> Vec<&'static str> {
        crate::debug::LAYERS.to_vec()
    }

    fn debug_geometry(
        &self,
        engine: &Engine,
        world: WorldSel,
        layer: &str,
    ) -> Option<concordia_api::DebugGeometry> {
        crate::debug::geometry(engine.world(world).ok()?, layer)
    }

    /// What `ai.apply` hands brains to (development only).
    fn engine_state(&self) -> Option<Box<dyn std::any::Any + Send>> {
        let live = self.live.clone()?;
        Some(Box::new(live))
    }

    /// Reads profiles again that changed on disk during play.
    fn poll(&self, engine: &mut Engine) {
        if let Some(live) = &self.live {
            live.poll(engine);
        }
    }

    /// Loads each brain's tree and the preloaded ones (one that fails is logged and its brains stay idle), gives brains
    /// their blackboard and state, and adds `ai.think`.
    fn start_play_in(&self, engine: &mut Engine, world: &mut World) -> Result<PlaySetup, ApiError> {
        let mut brains = Vec::new();
        if let Ok(mut query) = world.query::<&Brain>() {
            query.for_each(world, |id, b| brains.push((id, b.tree.clone())));
        }
        let mut paths = Vec::new();
        if let Ok(mut query) = world.query::<&crate::Agent>() {
            query.for_each(world, |_, a| paths.push(a.profile.clone()));
        }
        paths.retain(|profile| !profile.is_empty());
        paths.extend(brains.iter().map(|(_, tree)| tree.clone()));
        paths.extend(self.preload.iter().cloned());
        let mut loaded = Loaded::default();
        for path in &paths {
            loaded.add(engine, path);
        }
        loaded.add_queries(engine);
        for (id, path) in brains {
            let Some(tree) = loaded.trees.get(&path) else {
                continue;
            };
            if world.get::<Blackboard>(id).is_none() {
                let _ = world.insert(id, Blackboard::for_tree(tree));
            }
            if world.get::<BtState>(id).is_none() {
                let _ = world.insert(id, BtState::new(tree));
            }
        }
        let mut perceivers = Vec::new();
        if let Ok(mut query) = world.query::<&crate::Perceiver>() {
            query.for_each(world, |id, _| perceivers.push(id));
        }
        for id in perceivers {
            if world.get::<crate::Memory>(id).is_none() {
                let _ = world.insert(id, crate::Memory::default());
            }
        }
        let inbox = self.live.as_ref().map(|live| live.start(engine, &loaded));
        loaded.put_in(world);
        world.insert_resource(match &self.provider {
            Some(p) => LlmService::with_provider(p.clone()),
            None => LlmService::default(),
        });
        insert_ai_resources(world);
        let mut setup = PlaySetup::default();
        add_ai_processors_with(&mut setup.schedule, self.config, inbox);
        Ok(setup)
    }
}

pub(crate) fn play(engine: &Engine) -> Result<&World, ApiError> {
    engine.world(WorldSel::play).map_err(|_| {
        ApiError::new(
            ApiErrorKind::NotPlaying,
            "brains think in play; step the sim first".to_owned(),
        )
        .suggest(["sim.step {\"ticks\": 1}".to_owned()])
    })
}

/// A node on an agent's running path.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RunningNode {
    /// Its index in the tree.
    pub node: u32,
    /// What it is (`Selector`, `MoveTo`, …).
    pub kind: String,
}

/// Show an agent's brain in play: its tree, blackboard, the running path and its clock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiInspect;

/// `ai.inspect` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AiInspectParams {
    /// The agent.
    pub entity: EntityRef,
}

/// `ai.inspect` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiInspectResult {
    /// The tree's project path.
    pub tree: String,
    /// Whether its intelligence is on (`ai.Agent`).
    pub enabled: bool,
    /// Its behavior profile (empty: none).
    pub profile: String,
    /// The profile's settings in force, each with the layer it came from.
    pub settings: Vec<SettingNow>,
    /// The blackboard (keys, values, version).
    pub blackboard: Value,
    /// Running nodes, root first.
    pub running: Vec<RunningNode>,
    /// The tree's clock in seconds.
    pub time: f32,
}

impl Method for AiInspect {
    const NAME: &'static str = "ai.inspect";
    const MUTATES: bool = false;
    type Params = AiInspectParams;
    type Result = AiInspectResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: AiInspectParams,
    ) -> Result<AiInspectResult, ApiError> {
        let world = play(engine)?;
        let id = p.entity.resolve(world)?;
        let brain = world.get::<Brain>(id).ok_or_else(|| {
            ApiError::new(ApiErrorKind::InvalidParams, format!("{id} has no ai.Brain"))
        })?;
        let trees = world.resource::<Trees>().cloned().unwrap_or_default();
        let tree = trees
            .get(&brain.tree)
            .map_err(|reason| ApiError::new(ApiErrorKind::InvalidParams, reason))?;
        let state = world.get::<BtState>(id).cloned().unwrap_or_default();
        let running = state
            .running()
            .into_iter()
            .map(|node| RunningNode {
                node,
                kind: kind_of(&tree.nodes[node as usize].kind),
            })
            .collect();
        let blackboard =
            serde_json::to_value(world.get::<Blackboard>(id).cloned().unwrap_or_default())
                .unwrap_or_default();
        let given = world.get::<crate::Given>(id).cloned().unwrap_or_default();
        let settings = world.resource::<crate::Profiles>().and_then(|p| {
            let profile = p.get(&given.profile).ok()?;
            Some(given.explain(profile))
        });
        Ok(AiInspectResult {
            profile: given.profile.clone(),
            settings: settings.unwrap_or_default(),
            tree: brain.tree.clone(),
            enabled: world.get::<crate::Agent>(id).is_none_or(|a| a.enabled),
            blackboard,
            running,
            time: state.time,
        })
    }
}

fn kind_of(kind: &NodeKind) -> String {
    let full = match kind {
        NodeKind::Task(task) => format!("{task:?}"),
        other => format!("{other:?}"),
    };
    full.split([' ', '{', '('])
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// One traced tick.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TracedTick {
    /// The tick.
    pub tick: u64,
    /// The agent's decisions that tick.
    pub decisions: Vec<AiDecision>,
}

/// Step play `ticks` ticks, returning each tick's decisions for one agent.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiTrace;

/// `ai.trace` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AiTraceParams {
    /// The agent.
    pub entity: EntityRef,
    /// Ticks to step (1 to 600).
    pub ticks: u32,
}

/// `ai.trace` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiTraceResult {
    /// Per tick, in order.
    pub ticks: Vec<TracedTick>,
    /// The play world's hash after stepping.
    pub world_hash: String,
}

impl Method for AiTrace {
    const NAME: &'static str = "ai.trace";
    const MUTATES: bool = false;
    type Params = AiTraceParams;
    type Result = AiTraceResult;

    fn call(engine: &mut Engine, _: &CallCtx, p: AiTraceParams) -> Result<AiTraceResult, ApiError> {
        if !(1..=600).contains(&p.ticks) {
            return Err(ApiError::new(
                ApiErrorKind::InvalidParams,
                format!("ticks must be 1 to 600, not {}", p.ticks),
            )
            .at("/ticks"));
        }
        let id = p.entity.resolve(engine.world(WorldSel::edit)?)?;
        let mut ticks = Vec::new();
        let mut hash = String::new();
        for _ in 0..p.ticks {
            hash = engine.step_play(1)?.to_string();
            let world = play(engine)?;
            let tick = world
                .resource::<concordia_terra::SimClock>()
                .map_or(0, |c| c.tick.0);
            let decisions = world
                .pending_signals::<AiDecision>()
                .into_iter()
                .filter(|(t, _)| *t == id)
                .map(|(_, d)| d.clone())
                .collect();
            ticks.push(TracedTick { tick, decisions });
        }
        Ok(AiTraceResult {
            ticks,
            world_hash: hash,
        })
    }
}

/// Run a position query once for an actor in play and see every point: its score, or why it was
/// dropped. Reads the file afresh, so edits show without restarting play; changes nothing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiQueryRun;

/// `ai.query_run` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AiQueryRunParams {
    /// The actor that asks; the query's keys are read from its blackboard.
    pub entity: EntityRef,
    /// The query's project path (`ai/flank.query.ron`).
    pub query: String,
    /// The most points to list (default 100); the counts cover all.
    #[serde(default)]
    pub limit: Option<u32>,
}

/// `ai.query_run` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiQueryRunResult {
    /// The winning point.
    pub best: Option<JudgedPoint>,
    /// How many points the generator made.
    pub made: u32,
    /// How many were dropped.
    pub dropped: u32,
    /// The points, in the order they were made.
    pub points: Vec<JudgedPoint>,
}

impl Method for AiQueryRun {
    const NAME: &'static str = "ai.query_run";
    const MUTATES: bool = false;
    type Params = AiQueryRunParams;
    type Result = AiQueryRunResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: AiQueryRunParams,
    ) -> Result<AiQueryRunResult, ApiError> {
        let invalid = |why: String| ApiError::new(ApiErrorKind::InvalidParams, why);
        let query = load_query(engine, &p.query).map_err(|why| invalid(why).at("/query"))?;
        let world = play(engine)?;
        let id = p.entity.resolve(world)?;
        let judged = judge_all(world, id, &query).map_err(invalid)?;
        let kept = judged.iter().filter(|j| j.dropped.is_none());
        let best = kept
            .clone()
            .fold(None::<&JudgedPoint>, |best, j| match best {
                Some(b) if b.score >= j.score => Some(b),
                _ => Some(j),
            });
        Ok(AiQueryRunResult {
            best: best.cloned(),
            made: judged.len() as u32,
            dropped: (judged.len() - kept.count()) as u32,
            points: judged
                .iter()
                .take(p.limit.unwrap_or(100) as usize)
                .cloned()
                .collect(),
        })
    }
}

/// Judges every point of `query` for `id` as the world stands.
pub(crate) fn judge_all(
    world: &World,
    id: EntityId,
    query: &PositionQuery,
) -> Result<Vec<JudgedPoint>, String> {
    let place = |id: EntityId| world.get::<Transform>(id).map(|t| Place::of(id, t));
    let me = place(id).ok_or_else(|| format!("{id} has no Transform"))?;
    let bb = world.get::<Blackboard>(id);
    let members: BTreeMap<EntityId, Member> = world
        .entities_with::<Member>()
        .filter_map(|id| Some((id, world.get::<Member>(id)?.clone())))
        .collect();
    let mates = mates(id, &members)
        .filter_map(place)
        .map(|p| p.position)
        .collect();
    let places = query.places(me, mates, |key| match bb?.get(key)? {
        BbValue::Entity(e) => place(*e),
        BbValue::Vec3(v) => Some(Place::point(Vec3::from_array(*v))),
        _ => None,
    })?;
    let meshes = world.resource::<NavMeshes>().cloned().unwrap_or_default();
    let level = Level::around(
        Vec3::from_array(me.position),
        world.get::<NavAgent>(id),
        &meshes,
        world.resource::<PhysicsQueries>(),
    );
    let points = query.points(&places);
    Ok((0..)
        .zip(points)
        .map(|(i, point)| query.judge(i, point, &places, &level))
        .collect())
}

/// `ai.brain_read` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiBrainReadParams {
    /// The brain (`ai/guard.graph.ron` or `ai/guard.bt.ron`).
    pub path: String,
}

/// `ai.brain_read` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiBrainReadResult {
    /// The brain as a Behavior graph (the `.graph.ron` structure as JSON).
    pub graph: serde_json::Value,
    /// Its steps' node ids in the order they are tried: an entry's index is the `node` that
    /// `ai.history` and `ai.inspect` name.
    pub order: Vec<String>,
    /// What to fix before an actor can use it.
    pub problems: Vec<concordia_graph::Diagnostic>,
    /// Whether `graph.apply` can change this file. A `.bt.ron` needs `ai.convert` first.
    pub editable: bool,
    /// Whether actors in play run it, and this version of it (names don't count).
    pub play: BrainInPlay,
}

/// How a brain's file compares with what actors in play run.
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(name = "ai.BrainInPlay")]
pub enum BrainInPlay {
    /// No play, or the brain isn't in it.
    #[default]
    none,
    /// The file as it is.
    current,
    /// An older version: `ai.apply` hands them the file as it is.
    older,
}

/// Whether actors in play run the brain at `path` as `tree`, its file now (`None`: broken).
fn in_play(engine: &Engine, path: &str, tree: Option<&crate::BehaviorTree>) -> BrainInPlay {
    let live = engine.state::<Arc<LiveEdits>>();
    let live = live.filter(|_| engine.world(WorldSel::play).is_ok());
    match live.and_then(|live| live.plays(path, tree)) {
        None => BrainInPlay::none,
        Some(true) => BrainInPlay::current,
        Some(false) => BrainInPlay::older,
    }
}

/// `ai.apply` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct AiApplyParams {
    /// The brain (`ai/guard.graph.ron` or `ai/guard.bt.ron`).
    pub path: String,
    /// When play is being recorded: save that recording, start play again from the beginning
    /// with the new brain, and record it under a new name (default false: refuse).
    pub restart: Option<bool>,
}

/// `ai.apply` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiApplyResult {
    /// Whether play started again.
    pub restarted: bool,
    /// Where the recording it ended was saved. It replays with the brain it was made with.
    pub saved: Option<String>,
    /// Where the new recording will be written.
    pub recording: Option<String>,
}

/// Hand a brain as its file is now to the actors in play that use it (development only): each
/// stops what it was doing and decides afresh, knowing what it knew. A brain with a mistake is
/// refused, and so is any while play is being recorded, unless `restart`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiApply;

impl Method for AiApply {
    const NAME: &'static str = "ai.apply";
    const MUTATES: bool = false;
    type Params = AiApplyParams;
    type Result = AiApplyResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: AiApplyParams,
    ) -> Result<AiApplyResult, ApiError> {
        let live = engine.state::<Arc<LiveEdits>>().cloned().ok_or_else(|| {
            let why = "brains change during play only in development builds";
            ApiError::new(ApiErrorKind::NotPermitted, why)
        })?;
        engine.world(WorldSel::play)?;
        let invalid = |why: String| ApiError::new(ApiErrorKind::InvalidParams, why).at("/path");
        if let Some(problem) = crate::loading::brain_problem(engine, &p.path) {
            return Err(invalid(problem));
        }
        let Some(recording) = engine.recording() else {
            live.apply(engine, &p.path).map_err(invalid)?;
            return Ok(AiApplyResult {
                restarted: false,
                saved: None,
                recording: None,
            });
        };
        if p.restart != Some(true) {
            let why = format!(
                "play is being recorded to {recording}, and a recording holds what the player did, not changes to files: with a new brain halfway, it would no longer replay"
            );
            return Err(ApiError::new(ApiErrorKind::PlayRecorded, why).at("/restart"));
        }
        // Play that starts again reads every brain from its file.
        let made = engine.record_again(ctx)?;
        Ok(AiApplyResult {
            restarted: true,
            saved: Some(made.saved),
            recording: Some(made.recording),
        })
    }
}

/// Read a brain of either kind as a tree: its graph, its steps in the order they are tried, and
/// what is wrong with it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiBrainRead;

impl Method for AiBrainRead {
    const NAME: &'static str = "ai.brain_read";
    const MUTATES: bool = false;
    type Params = AiBrainReadParams;
    type Result = AiBrainReadResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: AiBrainReadParams,
    ) -> Result<AiBrainReadResult, ApiError> {
        let invalid = |why: String| ApiError::new(ApiErrorKind::InvalidParams, why).at("/path");
        let editable = p.path.ends_with(".graph.ron");
        let graph = if editable {
            crate::loading::load_graph(engine, &p.path)
        } else {
            load_tree(engine, &p.path).and_then(|t| crate::behavior_to_graph(&t, &p.path))
        };
        let graph = graph.map_err(invalid)?;
        if graph.kind != concordia_graph::GraphKind::Behavior {
            return Err(invalid(format!("{} isn't a Behavior graph", p.path)));
        }
        let tree = crate::compile_behavior(&graph, &concordia_graph::NodeLibrary::core());
        Ok(AiBrainReadResult {
            order: crate::step_order(&graph),
            play: in_play(engine, &p.path, tree.as_ref().ok()),
            problems: tree.err().unwrap_or_default(),
            graph: serde_json::to_value(graph.normalized()).map_err(|e| invalid(e.to_string()))?,
            editable,
        })
    }
}

/// `ai.convert`: write a `.bt.ron` as a Behavior graph that compiles back to the same tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiConvertParams {
    /// The tree (`ai/guard.bt.ron`).
    pub path: String,
    /// The graph to write (default: beside it, `ai/guard.graph.ron`). It must not exist yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

/// The graph written.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiConvertResult {
    /// Its project path. Name it in `ai.Brain { tree }` to use it.
    pub path: String,
    /// How many tree nodes it holds.
    pub nodes: u32,
}

/// Turn a text behavior tree (`.bt.ron`) into a Behavior graph (`.graph.ron`) that compiles to the
/// same tree. The original stays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AiConvert;

impl Method for AiConvert {
    const NAME: &'static str = "ai.convert";
    const MUTATES: bool = true;
    type Params = AiConvertParams;
    type Result = AiConvertResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: AiConvertParams,
    ) -> Result<AiConvertResult, ApiError> {
        const GRAPH: &str = ".graph.ron";
        let invalid = |why: String| ApiError::new(ApiErrorKind::InvalidParams, why);
        let Some(stem) = p.path.strip_suffix(".bt.ron") else {
            return Err(invalid(format!("{} isn't a .bt.ron", p.path)).at("/path"));
        };
        let to = p.to.clone().unwrap_or_else(|| format!("{stem}{GRAPH}"));
        if engine.project_file(&to, GRAPH)?.exists() {
            return Err(invalid(format!("{to} already exists; name another in `to`")).at("/to"));
        }
        let tree = load_tree(engine, &p.path).map_err(|why| invalid(why).at("/path"))?;
        let graph = crate::behavior_to_graph(&tree, &to).map_err(|why| invalid(why).at("/path"))?;
        let text = concordia_graph::write_graph(&graph).map_err(|e| invalid(e.to_string()))?;
        engine.write_text(ctx, Self::NAME, &to, GRAPH, &text)?;
        Ok(AiConvertResult {
            path: to,
            nodes: tree.nodes.len() as u32,
        })
    }
}
