//! The Animation Blueprint editor's live preview (M20 20.11, ADR-0422): a graph played outside any
//! world, one player per session and graph, for `animgraph.preview`. It is view state, like
//! `anim.preview`: never saved, journaled or hashed.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use concordia_api::{ApiError, ApiErrorKind, Engine};
use concordia_assets::{AnimGraph, AnimNode, AssetDb, AssetRef, Parameter, read_animgraph_shape};
use concordia_core::id::{EntityId, SessionId};

use crate::events::AnimEvent;
use crate::graph::GraphSeed;
use crate::graph_edits::ANIMGRAPH_EXTENSION;
use crate::graph_player::{AnimGraphPlayer, AnimGraphState};
use crate::key_methods::invalid;
use crate::library::{AnimLibrary, load_skeleton};
use crate::methods::{GraphReport, graph_report};
use crate::pose::Pose;
use crate::preview::Previews;
use crate::source::SourcedPose;

/// The step a preview advances by at most, in seconds (the play world's fixed step).
pub const PREVIEW_STEP: f32 = 1.0 / 60.0;

/// The most seconds one preview call may advance.
pub const MAX_ADVANCE: f32 = 10.0;

/// Graphs kept playing at once (the least recently used is dropped past this).
const MAX_SESSIONS: usize = 32;

/// The entity the preview's random draws are seeded for.
const PREVIEW_ENTITY: &str = "018bcfe5-6800-7000-a000-000000000020";

/// The graph a preview plays.
#[derive(Debug, Clone, PartialEq)]
pub enum GraphSource {
    /// A saved `.animgraph.ron`.
    Path(String),
    /// An unsaved graph (the editor's draft).
    Inline(Box<AnimGraph>),
}

impl GraphSource {
    /// Where an error about it points.
    fn pointer(&self) -> &'static str {
        match self {
            Self::Path(_) => "/path",
            Self::Inline(_) => "/graph",
        }
    }

    /// The key its player is kept under, within a session.
    fn key(&self) -> String {
        match self {
            Self::Path(path) => path.clone(),
            Self::Inline(_) => String::new(),
        }
    }
}

/// What one preview call sets and how far it plays.
#[derive(Debug, Clone, Copy)]
pub struct GraphInputs<'a> {
    /// Float parameters to set (kept for later calls).
    pub floats: &'a BTreeMap<String, f32>,
    /// Int parameters to set.
    pub ints: &'a BTreeMap<String, i32>,
    /// Bool parameters to set.
    pub bools: &'a BTreeMap<String, bool>,
    /// Triggers fired on this call's first step.
    pub fire: &'a [String],
    /// Travel requests: state machine node → target state.
    pub travel: &'a BTreeMap<String, String>,
    /// Seconds to play (0..=`MAX_ADVANCE`), in steps of at most `PREVIEW_STEP`.
    pub advance: f32,
    /// Start over first: parameters at their defaults, every node at its start.
    pub reset: bool,
}

/// One preview call's outcome.
#[derive(Debug, Clone, PartialEq)]
pub struct GraphStepped {
    /// The pose of each skin.
    pub poses: BTreeMap<AssetRef, SourcedPose>,
    /// Every node's playback and every parameter's value (the first skin's).
    pub report: GraphReport,
    /// Each node's share of the output pose on the last step, by node name.
    pub weights: BTreeMap<String, f32>,
    /// The clip events crossed this call, in firing order.
    pub events: Vec<AnimEvent>,
    /// Seconds played since the player started (or was reset).
    pub time: f32,
    /// Evaluation steps this call took.
    pub steps: u32,
}

/// The players `animgraph.preview` keeps, by session and graph.
#[derive(Debug, Default)]
pub struct GraphSessions {
    state: Mutex<Sessions>,
}

#[derive(Debug, Default)]
struct Sessions {
    players: BTreeMap<(SessionId, String), Session>,
    clock: u64,
}

