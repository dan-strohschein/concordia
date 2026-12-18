//! Animation graphs (`.animgraph.ron`, M2 phase 2.4.3; version 2, M13 ADR-0281): named
//! parameters and a flat map of named blend, one-shot, time-scale, time-seek, transition and
//! state-machine nodes over clips (Godot `AnimationTree` semantics). Evaluation is in
//! `concordia-anim`.

use std::collections::{BTreeMap, BTreeSet};

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::AssetRef;
use crate::anim_graph_expr::{CheckedExpr, Expr, ExprError};

/// The `.animgraph.ron` format version this build writes; version 1 text is migrated on read.
pub const ANIMGRAPH_VERSION: u32 = 2;

/// An animation graph: parameters, named nodes and the node whose output is the pose.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct AnimGraph {
    /// The format version ([`ANIMGRAPH_VERSION`]; text without it is version 1).
    pub version: u32,
    /// Parameters by name, with their types and defaults.
    pub parameters: BTreeMap<String, Parameter>,
    /// Nodes by name.
    pub nodes: BTreeMap<String, AnimNode>,
    /// The node whose output is the pose.
    pub root: String,
    /// Editor positions (cosmetic, ADR-0422): a node by its name, a state as `<machine>/<state>`.
    /// Left out of the text when empty.
    pub layout: BTreeMap<String, (f32, f32)>,
}

impl Default for AnimGraph {
    fn default() -> Self {
        Self {
            version: ANIMGRAPH_VERSION,
            parameters: BTreeMap::new(),
            nodes: BTreeMap::new(),
            root: String::new(),
            layout: BTreeMap::new(),
        }
    }
}

/// The layout key of `state` in state machine `machine`.
pub fn state_key(machine: &str, state: &str) -> String {
    format!("{machine}/{state}")
}

pub use concordia_script_protocol::anim::one_shot_active;

/// A graph parameter: its type and default value.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
pub enum Parameter {
    /// A number (blend amounts, weights, time scales).
    Float(f32),
    /// An integer (a transition node's input).
    Int(i32),
    /// A flag (state machine conditions).
    Bool(bool),
    /// A one-tick request (one-shots, conditions), cleared after every evaluation.
    Trigger,
}

/// How a fade's progress (0..1) becomes a blend weight (0..1): Unreal's `EAlphaBlendOption`
/// shapes or a custom curve (ADR-0282 point 4 gives each closed form).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
pub enum FadeCurve {
    /// The progress itself.
    #[default]
    Linear,
    /// Smoothstep: 3x² − 2x³ (the same shape as `HermiteCubic`, its Unreal name).
    Smooth,
    /// Unreal's HermiteCubic: 3x² − 2x³, the same shape as `Smooth`.
    HermiteCubic,
    /// Cubic in: x³.
    Cubic,
    /// Half a cosine wave: (1 − cos πx) / 2.
    Sinusoidal,
    /// Quadratic in, then out.
    QuadraticInOut,
    /// Cubic in, then out.
    CubicInOut,
    /// Quartic in, then out.
    QuarticInOut,
    /// Quintic in, then out.
    QuinticInOut,
    /// A quarter circle, slow start: 1 − √(1 − x²).
    CircularIn,
    /// A quarter circle, slow end: √(1 − (x − 1)²).
    CircularOut,
    /// Circular in, then out.
    CircularInOut,
    /// Exponential in: 2^(10x − 10) (0 at 0).
    ExpIn,
    /// Exponential out: 1 − 2^(−10x) (1 at 1).
    ExpOut,
    /// Exponential in, then out.
    ExpInOut,
    /// Godot's `Curve`: cubic Hermite through points on 0..=1, holding the end values outside;
    /// read on 0..1 with its output clamped to 0..1.
    Curve(Vec<CurvePoint>),
}

/// One point of a fade curve (Godot's `Curve` point); tangents are slopes (dy/dx).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct CurvePoint {
    /// The fade's progress, in 0..=1.
    pub x: f32,
    /// The weight there.
    pub y: f32,
    /// The slope into the point.
    #[serde(default)]
    pub left: f32,
    /// The slope out of the point.
    #[serde(default)]
    pub right: f32,
}

/// How a one-shot's shot combines with its base (Godot's `MixMode`; ADR-0282 point 7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum MixMode {
    /// The shot replaces the base by its weight (a blend).
    #[default]
    Blend,
    /// The shot's offset from the skeleton's rest pose is added to the base by its weight.
    Add,
}

