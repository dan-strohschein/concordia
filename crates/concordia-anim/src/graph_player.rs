//! `AnimGraphPlayer` (a graph and its parameters, written by gameplay) and `AnimGraphState` (the
//! graph's playback, written only by `anim.sample`); both are hashed simulation state.

use std::collections::BTreeMap;

use concordia_assets::AssetRef;
use concordia_assets::anim_graph_expr::EvalError;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// Plays an animation graph on this entity's skeleton (its `Skinned` skin), writing its `Pose`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Animation")]
#[serde(deny_unknown_fields)]
pub struct AnimGraphPlayer {
    /// The graph (`asset:<id>` of an `.animgraph.ron`).
    pub graph: AssetRef,
    /// Float parameters (missing ones use the graph's defaults).
    #[serde(default)]
    pub floats: BTreeMap<String, f32>,
    /// Int parameters.
    #[serde(default)]
    pub ints: BTreeMap<String, i32>,
    /// Bool parameters.
    #[serde(default)]
    pub bools: BTreeMap<String, bool>,
    /// Triggers fired for the next evaluation (cleared after it).
    #[serde(default)]
    pub triggers: Vec<String>,
    /// Travel requests: state machine node → target state (cleared after the next evaluation).
    #[serde(default)]
    pub travel: BTreeMap<String, String>,
}

impl AnimGraphPlayer {
    /// Plays `graph` with its default parameters.
    pub fn new(graph: AssetRef) -> Self {
        Self {
            graph,
            floats: BTreeMap::new(),
            ints: BTreeMap::new(),
            bools: BTreeMap::new(),
            triggers: Vec::new(),
            travel: BTreeMap::new(),
        }
    }
}

/// A graph's playback: one entry per graph node, in node name order.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Animation", default)]
#[serde(deny_unknown_fields)]
pub struct AnimGraphState {
    /// Per-node playback.
    pub nodes: Vec<NodeState>,
}

/// One node's playback; each node kind uses the fields it needs.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(default)]
#[serde(default, deny_unknown_fields)]
pub struct NodeState {
    /// Clip: playback seconds. One-shot: seconds since it fired.
    pub time: f32,
    /// One-shot: playing.
    pub active: bool,
    /// One-shot: times it has started (fires and replays); seeds its random replay delay.
    pub fires: u32,
    /// One-shot: seconds until its autorestart replays it, if one is pending.
    pub restart_in: Option<f32>,
    /// One-shot: a requested fade-out, from this weight (`fade` counts its seconds).
    pub fading_out: Option<f32>,
    /// Transition: the input played. State machine: the state played (name order).
    pub current: u32,
    /// The input or state fading out, if any.
    pub previous: Option<u32>,
    /// Seconds into the fade (one-shots: into a requested fade-out).
    pub fade: f32,
    /// Transition: the input an auto-advance asked for, taken next tick.
    pub pending: Option<u32>,
    /// State machine: the transition being faded.
    pub via: Option<u32>,
    /// State machine: travel steps left (transition indices).
    pub path: Vec<u32>,
    /// State machine: the current state's playback ended last tick.
    pub ended: bool,
    /// State machine: the current state's playback loops (so `ended` was a wrap).
    pub looping: bool,
    /// State machine: the current state's playback position last tick.
    pub position: f32,
    /// State machine: seconds left in the current state's cycle last tick (none before it plays).
    pub remaining: Option<f32>,
    /// State machine: the advance expressions of the `Auto` transitions out of each state the last
    /// tick considered, in the order evaluated.
    pub expressions: Vec<ExpressionResult>,
}

/// One transition's advance expression, as the last tick evaluated it (ADR-0280).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ExpressionResult {
    /// The transition's index in its machine's list.
    pub transition: u32,
    /// Whether it held (false on an error).
    pub value: bool,
    /// Why it had no value, if it failed.
    pub error: Option<ExpressionError>,
}

/// Why an advance expression failed on a tick (it counts as false for that tick).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum ExpressionError {
    /// An int divided by zero.
    DivisionByZero {
        /// The `/`'s 1-based column.
        column: u32,
    },
    /// A parameter had no value.
    MissingParameter {
        /// The parameter's 1-based column.
        column: u32,
    },
}

impl std::fmt::Display for ExpressionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DivisionByZero { column } => {
                write!(f, "column {column}: integer division by zero")
            }
            Self::MissingParameter { column } => {
                write!(f, "column {column}: the parameter has no value")
            }
        }
    }
}

impl From<EvalError> for ExpressionError {
    fn from(e: EvalError) -> Self {
        let column = |c: usize| u32::try_from(c).unwrap_or(u32::MAX);
        match e {
            EvalError::DivisionByZero { column: c } => Self::DivisionByZero { column: column(c) },
            EvalError::MissingParameter { column: c } => {
                Self::MissingParameter { column: column(c) }
            }
        }
    }
}