/// One graph being previewed.
#[derive(Debug)]
struct Session {
    graph: AnimGraph,
    skins: Vec<AssetRef>,
    library: AnimLibrary,
    player: AnimGraphPlayer,
    states: BTreeMap<AssetRef, AnimGraphState>,
    time: f32,
    /// When it was last used (`Sessions::clock`).
    used: u64,
    /// A clip may have changed since it was bound.
    stale: bool,
}

impl GraphSessions {
    /// Previews playing now.
    pub fn len(&self) -> usize {
        self.lock().players.len()
    }

    /// No preview is playing.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Marks every preview to bind its clips again on its next call (a clip may have changed).
    pub fn mark_stale(&self) {
        for session in self.lock().players.values_mut() {
            session.stale = true;
        }
    }

    fn lock(&self) -> MutexGuard<'_, Sessions> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Plays `graph` (read from `source` by [`resolve_graph`]) on `skins` for `session`: sets the
/// inputs, advances, and poses every skin.
pub fn step_graph(
    engine: &mut Engine,
    session: SessionId,
    source: &GraphSource,
    graph: &AnimGraph,
    skins: &[AssetRef],
    inputs: &GraphInputs<'_>,
) -> Result<GraphStepped, ApiError> {
    check_advance(inputs.advance)?;
    check_inputs(graph, inputs)?;
    let mut unique: Vec<AssetRef> = Vec::with_capacity(skins.len());
    for skin in skins {
        if !unique.contains(skin) {
            unique.push(skin.clone());
        }
    }
    if unique.is_empty() {
        return Err(invalid("the model has no skinned mesh to pose").at("/mesh"));
    }
    let previews = engine
        .state::<Arc<Previews>>()
        .cloned()
        .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "animgraph.preview needs [anim]"))?;
    let mut sessions = previews.graphs().lock();
    sessions.clock += 1;
    let now = sessions.clock;
    let key = (session, source.key());
    let mut player = match sessions.players.remove(&key) {
        Some(s) if !needs_binding(&s, graph, &unique) => s,
        old => bind(engine, graph, &unique, old, source.pointer())?,
    };
    player.used = now;
    if inputs.reset {
        restart(&mut player);
    }
    set_inputs(&mut player.player, inputs);
    let stepped = play(&mut player, inputs.advance)?;
    sessions.players.insert(key, player);
    evict(&mut sessions);
    Ok(stepped)
}

/// The graph `source` names, validated (errors point at `/path` or `/graph`).
pub fn resolve_graph(engine: &Engine, source: &GraphSource) -> Result<AnimGraph, ApiError> {
    let at = source.pointer();
    let graph = match source {
        GraphSource::Inline(graph) => (**graph).clone(),
        GraphSource::Path(path) => {
            let text = engine
                .read_text(path, ANIMGRAPH_EXTENSION)
                .map_err(|e| e.at(at))?
                .ok_or_else(|| invalid(format!("{path} doesn't exist")).at(at))?;
            read_animgraph_shape(&text).map_err(|e| invalid(format!("{path}: {e}")).at(at))?
        }
    };
    let problems = graph.diagnostics();
    if let Some(first) = problems.first() {
        let more = match problems.len() {
            1 => String::new(),
            n => format!(" (and {} more; see animgraph.validate)", n - 1),
        };
        return Err(invalid(format!("the graph doesn't play yet: {first}{more}")).at(at));
    }
    Ok(graph)
}

fn check_advance(advance: f32) -> Result<(), ApiError> {
    if advance.is_finite() && (0.0..=MAX_ADVANCE).contains(&advance) {
        Ok(())
    } else {
        Err(invalid(format!(
            "advance {advance} must be 0..={MAX_ADVANCE} seconds"
        ))
        .at("/advance"))
    }
}