/// When a state machine transition may switch (Godot's switch modes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum SwitchMode {
    /// Switch now; the destination starts from its beginning (or where it was, without reset).
    #[default]
    Immediate,
    /// Switch now, seeking the destination to the current state's playback position.
    Sync,
    /// Wait until the current state's playback ends.
    AtEnd,
}

/// Whether a transition is used (Godot's advance modes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
pub enum AdvanceMode {
    /// Never used, not even by travel.
    Disabled,
    /// Used only by travel.
    #[default]
    Enabled,
    /// Taken automatically when its condition holds.
    Auto,
}

/// One input of a transition node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct TransitionInput {
    /// The input node.
    pub node: String,
    /// Restart the input when switching to it.
    #[serde(default = "yes")]
    pub reset: bool,
    /// A looping input's wrap counts as its end (for auto-advance). Default true (Unreal's);
    /// false is Godot's default.
    #[serde(default = "yes")]
    pub break_loop_at_end: bool,
    /// After playing once, move to the next input (after the last, the first), writing its index
    /// to `select` (Godot's auto-advance).
    #[serde(default)]
    pub auto_advance: bool,
}

/// A state machine transition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct StateTransition {
    /// The state it leaves.
    pub from: String,
    /// The state it enters.
    pub to: String,
    /// When it may switch.
    #[serde(default)]
    pub switch: SwitchMode,
    /// Whether it is used.
    #[serde(default)]
    pub advance: AdvanceMode,
    /// A bool or trigger parameter that must hold for `Auto` (none: always).
    #[serde(default)]
    pub condition: Option<String>,
    /// An advance expression over the parameters (ADR-0280) that must also hold for `Auto`.
    #[serde(default)]
    pub expression: Option<String>,
    /// Cross-fade seconds.
    #[serde(default)]
    #[reflect(range(min = 0.0, max = 60.0))]
    pub xfade: f32,
    /// Cross-fade curve.
    #[serde(default)]
    pub curve: FadeCurve,
    /// Play the destination from its beginning.
    #[serde(default = "yes")]
    pub reset: bool,
    /// Lower is preferred by travel and `Auto`.
    #[serde(default = "one")]
    pub priority: u32,
    /// `AtEnd` also switches when a looping state wraps. Default true (Unreal's); false is
    /// Godot's default, where a loop never ends.
    #[serde(default = "yes")]
    pub break_loop_at_end: bool,
    /// `AtEnd` only: fire when this many seconds or fewer are left in the state's cycle; absent or
    /// negative means `xfade`, so the cross-fade completes as the state ends (Unreal's rule).
    #[serde(default)]
    pub trigger_time: Option<f32>,
}

impl StateTransition {
    /// The seconds left in the state's cycle at which `AtEnd` fires (`trigger_time`, else `xfade`).
    pub fn trigger_seconds(&self) -> f32 {
        self.trigger_time
            .filter(|t| *t >= 0.0)
            .unwrap_or(self.xfade)
    }
}

impl StateTransition {
    /// The advance expression parsed and type-checked against `parameters` (none if unset).
    pub fn checked_expression(
        &self,
        parameters: &BTreeMap<String, Parameter>,
    ) -> Result<Option<CheckedExpr>, ExprError> {
        self.expression
            .as_deref()
            .map(|text| Expr::parse(text)?.check(parameters))
            .transpose()
    }
}

fn yes() -> bool {
    true
}

fn one() -> u32 {
    1
}

fn one_second() -> f32 {
    1.0
}

/// Unreal's default for "Max Transitions Per Frame".
fn three() -> u32 {
    3
}

