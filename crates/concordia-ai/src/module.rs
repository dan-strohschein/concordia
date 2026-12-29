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
use concordia_graph::{Diagnostic, NodeLibrary};
use concordia_nav::{NavAgent, NavMeshes};
use concordia_physics::PhysicsQueries;
use concordia_reflect::{Reflect, RegistryError, TypeRegistry};
use concordia_scene::builtin::Transform;
use concordia_terra::{World, register_component};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::engine::{AiCast, AiDecision, AiRun, Trees, add_ai_processors, insert_ai_resources};
use crate::group::{Member, mates};
use crate::query::{JudgedPoint, Level, Place};
use crate::scorer::Scorer;
use crate::{
    AiConfig, BbType, BbValue, BehaviorTree, Blackboard, Brain, BtState, LlmProvider, LlmService,
    NodeKind, PositionQuery, Queries, TaskKind,
};

/// Runtime AI for a project (`[ai]`), with an optional LLM provider the game ships (none by
/// default: `Plan` tasks then fail at once and trees fall back).
#[derive(Clone, Default)]
pub struct AiModule {
    config: AiConfig,
    provider: Option<Arc<dyn LlmProvider>>,
    preload: Vec<String>,
}

impl std::fmt::Debug for AiModule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiModule")
            .field("config", &self.config)
            .field("provider", &self.provider.is_some())
            .field("preload", &self.preload)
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

    /// Also loading `trees` when play starts: brains that appear in play, or are swapped in, find
    /// them without reading a file.
    #[must_use]
    pub fn with_preload(mut self, trees: Vec<String>) -> Self {
        self.preload = trees;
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
        ]
    }

    /// Loads each brain's tree and the preloaded ones (one that fails is logged and its brains stay idle), gives brains
    /// their blackboard and state, and adds `ai.think`.
    fn start_play_in(&self, engine: &mut Engine, world: &mut World) -> Result<PlaySetup, ApiError> {
        let mut paths = Vec::new();
        if let Ok(mut query) = world.query::<&Brain>() {
            query.for_each(world, |id, b| paths.push((id, b.tree.clone())));
        }
        let mut trees = BTreeMap::new();
        let mut scorers = BTreeMap::new();
        let mut failed = BTreeMap::new();
        for path in paths.iter().map(|(_, path)| path).chain(&self.preload) {
            if trees.contains_key(path) || failed.contains_key(path) {
                continue;
            }
            let loaded = load_tree(engine, path)
                .and_then(|tree| load_scorers(engine, &tree, &mut scorers).map(|()| tree));
            match loaded {
                Ok(tree) => {
                    trees.insert(path.clone(), tree);
                }
                Err(reason) => {
                    tracing::warn!(target: "concordia::ai", tree = %path, %reason, "behavior tree not loaded");
                    failed.insert(path.clone(), reason);
                }
            }
        }
        for (id, path) in paths {
            let Some(tree) = trees.get(&path) else {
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
        world.insert_resource(load_queries(engine, &trees));
        world.insert_resource(Trees::with_failures(trees, failed).with_scorers(scorers));
        world.insert_resource(match &self.provider {
            Some(p) => LlmService::with_provider(p.clone()),
            None => LlmService::default(),
        });
        insert_ai_resources(world);
        let mut setup = PlaySetup::default();
        add_ai_processors(&mut setup.schedule, self.config);
        Ok(setup)
    }
}

/// Loads every position query `trees` name; a query that fails, or that reads a key its tree
/// doesn't declare, is logged.
fn load_queries(engine: &Engine, trees: &BTreeMap<String, BehaviorTree>) -> Queries {
    let mut queries: BTreeMap<String, Result<PositionQuery, String>> = BTreeMap::new();
    for (tree_path, tree) in trees {
        for node in &tree.nodes {
            let NodeKind::Task(TaskKind::FindPosition { query: path, .. }) = &node.kind else {
                continue;
            };
            let query = queries.entry(path.clone()).or_insert_with(|| {
                load_query(engine, path).inspect_err(|reason| {
                    tracing::warn!(target: "concordia::ai", query = %path, %reason, "position query not loaded");
                })
            });
            let unknown = query
                .iter()
                .flat_map(|q| q.keys())
                .find(|key| !matches!(tree.keys.get(*key), Some(BbType::Entity | BbType::Vec3)));
            if let Some(key) = unknown {
                tracing::warn!(target: "concordia::ai", query = %path, tree = %tree_path, key, "the query reads a key the tree doesn't declare as an Entity or Vec3; it will always fail");
            }
        }
    }
    Queries::new(queries)
}

/// Reads and checks a `.query.ron`.
fn load_query(engine: &Engine, path: &str) -> Result<PositionQuery, String> {
    let file = engine
        .project_file(path, ".query.ron")
        .map_err(|e| e.message)?;
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{path}: {e}"))?;
    let query: PositionQuery =
        concordia_scene::read_document(&text).map_err(|e| format!("{path}: {e}"))?;
    query.validate().map_err(|e| format!("{path}: {e}"))?;
    Ok(query)
}

/// Reads and checks a tree: a `.bt.ron`, or a Behavior `.graph.ron` compiled to one.
fn load_tree(engine: &Engine, path: &str) -> Result<BehaviorTree, String> {
    if path.ends_with(".graph.ron") {
        return load_graph_tree(engine, path);
    }
    let file = engine
        .project_file(path, ".bt.ron")
        .map_err(|e| e.message)?;
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{path}: {e}"))?;
    let tree: BehaviorTree =
        concordia_scene::read_document(&text).map_err(|e| format!("{path}: {e}"))?;
    tree.validate().map_err(|e| format!("{path}: {e}"))?;
    Ok(tree)
}

/// Reads a Behavior graph and compiles it to a tree.
fn load_graph_tree(engine: &Engine, path: &str) -> Result<BehaviorTree, String> {
    let graph = load_graph(engine, path)?;
    crate::compile_behavior(&graph, &NodeLibrary::core())
        .map_err(|d| format!("{path}: {}", lines(&d)))
}

/// Reads a `.graph.ron`.
fn load_graph(engine: &Engine, path: &str) -> Result<concordia_graph::Graph, String> {
    let file = engine
        .project_file(path, ".graph.ron")
        .map_err(|e| e.message)?;
    let text = std::fs::read_to_string(&file).map_err(|e| format!("{path}: {e}"))?;
    concordia_graph::read_graph(&text).map_err(|e| format!("{path}: {e}"))
}

/// Compiles the Function graphs `tree` scores with, and checks that its keys fill their inputs.
fn load_scorers(
    engine: &Engine,
    tree: &BehaviorTree,
    scorers: &mut BTreeMap<String, Scorer>,
) -> Result<(), String> {
    let options = tree.nodes.iter().filter_map(|n| match &n.kind {
        NodeKind::UtilitySelector { options, .. } => Some(options),
        _ => None,
    });
    for path in options.flatten().flat_map(|o| o.graphs()) {
        if !scorers.contains_key(path) {
            let graph = load_graph(engine, path)?;
            let scorer = Scorer::new(&graph, &NodeLibrary::core());
            scorers.insert(path.to_owned(), scorer.map_err(|e| format!("{path}: {e}"))?);
        }
        let fits = scorers[path].fits(&tree.keys);
        fits.map_err(|e| format!("{path}: {e}"))?;
    }
    Ok(())
}

/// Diagnostics as one line of text.
pub(crate) fn lines(diagnostics: &[Diagnostic]) -> String {
    let lines: Vec<String> = diagnostics
        .iter()
        .map(|d| format!("{:?} at {:?}/{:?}: {}", d.code, d.node_id, d.pin, d.message))
        .collect();
    lines.join("; ")
}

fn play(engine: &Engine) -> Result<&World, ApiError> {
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
        Ok(AiInspectResult {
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
fn judge_all(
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