/// Every input names a parameter (or machine and state) of the graph, of the right kind.
fn check_inputs(graph: &AnimGraph, inputs: &GraphInputs<'_>) -> Result<(), ApiError> {
    let kind = |name: &str| graph.parameters.get(name);
    let wrong = |field: &str, name: &str, want: &str| {
        let found = match kind(name) {
            None => "no such parameter".to_owned(),
            Some(p) => format!("it is {}", parameter_kind(p)),
        };
        invalid(format!("{name} is not a {want} parameter: {found}")).at(format!("/{field}/{name}"))
    };
    for (name, value) in inputs.floats {
        if !matches!(kind(name), Some(Parameter::Float(_))) {
            return Err(wrong("floats", name, "float"));
        }
        if !value.is_finite() {
            return Err(
                invalid(format!("{name} = {value} is not finite")).at(format!("/floats/{name}"))
            );
        }
    }
    if let Some(name) = inputs
        .ints
        .keys()
        .find(|n| !matches!(kind(n), Some(Parameter::Int(_))))
    {
        return Err(wrong("ints", name, "int"));
    }
    if let Some(name) = inputs
        .bools
        .keys()
        .find(|n| !matches!(kind(n), Some(Parameter::Bool(_))))
    {
        return Err(wrong("bools", name, "bool"));
    }
    for (i, name) in inputs.fire.iter().enumerate() {
        if !matches!(kind(name), Some(Parameter::Trigger)) {
            let found = kind(name).map_or("no such parameter", parameter_kind);
            return Err(
                invalid(format!("{name} is not a trigger: {found}")).at(format!("/fire/{i}"))
            );
        }
    }
    for (machine, state) in inputs.travel {
        let at = format!("/travel/{machine}");
        match graph.nodes.get(machine) {
            Some(AnimNode::StateMachine { states, .. }) if states.contains_key(state) => {}
            Some(AnimNode::StateMachine { .. }) => {
                return Err(invalid(format!("{machine} has no state {state}")).at(at));
            }
            _ => return Err(invalid(format!("{machine} is not a state machine node")).at(at)),
        }
    }
    Ok(())
}

fn parameter_kind(p: &Parameter) -> &'static str {
    match p {
        Parameter::Float(_) => "a float",
        Parameter::Int(_) => "an int",
        Parameter::Bool(_) => "a bool",
        Parameter::Trigger => "a trigger",
    }
}

/// The graph or skins changed, or a clip may have.
fn needs_binding(session: &Session, graph: &AnimGraph, skins: &[AssetRef]) -> bool {
    session.stale || session.skins != skins || session.graph != *graph
}

/// `graph` bound to every skin; playback carries over from `old` while the nodes are the same.
fn bind(
    engine: &mut Engine,
    graph: &AnimGraph,
    skins: &[AssetRef],
    old: Option<Session>,
    at: &str,
) -> Result<Session, ApiError> {
    let (registry, db) = engine.registry_and_state_mut::<AssetDb>();
    let db = db.ok_or_else(|| invalid("previewing a graph needs [assets]").at(at))?;
    let mut library = AnimLibrary::new();
    let reference = preview_ref();
    for skin in skins {
        let skeleton = load_skeleton(db, registry, skin)
            .map_err(|e| invalid(format!("skin {skin}: {e}")).at("/mesh"))?;
        library
            .bind_graph(db, &reference, graph, skin, &skeleton)
            .map_err(|e| invalid(e.to_string()).at(at))?;
        library.insert_skeleton(skin.clone(), skeleton);
    }
    let same_nodes = old
        .as_ref()
        .is_some_and(|o| o.graph.nodes.keys().eq(graph.nodes.keys()));
    let (player, states, time) = match old {
        Some(o) if same_nodes => (o.player, o.states, o.time),
        Some(o) => (o.player, BTreeMap::new(), o.time),
        None => (AnimGraphPlayer::new(reference), BTreeMap::new(), 0.0),
    };
    let mut player = player;
    // Values of parameters the graph no longer has, or now has with another kind, are dropped.
    player
        .floats
        .retain(|n, _| matches!(graph.parameters.get(n), Some(Parameter::Float(_))));
    player
        .ints
        .retain(|n, _| matches!(graph.parameters.get(n), Some(Parameter::Int(_))));
    player
        .bools
        .retain(|n, _| matches!(graph.parameters.get(n), Some(Parameter::Bool(_))));
    Ok(Session {
        graph: graph.clone(),
        skins: skins.to_vec(),
        library,
        player,
        states,
        time,
        used: 0,
        stale: false,
    })
}