/// One node of a graph; other nodes and parameters are named.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub enum AnimNode {
    /// Plays a clip, bound to the player's skeleton by bone name.
    Clip {
        /// The clip (`asset:<id>#clip/<name>`).
        clip: AssetRef,
        /// Wraps at the end; otherwise holds the last pose.
        #[serde(default = "yes")]
        looping: bool,
        /// Seconds into the clip where it starts and restarts (Unreal's `StartPosition`); always
        /// written, as postcard artifacts can't skip a field.
        #[serde(default)]
        #[reflect(range(min = 0.0, max = 3600.0))]
        start_position: f32,
    },
    /// `a` blended toward `b` by `amount` (0..1).
    Blend2 {
        /// The input at amount 0.
        a: String,
        /// The input at amount 1.
        b: String,
        /// A float parameter.
        amount: String,
        /// Bones blended (empty: all); the others keep `a`.
        #[serde(default)]
        filter: Vec<String>,
    },
    /// Inputs summed by their weights, each clamped to 0..1 and not renormalized; rotations are
    /// normalized once (nlerp; ADR-0282 points 1 and 2).
    BlendN {
        /// The inputs.
        inputs: Vec<String>,
        /// One float parameter per input (clamped to 0..1).
        weights: Vec<String>,
    },
    /// Plays `shot` once over `base` when `request` fires, fading in and out.
    OneShot {
        /// The underlying input.
        base: String,
        /// The input played once.
        shot: String,
        /// A trigger parameter that fires the shot.
        request: String,
        /// Fade-in seconds.
        #[serde(default)]
        #[reflect(range(min = 0.0, max = 60.0))]
        fade_in: f32,
        /// Fade-out seconds, ending at the shot's end.
        #[serde(default)]
        #[reflect(range(min = 0.0, max = 60.0))]
        fade_out: f32,
        /// Fade-in curve (Godot's `fadein_curve`).
        #[serde(default)]
        fade_in_curve: FadeCurve,
        /// Fade-out curve (Godot's `fadeout_curve`).
        #[serde(default)]
        fade_out_curve: FadeCurve,
        /// A looping shot ends (fading out) at its loop's end (default, Unreal's); false plays it
        /// until stopped (Godot's default).
        #[serde(default = "yes")]
        break_loop_at_end: bool,
        /// Bones the shot drives (empty: all); the others keep `base`.
        #[serde(default)]
        filter: Vec<String>,
        /// A trigger parameter that stops the shot at once (Godot's `ABORT` request).
        #[serde(default)]
        abort: Option<String>,
        /// A trigger parameter that fades the shot out over `fade_out` from its current weight
        /// (Godot's `FADE_OUT` request; the weight as Unreal's montage stop, ADR-0282).
        #[serde(default)]
        fade_out_request: Option<String>,
        /// A reset by the parent stops a playing shot; false lets it carry on (Godot's default).
        #[serde(default)]
        abort_on_reset: bool,
        /// Plays the shot again after it ends, `autorestart_delay` plus a random extra later.
        #[serde(default)]
        autorestart: bool,
        /// Seconds from the shot's end to its replay.
        #[serde(default = "one_second")]
        #[reflect(range(min = 0.0, max = 60.0))]
        autorestart_delay: f32,
        /// The most extra seconds added to each replay's delay (drawn from the simulation seed).
        #[serde(default)]
        #[reflect(range(min = 0.0, max = 60.0))]
        autorestart_random_delay: f32,
        /// Blend the shot over the base, or add its offset from the rest pose (version 2).
        #[serde(default)]
        mix: MixMode,
        /// `Add` only: a clip whose first frame replaces the rest pose as the offset's reference,
        /// bone by bone where it has tracks (Godot's `RESET` animation; none: the rest pose).
        #[serde(default)]
        reference: Option<AssetRef>,
    },
    /// Plays `input` at `scale` times the rate.
    TimeScale {
        /// The input.
        input: String,
        /// A float parameter.
        scale: String,
    },
    /// Seeks `input` once to the time `seek_request` holds, when that is ≥ 0; the evaluator then
    /// writes −1 (idle) back (Godot's `AnimationNodeTimeSeek`, M13 13.7).
    TimeSeek {
        /// The input seeked.
        input: String,
        /// A float parameter: a time in seconds, or −1 (any negative) for none.
        seek_request: String,
        /// Fire the input's events between the old and new times (true), or teleport (false).
        #[serde(default = "yes")]
        explicit_elapse: bool,
    },
    /// Plays the input named by `select`, cross-fading when it changes.
    Transition {
        /// The inputs.
        inputs: Vec<TransitionInput>,
        /// An int parameter: the input's index.
        select: String,
        /// Cross-fade seconds.
        #[serde(default)]
        #[reflect(range(min = 0.0, max = 60.0))]
        xfade: f32,
        /// Cross-fade curve.
        #[serde(default)]
        curve: FadeCurve,
        /// Switching to the input already playing restarts it when it resets (Godot's).
        #[serde(default)]
        allow_transition_to_self: bool,
        /// A trigger parameter that asks for the selected input again (a transition to self).
        #[serde(default)]
        request: Option<String>,
    },
    /// States (each a node) joined by transitions; one state plays at a time.
    StateMachine {
        /// States by name, each naming its node.
        states: BTreeMap<String, String>,
        /// The state played first.
        start: String,
        /// The transitions, in priority order within equal priorities.
        #[serde(default)]
        transitions: Vec<StateTransition>,
        /// Transitions taken on one tick at most, a chain ending at one that starts a cross-fade
        /// (Unreal's "Max Transitions Per Frame"; ≥ 1; version 1 machines take 1).
        #[serde(default = "three")]
        max_transitions_per_tick: u32,
    },
}

impl AnimNode {
    /// The nodes this one plays (states in name order).
    pub fn children(&self) -> Vec<&str> {
        match self {
            Self::Clip { .. } => Vec::new(),
            Self::Blend2 { a, b, .. } => vec![a, b],
            Self::BlendN { inputs, .. } => inputs.iter().map(String::as_str).collect(),
            Self::OneShot { base, shot, .. } => vec![base, shot],
            Self::TimeScale { input, .. } => vec![input],
            Self::TimeSeek { input, .. } => vec![input],
            Self::Transition { inputs, .. } => inputs.iter().map(|i| i.node.as_str()).collect(),
            Self::StateMachine { states, .. } => states.values().map(String::as_str).collect(),
        }
    }
}

/// A graph is malformed (each error names the node, or the parameter).
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum AnimGraphError {
    /// Something about one node is wrong.
    #[error("node {node:?}: {reason}")]
    Node {
        /// The node at fault.
        node: String,
        /// What is wrong.
        reason: String,
    },
    /// Something about one state machine transition is wrong (G10).
    #[error("node {node:?}: transition {index}: {reason}")]
    Transition {
        /// The state machine.
        node: String,
        /// The transition's index in its list.
        index: usize,
        /// What is wrong.
        reason: String,
    },
    /// Something about one transition node input is wrong.
    #[error("node {node:?}: input {index}: {reason}")]
    Input {
        /// The transition node.
        node: String,
        /// The input's index in its list.
        index: usize,
        /// What is wrong.
        reason: String,
    },
    /// A state machine transition's advance expression doesn't parse or type-check (G10).
    #[error("node {node:?}: transition {index}: expression column {column}: {reason}")]
    Expression {
        /// The state machine.
        node: String,
        /// The transition's index in its list.
        index: usize,
        /// 1-based column in the expression, in chars.
        column: usize,
        /// What is wrong.
        reason: String,
    },
    /// Nodes play each other in a cycle.
    #[error("graph nodes form a cycle: {}", path.join(" -> "))]
    Cycle {
        /// The cycle, starting and ending at the same node.
        path: Vec<String>,
    },
    /// A parameter is malformed.
    #[error("parameter {parameter:?}: {reason}")]
    Parameter {
        /// The parameter.
        parameter: String,
        /// What is wrong.
        reason: String,
    },
    /// The root names no node.
    #[error("graph root {root:?} names no node; nodes: {known}")]
    MissingRoot {
        /// The root.
        root: String,
        /// Node names.
        known: String,
    },
    /// The text is not a graph.
    #[error("animation graph text: {0}")]
    Parse(String),
}

/// One problem with a graph, as the editor and agents see it (ADR-0422).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct AnimGraphDiagnostic {
    /// What is wrong.
    pub message: String,
    /// The node at fault.
    pub node: Option<String>,
    /// The parameter at fault.
    pub parameter: Option<String>,
    /// The state machine transition at fault (its index).
    pub transition: Option<u32>,
    /// The transition node input at fault (its index).
    pub input: Option<u32>,
    /// The 1-based column in the transition's expression.
    pub column: Option<u32>,
}

impl From<&AnimGraphError> for AnimGraphDiagnostic {
    fn from(e: &AnimGraphError) -> Self {
        let mut d = Self {
            message: e.to_string(),
            node: e.node().map(str::to_owned),
            parameter: None,
            transition: None,
            input: None,
            column: None,
        };
        match e {
            AnimGraphError::Transition { index, .. } => d.transition = Some(count(*index)),
            AnimGraphError::Expression { index, column, .. } => {
                d.transition = Some(count(*index));
                d.column = Some(count(*column));
            }
            AnimGraphError::Input { index, .. } => d.input = Some(count(*index)),
            AnimGraphError::Parameter { parameter, .. } => d.parameter = Some(parameter.clone()),
            _ => {}
        }
        d
    }
}

/// An index as a reflected count (graphs never hold 2³² of anything).
fn count(i: usize) -> u32 {
    u32::try_from(i).unwrap_or(u32::MAX)
}

impl AnimGraphError {
    /// The node at fault (node, transition, expression and cycle errors).
    pub fn node(&self) -> Option<&str> {
        match self {
            Self::Node { node, .. }
            | Self::Transition { node, .. }
            | Self::Input { node, .. }
            | Self::Expression { node, .. } => Some(node),
            Self::Cycle { path } => path.first().map(String::as_str),
            Self::Parameter { .. } | Self::MissingRoot { .. } | Self::Parse(_) => None,
        }
    }
}