/// The reference the preview's graph is bound under (it has no asset of its own).
fn preview_ref() -> AssetRef {
    AssetRef::Builtin {
        kind: "animgraph".to_owned(),
        name: "preview".to_owned(),
    }
}

/// Parameters back at their defaults and every node at its start.
fn restart(session: &mut Session) {
    session.player = AnimGraphPlayer::new(preview_ref());
    session.states.clear();
    session.time = 0.0;
}

fn set_inputs(player: &mut AnimGraphPlayer, inputs: &GraphInputs<'_>) {
    player.floats.extend(inputs.floats.clone());
    player.ints.extend(inputs.ints.clone());
    player.bools.extend(inputs.bools.clone());
    player.triggers = inputs.fire.to_vec();
    player.travel = inputs.travel.clone();
}

/// Advances every skin's playback by `advance` in fixed steps (at least one, so a call with no
/// advance still takes its triggers); the first skin's player is the one kept and reported.
fn play(session: &mut Session, advance: f32) -> Result<GraphStepped, ApiError> {
    let steps = ((advance / PREVIEW_STEP).ceil() as u32).max(1);
    let dt = advance / steps as f32;
    let seed = preview_seed()?;
    let reference = preview_ref();
    let Session {
        library,
        player: kept,
        states,
        skins,
        ..
    } = session;
    let mut poses = BTreeMap::new();
    let mut first = None;
    for (i, skin) in skins.iter().enumerate() {
        let (Some(graph), Some(skeleton)) = (
            library.graph(&reference, skin),
            library.shared_skeleton(skin),
        ) else {
            continue;
        };
        let reported = i == 0;
        let mut player = kept.clone();
        let state = states.entry(skin.clone()).or_default();
        let mut pose: Pose = skeleton.rest_pose();
        let mut events = Vec::new();
        let mut shares = Vec::new();
        for step in 1..=steps {
            if reported && step == steps {
                let (crossed, traced) =
                    graph.evaluate_traced(dt, &seed, &mut player, state, &skeleton, &mut pose);
                events.extend(crossed);
                shares = traced;
            } else {
                let crossed = graph
                    .evaluate(dt, &seed, &mut player, state, &skeleton, &mut pose)
                    .map_err(|e| ApiError::new(ApiErrorKind::Internal, e.to_string()))?;
                events.extend(crossed);
            }
        }
        if reported {
            let report = graph_report(graph, &player, state, library, skin);
            let weights = graph.node_names().iter().cloned().zip(shares).collect();
            first = Some((player, report, weights, events));
        }
        poses.insert(skin.clone(), SourcedPose { skeleton, pose });
    }
    let (player, report, weights, events) = first
        .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "the first skin wasn't bound"))?;
    *kept = player;
    session.time += advance;
    Ok(GraphStepped {
        poses,
        report,
        weights,
        events,
        time: session.time,
        steps,
    })
}

/// The seed of the preview's random draws (one-shot replay delays): the same every run.
fn preview_seed() -> Result<GraphSeed, ApiError> {
    let entity = PREVIEW_ENTITY
        .parse::<EntityId>()
        .map_err(|e| ApiError::new(ApiErrorKind::Internal, e.to_string()))?;
    Ok(GraphSeed::new([0; 32], entity))
}

/// Drops the least recently used players past `MAX_SESSIONS`.
fn evict(sessions: &mut Sessions) {
    while sessions.players.len() > MAX_SESSIONS {
        let oldest = sessions
            .players
            .iter()
            .min_by_key(|(_, s)| s.used)
            .map(|(k, _)| k.clone());
        match oldest {
            Some(key) => sessions.players.remove(&key),
            None => break,
        };
    }
}