impl AnimGraph {
    /// Checks names, references, parameter types, cycles, parents, reachability and values
    /// (the first of [`Self::diagnostics`]).
    pub fn validate(&self) -> Result<(), AnimGraphError> {
        match self.diagnostics().into_iter().next() {
            Some(first) => Err(first),
            None => Ok(()),
        }
    }

    /// Every problem, in [`Self::validate`]'s order (empty: the graph is valid).
    pub fn diagnostics(&self) -> Vec<AnimGraphError> {
        let mut out = self.check_parameters();
        for name in self.nodes.keys() {
            if let Err(reason) = check_name(name) {
                out.push(node_error(name, reason));
            }
        }
        let rooted = self.nodes.contains_key(&self.root);
        if !rooted {
            let known = self.nodes.keys().cloned().collect::<Vec<_>>().join(", ");
            out.push(AnimGraphError::MissingRoot {
                root: self.root.clone(),
                known,
            });
        }
        for (name, node) in &self.nodes {
            if let AnimNode::Transition { inputs, .. } = node {
                out.extend(self.check_inputs(name, inputs));
                continue;
            }
            for child in node.children() {
                if !self.nodes.contains_key(child) {
                    out.push(node_error(name, missing_child(child)));
                }
            }
        }
        out.extend(self.check_acyclic().err());
        out.extend(self.check_parents());
        if rooted {
            let reachable = self.reachable();
            for node in self
                .nodes
                .keys()
                .filter(|n| !reachable.contains(n.as_str()))
            {
                out.push(node_error(
                    node,
                    format!("is not reachable from the root {:?}", self.root),
                ));
            }
        }
        if self.version != ANIMGRAPH_VERSION {
            out.push(AnimGraphError::Parse(format!(
                "graphs in memory are version {ANIMGRAPH_VERSION}, not {}; read_animgraph \
                 migrates older text",
                self.version
            )));
        }
        for (name, node) in &self.nodes {
            self.check_node(name, node, &mut out);
        }
        out
    }

    /// The node named `name`.
    pub fn node(&self, name: &str) -> Option<&AnimNode> {
        self.nodes.get(name)
    }

    /// Every clip the graph uses (played, or an additive reference), sorted, once each.
    pub fn clips(&self) -> BTreeSet<&AssetRef> {
        self.nodes
            .values()
            .filter_map(|n| match n {
                AnimNode::Clip { clip, .. } => Some(clip),
                AnimNode::OneShot { reference, .. } => reference.as_ref(),
                _ => None,
            })
            .collect()
    }

    /// Nodes reachable from the root (missing names are skipped).
    pub fn reachable(&self) -> BTreeSet<&str> {
        let mut seen = BTreeSet::new();
        let mut stack = vec![self.root.as_str()];
        while let Some(name) = stack.pop() {
            let Some((key, node)) = self.nodes.get_key_value(name) else {
                continue;
            };
            if seen.insert(key.as_str()) {
                stack.extend(node.children());
            }
        }
        seen
    }

    fn check_parameters(&self) -> Vec<AnimGraphError> {
        let mut out = Vec::new();
        for (name, p) in &self.parameters {
            let fail = |reason: String| AnimGraphError::Parameter {
                parameter: name.clone(),
                reason,
            };
            if let Err(reason) = check_name(name) {
                out.push(fail(reason));
            } else if let Parameter::Float(v) = p
                && !v.is_finite()
            {
                out.push(fail(format!("default {v} is not finite")));
            }
        }
        out
    }

    fn check_acyclic(&self) -> Result<(), AnimGraphError> {
        let mut done = BTreeSet::new();
        for start in self.nodes.keys() {
            self.visit(start, &mut Vec::new(), &mut done)?;
        }
        Ok(())
    }

    /// Depth-first search; `path` holds the nodes being visited, `done` the finished ones.
    fn visit<'a>(
        &'a self,
        name: &'a str,
        path: &mut Vec<&'a str>,
        done: &mut BTreeSet<&'a str>,
    ) -> Result<(), AnimGraphError> {
        if done.contains(name) {
            return Ok(());
        }
        if let Some(at) = path.iter().position(|n| *n == name) {
            let mut cycle: Vec<String> = path[at..].iter().map(|n| (*n).to_owned()).collect();
            cycle.push(name.to_owned());
            return Err(AnimGraphError::Cycle { path: cycle });
        }
        path.push(name);
        let children = self.nodes.get(name).map(AnimNode::children);
        for child in children.into_iter().flatten() {
            self.visit(child, path, done)?;
        }
        path.pop();
        done.insert(name);
        Ok(())
    }

    /// Each node is played by at most one other (node playback is kept per node).
    fn check_parents(&self) -> Vec<AnimGraphError> {
        let mut out = Vec::new();
        let mut parents: BTreeMap<&str, &str> = BTreeMap::new();
        for (name, node) in &self.nodes {
            for child in node.children() {
                if let Some(first) = parents.insert(child, name) {
                    out.push(node_error(
                        child,
                        format!("is played by both {first:?} and {name:?}; give each its own node"),
                    ));
                }
            }
        }
        out
    }

    fn check_node(&self, name: &str, node: &AnimNode, out: &mut Vec<AnimGraphError>) {
        match node {
            AnimNode::StateMachine {
                states,
                start,
                transitions,
                max_transitions_per_tick,
            } => {
                if *max_transitions_per_tick == 0 {
                    out.push(node_error(
                        name,
                        "max_transitions_per_tick 0 must be at least 1",
                    ));
                }
                self.check_machine(name, states, start, transitions, out);
            }
            _ => {
                if let Err(reason) = self.check_simple(node) {
                    out.push(node_error(name, reason));
                }
            }
        }
    }

    /// Every node kind but the state machine, whose errors may name a transition.
    fn check_simple(&self, node: &AnimNode) -> Result<(), String> {
        match node {
            AnimNode::Clip { start_position, .. } => {
                match start_position.is_finite() && *start_position >= 0.0 {
                    true => Ok(()),
                    false => Err(format!(
                        "start_position {start_position} must be finite and at least 0"
                    )),
                }
            }
            AnimNode::Blend2 { amount, .. } => {
                let v = self.float(amount)?;
                if !(0.0..=1.0).contains(&v) {
                    return Err(format!("amount {amount:?} default {v} is outside 0..=1"));
                }
                Ok(())
            }
            AnimNode::BlendN { inputs, weights } => self.check_blend_n(inputs, weights),
            AnimNode::OneShot {
                request,
                fade_in,
                fade_out,
                fade_in_curve,
                fade_out_curve,
                abort,
                fade_out_request,
                autorestart_delay,
                autorestart_random_delay,
                mix,
                reference,
                ..
            } => {
                if reference.is_some() && *mix != MixMode::Add {
                    return Err("reference applies only to a one-shot with mix: Add".into());
                }
                self.typed(request, Kind::Trigger)?;
                self.optional_trigger("abort", abort.as_deref())?;
                self.optional_trigger("fade_out_request", fade_out_request.as_deref())?;
                seconds("fade_in", *fade_in)?;
                seconds("fade_out", *fade_out)?;
                seconds("autorestart_delay", *autorestart_delay)?;
                seconds("autorestart_random_delay", *autorestart_random_delay)?;
                check_curve("fade_in_curve", fade_in_curve)?;
                check_curve("fade_out_curve", fade_out_curve)
            }
            AnimNode::TimeScale { scale, .. } => self.float(scale).map(|_| ()),
            AnimNode::TimeSeek { seek_request, .. } => self.float(seek_request).map(|_| ()),
            AnimNode::Transition {
                inputs,
                select,
                xfade,
                curve,
                request,
                ..
            } => {
                seconds("xfade", *xfade)?;
                check_curve("curve", curve)?;
                if let Some(r) = request {
                    self.typed(r, Kind::Trigger)
                        .map_err(|e| format!("request: {e}"))?;
                }
                let Parameter::Int(v) = self.typed(select, Kind::Int)? else {
                    unreachable!("typed checked the kind")
                };
                if usize::try_from(v).map_or(true, |i| i >= inputs.len()) {
                    return Err(format!(
                        "select {select:?} default {v} is not one of its {} inputs",
                        inputs.len()
                    ));
                }
                Ok(())
            }
            AnimNode::StateMachine { .. } => unreachable!("check_node checks state machines"),
        }
    }

    /// Each input of transition node `node` plays a node that exists, and no other input's.
    fn check_inputs(&self, node: &str, inputs: &[TransitionInput]) -> Vec<AnimGraphError> {
        let mut out = Vec::new();
        for (index, input) in inputs.iter().enumerate() {
            let fail = |reason: String| AnimGraphError::Input {
                node: node.to_owned(),
                index,
                reason,
            };
            if !self.nodes.contains_key(&input.node) {
                out.push(fail(missing_child(&input.node)));
            } else if let Some(first) = inputs[..index].iter().position(|i| i.node == input.node) {
                out.push(fail(format!(
                    "plays {:?}, as input {first} does; give each input its own node",
                    input.node
                )));
            }
        }
        out
    }

    fn check_blend_n(&self, inputs: &[String], weights: &[String]) -> Result<(), String> {
        if inputs.is_empty() || inputs.len() != weights.len() {
            return Err(format!(
                "needs one weight per input: {} inputs, {} weights",
                inputs.len(),
                weights.len()
            ));
        }
        for w in weights {
            let v = self.float(w)?;
            if v < 0.0 {
                return Err(format!("weight {w:?} default {v} is negative"));
            }
        }
        Ok(())
    }

    fn check_machine(
        &self,
        node: &str,
        states: &BTreeMap<String, String>,
        start: &str,
        transitions: &[StateTransition],
        out: &mut Vec<AnimGraphError>,
    ) {
        for name in states.keys() {
            if let Err(r) = check_name(name) {
                out.push(node_error(node, format!("state {r}")));
            }
        }
        let started = states.contains_key(start);
        if !started {
            out.push(node_error(
                node,
                format!("start state {start:?} is not one of its states"),
            ));
        }
        for (index, t) in transitions.iter().enumerate() {
            if let Err(reason) = self.check_transition(states, t) {
                out.push(AnimGraphError::Transition {
                    node: node.to_owned(),
                    index,
                    reason,
                });
            }
            if let Err(e) = t.checked_expression(&self.parameters) {
                out.push(AnimGraphError::Expression {
                    node: node.to_owned(),
                    index,
                    column: e.column,
                    reason: e.message,
                });
            }
        }
        if started {
            let reachable = reachable_states(start, transitions);
            for lonely in states.keys().filter(|s| !reachable.contains(s.as_str())) {
                out.push(node_error(
                    node,
                    format!("state {lonely:?} is not reachable from the start {start:?}"),
                ));
            }
        }
    }

    fn check_transition(
        &self,
        states: &BTreeMap<String, String>,
        t: &StateTransition,
    ) -> Result<(), String> {
        for end in [&t.from, &t.to] {
            if !states.contains_key(end) {
                return Err(format!("names unknown state {end:?}"));
            }
        }
        if t.from == t.to {
            return Err(format!("goes from {:?} to itself", t.from));
        }
        if let Some(c) = &t.condition
            && !matches!(
                self.parameters.get(c),
                Some(Parameter::Bool(_) | Parameter::Trigger)
            )
        {
            return Err(format!(
                "its condition {c:?} must be a Bool or Trigger parameter"
            ));
        }
        seconds("xfade", t.xfade)?;
        check_trigger_time(t)?;
        check_curve("curve", &t.curve)
    }

    /// The default of float parameter `name`.
    fn float(&self, name: &str) -> Result<f32, String> {
        match self.typed(name, Kind::Float)? {
            Parameter::Float(v) => Ok(v),
            _ => unreachable!("typed checked the kind"),
        }
    }

    /// An optional request: when set, a trigger parameter (errors name the field).
    fn optional_trigger(&self, field: &str, name: Option<&str>) -> Result<(), String> {
        match name {
            Some(name) => self
                .typed(name, Kind::Trigger)
                .map(|_| ())
                .map_err(|e| format!("{field}: {e}")),
            None => Ok(()),
        }
    }

    /// Parameter `name`, which must be of `kind`.
    fn typed(&self, name: &str, kind: Kind) -> Result<Parameter, String> {
        let p = *self
            .parameters
            .get(name)
            .ok_or_else(|| format!("unknown parameter {name:?}"))?;
        if Kind::of(p) != kind {
            return Err(format!("parameter {name:?} must be a {kind:?} parameter"));
        }
        Ok(p)
    }
}

/// A parameter's type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Float,
    Int,
    Bool,
    Trigger,
}

impl Kind {
    fn of(p: Parameter) -> Self {
        match p {
            Parameter::Float(_) => Self::Float,
            Parameter::Int(_) => Self::Int,
            Parameter::Bool(_) => Self::Bool,
            Parameter::Trigger => Self::Trigger,
        }
    }
}

/// States reachable from `start` through transitions that aren't disabled.
fn reachable_states<'a>(start: &'a str, transitions: &'a [StateTransition]) -> BTreeSet<&'a str> {
    let mut seen = BTreeSet::from([start]);
    let mut stack = vec![start];
    while let Some(state) = stack.pop() {
        for t in transitions {
            if t.from == state && t.advance != AdvanceMode::Disabled && seen.insert(t.to.as_str()) {
                stack.push(&t.to);
            }
        }
    }
    seen
}

/// A node plays `child`, which doesn't exist (an empty name is an unplugged pin).
fn missing_child(child: &str) -> String {
    if child.is_empty() {
        "has an input that plays nothing; connect a node to it".to_owned()
    } else {
        format!("plays {child:?}, which doesn't exist")
    }
}

fn node_error(node: &str, reason: impl Into<String>) -> AnimGraphError {
    AnimGraphError::Node {
        node: node.to_owned(),
        reason: reason.into(),
    }
}

pub(crate) fn check_name(name: &str) -> Result<(), String> {
    let ok = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if ok {
        Ok(())
    } else {
        Err(format!(
            "name {name:?} must be non-empty and use only letters, digits, '_' and '-'"
        ))
    }
}

/// A duration field: finite and not negative.
fn seconds(field: &str, value: f32) -> Result<(), String> {
    if value.is_finite() && value >= 0.0 {
        Ok(())
    } else {
        Err(format!("{field} {value} must be finite seconds ≥ 0"))
    }
}

/// A transition's `trigger_time`: finite, and only on an `AtEnd` transition.
fn check_trigger_time(t: &StateTransition) -> Result<(), String> {
    let Some(time) = t.trigger_time else {
        return Ok(());
    };
    if !time.is_finite() {
        return Err(format!("trigger_time {time} must be finite seconds"));
    }
    if t.switch != SwitchMode::AtEnd {
        return Err(format!(
            "trigger_time {time} applies only to AtEnd transitions, not {:?}",
            t.switch
        ));
    }
    Ok(())
}

/// A fade curve's points: at least one, finite, x in 0..=1 and strictly increasing.
fn check_curve(field: &str, curve: &FadeCurve) -> Result<(), String> {
    let FadeCurve::Curve(points) = curve else {
        return Ok(());
    };
    if points.is_empty() {
        return Err(format!("{field} needs at least one point"));
    }
    for (i, p) in points.iter().enumerate() {
        if ![p.x, p.y, p.left, p.right].iter().all(|v| v.is_finite()) {
            return Err(format!("{field} point {i} is not finite"));
        }
        if !(0.0..=1.0).contains(&p.x) {
            return Err(format!("{field} point {i}: x {} is outside 0..=1", p.x));
        }
        if let Some(before) = i.checked_sub(1).map(|b| points[b].x)
            && p.x <= before
        {
            return Err(format!(
                "{field} point {i}: x {} is not after the point before it at {before}; \
                 x must be strictly increasing",
                p.x
            ));
        }
    }
    Ok(())
}

/// Reads and validates `.animgraph.ron` text; version 1 text is migrated to version 2.
pub fn read_animgraph(text: &str) -> Result<AnimGraph, AnimGraphError> {
    let graph = read_animgraph_shape(text)?;
    graph.validate()?;
    Ok(graph)
}

/// Writes a graph as canonical `.animgraph.ron` text (always version 2).
pub fn write_animgraph(graph: &AnimGraph) -> Result<String, AnimGraphError> {
    graph.validate()?;
    write_animgraph_shape(graph)
}

/// Reads `.animgraph.ron` text without validating it (a graph being built; version 1 migrates):
/// only text that isn't a graph at all fails. [`AnimGraph::diagnostics`] says what's wrong.
pub fn read_animgraph_shape(text: &str) -> Result<AnimGraph, AnimGraphError> {
    let parse = |e: concordia_scene::SceneError| AnimGraphError::Parse(e.to_string());
    match crate::anim_graph_migrate::text_version(text).map_err(parse)? {
        None | Some(1) => crate::anim_graph_migrate::read_v1(text),
        Some(v) if v == u64::from(ANIMGRAPH_VERSION) => {
            concordia_scene::read_document::<AnimGraph>(text).map_err(parse)
        }
        Some(other) => Err(AnimGraphError::Parse(format!(
            "version {other} is not supported; this build reads versions 1 and \
             {ANIMGRAPH_VERSION}"
        ))),
    }
}

/// Writes a graph as canonical text whether or not it validates (an empty layout is left out).
pub fn write_animgraph_shape(graph: &AnimGraph) -> Result<String, AnimGraphError> {
    concordia_scene::write_document_with(graph, |json| {
        if let Some(map) = json.as_object_mut()
            && map
                .get("layout")
                .is_some_and(|l| l.as_object().is_some_and(|o| o.is_empty()))
        {
            map.remove("layout");
        }
    })
    .map_err(|e| AnimGraphError::Parse(e.to_string()))
}
