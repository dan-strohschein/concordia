//! `BoundGraph`: an `AnimGraph` bound to one skeleton (clips by bone name, filters to joints) and
//! evaluated at the fixed step (M2 phase 2.4.3; Godot `AnimationTree` semantics).

use std::collections::{BTreeMap, BTreeSet};

use concordia_assets::anim_graph_expr::CheckedExpr;
use concordia_assets::{
    AdvanceMode, AnimGraph, AnimNode, AssetRef, FadeCurve, MixMode, Parameter, StateTransition,
    SwitchMode, TransitionInput, one_shot_active,
};

use concordia_core::id::EntityId;

use crate::clip::BoundClip;
use crate::error::AnimError;
use crate::events::AnimEvent;
use crate::fade::BoundFade;
use crate::graph_eval::Eval;
use crate::graph_player::{AnimGraphPlayer, AnimGraphState, NodeState};
use crate::pose::Pose;
use crate::skeleton::Skeleton;

/// A TimeSeek request meaning "none" (Godot's reset value).
const IDLE_SEEK: f32 = -1.0;

/// A validated graph bound to one skeleton; nodes are indexed in name order.
#[derive(Debug, Clone, PartialEq)]
pub struct BoundGraph {
    pub(crate) names: Vec<String>,
    pub(crate) nodes: Vec<Node>,
    pub(crate) root: usize,
    pub(crate) parameters: BTreeMap<String, Parameter>,
    unmatched: Vec<String>,
    /// Per node: the bool a one-shot's live state is written to (empty for other nodes).
    one_shot_active: Vec<String>,
}

/// A bound node; inputs are node indices, masks are per joint.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Node {
    Clip {
        clip: BoundClip,
        reference: AssetRef,
        looping: bool,
        /// Where (re)starts begin, in clip seconds (wrapped or clamped to the clip).
        start: f32,
    },
    Blend2 {
        a: usize,
        b: usize,
        amount: String,
        mask: Option<Vec<bool>>,
    },
    BlendN {
        inputs: Vec<usize>,
        weights: Vec<String>,
    },
    OneShot {
        base: usize,
        shot: usize,
        request: String,
        fade_in: f32,
        fade_out: f32,
        fade_in_curve: BoundFade,
        fade_out_curve: BoundFade,
        break_loop_at_end: bool,
        mask: Option<Vec<bool>>,
        abort: Option<String>,
        fade_out_request: Option<String>,
        abort_on_reset: bool,
        autorestart: Option<Restart>,
        mix: Mix,
    },
    TimeScale {
        input: usize,
        scale: String,
    },
    TimeSeek {
        input: usize,
        request: String,
        explicit_elapse: bool,
    },
    Transition {
        inputs: Vec<Input>,
        select: String,
        xfade: f32,
        curve: BoundFade,
        allow_transition_to_self: bool,
        request: Option<String>,
    },
    Machine(Machine),
}

/// How a bound one-shot combines its shot with its base.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Mix {
    /// Blend the shot over the base.
    Blend,
    /// Add the shot's offset from `reference`: the skeleton's rest pose (Q7), overwritten by the
    /// reference clip's first frame where it has tracks (Godot's `RESET`), bound once.
    Add { reference: Pose },
}

impl Mix {
    fn bind(
        mode: MixMode,
        skeleton: &Skeleton,
        reference: Option<&BoundClip>,
    ) -> Result<Self, String> {
        Ok(match mode {
            MixMode::Blend => Self::Blend,
            MixMode::Add => {
                let mut pose = skeleton.rest_pose();
                if let Some(clip) = reference {
                    clip.sample(0.0, &mut pose)
                        .map_err(|e| format!("reference: {e}"))?;
                }
                Self::Add { reference: pose }
            }
        })
    }

    /// The format's mode.
    pub(crate) fn mode(&self) -> MixMode {
        match self {
            Self::Blend => MixMode::Blend,
            Self::Add { .. } => MixMode::Add,
        }
    }
}

/// A bound transition node input.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Input {
    pub(crate) node: usize,
    pub(crate) reset: bool,
    /// A looping input's wrap is its end (for auto-advance).
    pub(crate) break_loop_at_end: bool,
    /// After one play, move to the next input (M13 13.4).
    pub(crate) auto_advance: bool,
}

/// A one-shot's autorestart: seconds from its end to its replay, plus up to `random` more.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Restart {
    pub(crate) delay: f32,
    pub(crate) random: f32,
}

/// What a graph's random draws depend on (M13 Q9): the play world's `SimRng` seed and the entity,
/// so a draw never depends on evaluation order or thread count and replays exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphSeed {
    /// The simulation seed (`SimRng::seed`).
    pub sim: [u8; 32],
    /// The entity playing the graph.
    pub entity: EntityId,
}

impl GraphSeed {
    /// The seed for `entity` in a world seeded with `sim`.
    pub fn new(sim: [u8; 32], entity: EntityId) -> Self {
        Self { sim, entity }
    }

    /// A uniform draw in [0, 1): blake3(sim ‖ entity ‖ node index ‖ fires), its first 24 bits.
    pub(crate) fn draw(&self, node: usize, fires: u32) -> f32 {
        let node = u32::try_from(node).unwrap_or(u32::MAX);
        let mut hasher = blake3::Hasher::new();
        hasher.update(&self.sim);
        hasher.update(self.entity.as_uuid().as_bytes());
        hasher.update(&node.to_le_bytes());
        hasher.update(&fires.to_le_bytes());
        let hash = hasher.finalize();
        let mut word = [0; 4];
        word.copy_from_slice(&hash.as_bytes()[..4]);
        (u32::from_le_bytes(word) >> 8) as f32 / (1u32 << 24) as f32
    }
}

/// A bound state machine: states in name order, each with its node.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Machine {
    pub(crate) states: Vec<String>,
    pub(crate) nodes: Vec<usize>,
    pub(crate) start: u32,
    pub(crate) edges: Vec<Edge>,
    /// Edge indices by (priority, file order): the order travel and `Auto` try them in.
    pub(crate) by_priority: Vec<u32>,
    /// Transitions taken on one tick at most (≥ 1).
    pub(crate) max_transitions: u32,
}

/// A bound transition between state indices.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Edge {
    pub(crate) from: u32,
    pub(crate) to: u32,
    pub(crate) switch: SwitchMode,
    pub(crate) advance: AdvanceMode,
    pub(crate) condition: Option<String>,
    /// The advance expression, checked at bind time (ADR-0280).
    pub(crate) expression: Option<CheckedExpr>,
    /// The expression's text, for `anim.inspect`.
    pub(crate) expression_text: Option<String>,
    pub(crate) xfade: f32,
    pub(crate) curve: BoundFade,
    pub(crate) reset: bool,
    pub(crate) break_loop_at_end: bool,
    /// `AtEnd`: fire when this many seconds or fewer are left in the state's cycle.
    pub(crate) trigger: f32,
}

impl BoundGraph {
    /// Validates `graph` and binds it to `skeleton`, getting each clip node's clip from `clips`.
    pub fn bind(
        graph: &AnimGraph,
        skeleton: &Skeleton,
        clips: &mut dyn FnMut(&AssetRef) -> Result<BoundClip, AnimError>,
    ) -> Result<Self, AnimError> {
        graph.validate()?;
        let names: Vec<String> = graph.nodes.keys().cloned().collect();
        let index = |n: &str| names.binary_search_by(|k| k.as_str().cmp(n)).unwrap_or(0);
        let mut unmatched = BTreeSet::new();
        let mut nodes = Vec::with_capacity(names.len());
        for (name, node) in &graph.nodes {
            let bound = bind_node(
                node,
                &graph.parameters,
                &index,
                skeleton,
                &mut unmatched,
                clips,
            )
            .map_err(|reason| AnimError::Graph {
                node: name.clone(),
                reason,
            })?;
            nodes.push(bound);
        }
        let one_shot_active = names
            .iter()
            .zip(&nodes)
            .map(|(name, node)| match node {
                Node::OneShot { .. } => one_shot_active(name),
                _ => String::new(),
            })
            .collect();
        Ok(Self {
            root: index(&graph.root),
            one_shot_active,
            names,
            nodes,
            parameters: graph.parameters.clone(),
            unmatched: unmatched.into_iter().collect(),
        })
    }

    /// Filter bone names the skeleton lacks (sorted, once each).
    pub fn unmatched(&self) -> &[String] {
        &self.unmatched
    }

    /// The playback every node starts with.
    pub fn initial_state(&self) -> AnimGraphState {
        AnimGraphState {
            nodes: (0..self.nodes.len()).map(|n| self.initial(n)).collect(),
        }
    }

    /// The state a state machine node is playing.
    pub fn active_state<'a>(&'a self, state: &AnimGraphState, machine: &str) -> Option<&'a str> {
        let n = self.index_of(machine)?;
        let Node::Machine(m) = &self.nodes[n] else {
            return None;
        };
        let current = state.nodes.get(n)?.current;
        m.states.get(current as usize).map(String::as_str)
    }

    /// Advances the graph by `dt` and writes `pose`; stores the ints it writes back (auto-advance
    /// writes `select`), then clears the player's triggers, travel and start requests, records
    /// each state machine's current state in `states`, and resets the seek
    /// requests it used to −1. `seed` seeds its random draws. Returns the clip events crossed, in firing order.
    pub fn evaluate(
        &self,
        dt: f32,
        seed: &GraphSeed,
        player: &mut AnimGraphPlayer,
        state: &mut AnimGraphState,
        skeleton: &Skeleton,
        pose: &mut Pose,
    ) -> Result<Vec<AnimEvent>, AnimError> {
        Ok(self.run(dt, seed, player, state, skeleton, pose, false).0)
    }

    /// [`Self::evaluate`], also returning each node's share of the output pose, indexed like
    /// [`Self::node_names`] (previews; gameplay doesn't pay for it).
    pub fn evaluate_traced(
        &self,
        dt: f32,
        seed: &GraphSeed,
        player: &mut AnimGraphPlayer,
        state: &mut AnimGraphState,
        skeleton: &Skeleton,
        pose: &mut Pose,
    ) -> (Vec<AnimEvent>, Vec<f32>) {
        self.run(dt, seed, player, state, skeleton, pose, true)
    }

    /// The node names, in the order states and weights index them.
    pub fn node_names(&self) -> &[String] {
        &self.names
    }

    #[allow(clippy::too_many_arguments, reason = "one evaluation's inputs")]
    fn run(
        &self,
        dt: f32,
        seed: &GraphSeed,
        player: &mut AnimGraphPlayer,
        state: &mut AnimGraphState,
        skeleton: &Skeleton,
        pose: &mut Pose,
        trace: bool,
    ) -> (Vec<AnimEvent>, Vec<f32>) {
        if state.nodes.len() != self.nodes.len() {
            *state = self.initial_state();
        }
        self.sanitize(state);
        let dt = if dt.is_finite() { dt } else { 0.0 };
        let mut eval = Eval::new(self, player, skeleton, seed);
        if trace {
            eval = eval.traced();
        }
        eval.node(self.root, dt, &mut state.nodes, pose);
        let used = eval.used_seeks();
        let written = eval.written_ints();
        let weights = if trace { eval.weights() } else { Vec::new() };
        let events = eval.events();
        for request in used {
            player.floats.insert(request, IDLE_SEEK);
        }
        player.ints.extend(written);
        player.triggers.clear();
        player.travel.clear();
        player.start.clear();
        self.write_states(state, player);
        self.write_one_shots(state, player);
        (events, weights)
    }

    /// Records each one-shot's live state as its bool `<node>-active` (Godot's read-only
    /// `parameters/<node>/active`, Unreal's `Montage_IsActive`). Allocates only on first write.
    fn write_one_shots(&self, state: &AnimGraphState, player: &mut AnimGraphPlayer) {
        for (n, node) in self.nodes.iter().enumerate() {
            if !matches!(node, Node::OneShot { .. }) {
                continue;
            }
            let active = state.nodes.get(n).is_some_and(|s| s.active);
            let name = &self.one_shot_active[n];
            match player.bools.get_mut(name) {
                Some(held) => *held = active,
                None => {
                    player.bools.insert(name.clone(), active);
                }
            }
        }
    }

    /// Records each state machine's current state in the player (Godot's `get_current_node`).
    /// Allocates only when a machine's state changes (a warmed-up graph allocates nothing).
    fn write_states(&self, state: &AnimGraphState, player: &mut AnimGraphPlayer) {
        for (n, node) in self.nodes.iter().enumerate() {
            let Node::Machine(m) = node else {
                continue;
            };
            let current = state.nodes.get(n).map(|s| s.current as usize);
            let Some(name) = current.and_then(|c| m.states.get(c)) else {
                continue;
            };
            match player.states.get_mut(&self.names[n]) {
                Some(held) if held == name => {}
                Some(held) => held.clone_from(name),
                None => {
                    player.states.insert(self.names[n].clone(), name.clone());
                }
            }
        }
    }

    /// The node named `name`.
    pub(crate) fn index_of(&self, name: &str) -> Option<usize> {
        self.names.binary_search_by(|k| k.as_str().cmp(name)).ok()
    }

    /// Node `n`'s starting playback.
    pub(crate) fn initial(&self, n: usize) -> NodeState {
        let current = match &self.nodes[n] {
            Node::Transition { select, .. } => match self.parameters.get(select) {
                Some(Parameter::Int(v)) => u32::try_from(*v).unwrap_or(0),
                _ => 0,
            },
            Node::Machine(m) => m.start,
            _ => 0,
        };
        let time = match &self.nodes[n] {
            Node::Clip { start, .. } => *start,
            _ => 0.0,
        };
        NodeState {
            current,
            time,
            ..NodeState::default()
        }
    }

    /// Resets entries that point outside the graph (a state edited by hand), so evaluation never
    /// indexes out of range.
    fn sanitize(&self, state: &mut AnimGraphState) {
        for (n, s) in state.nodes.iter_mut().enumerate() {
            if !self.fits(n, s) {
                *s = self.initial(n);
            }
        }
    }

    fn fits(&self, n: usize, s: &NodeState) -> bool {
        let finite = s.time.is_finite()
            && s.fade.is_finite()
            && s.position.is_finite()
            && s.restart_in.is_none_or(f32::is_finite)
            && s.fading_out.is_none_or(|w| (0.0..=1.0).contains(&w));
        let count = match &self.nodes[n] {
            Node::Transition { inputs, .. } => inputs.len(),
            Node::Machine(m) => {
                let edges_ok = s
                    .via
                    .iter()
                    .chain(&s.path)
                    .all(|e| (*e as usize) < m.edges.len());
                if !edges_ok {
                    return false;
                }
                m.states.len()
            }
            _ => 1,
        };
        let index_ok = |i: u32| (i as usize) < count;
        finite
            && index_ok(s.current)
            && s.previous.is_none_or(index_ok)
            && s.pending.is_none_or(index_ok)
    }
}

/// The one-shot's reference clip, bound (none without one).
fn bound_reference(
    reference: Option<&AssetRef>,
    clips: &mut dyn FnMut(&AssetRef) -> Result<BoundClip, AnimError>,
) -> Result<Option<BoundClip>, String> {
    reference
        .map(|r| clips(r).map_err(|e| format!("reference {r}: {e}")))
        .transpose()
}

/// Binds one node: names become indices, clips are bound, filters become joint masks; a clip
/// that can't be bound is the reason returned.
fn bind_node(
    node: &AnimNode,
    parameters: &BTreeMap<String, Parameter>,
    index: &dyn Fn(&str) -> usize,
    skeleton: &Skeleton,
    unmatched: &mut BTreeSet<String>,
    clips: &mut dyn FnMut(&AssetRef) -> Result<BoundClip, AnimError>,
) -> Result<Node, String> {
    Ok(match node {
        AnimNode::Clip {
            clip,
            looping,
            start_position,
        } => {
            let bound = clips(clip).map_err(|e| format!("clip {clip}: {e}"))?;
            let start = crate::player::advance(0.0, *start_position, bound.duration(), *looping);
            Node::Clip {
                clip: bound,
                reference: clip.clone(),
                looping: *looping,
                start,
            }
        }
        AnimNode::Blend2 {
            a,
            b,
            amount,
            filter,
        } => Node::Blend2 {
            a: index(a),
            b: index(b),
            amount: amount.clone(),
            mask: mask(filter, skeleton, unmatched),
        },
        AnimNode::BlendN { inputs, weights } => Node::BlendN {
            inputs: inputs.iter().map(|i| index(i)).collect(),
            weights: weights.clone(),
        },
        AnimNode::OneShot {
            base,
            shot,
            request,
            fade_in,
            fade_out,
            fade_in_curve,
            fade_out_curve,
            break_loop_at_end,
            filter,
            abort,
            fade_out_request,
            abort_on_reset,
            autorestart,
            autorestart_delay,
            autorestart_random_delay,
            mix,
            reference,
        } => Node::OneShot {
            base: index(base),
            shot: index(shot),
            request: request.clone(),
            fade_in: *fade_in,
            fade_out: *fade_out,
            fade_in_curve: fade(fade_in_curve).map_err(|e| format!("fade_in_curve: {e}"))?,
            fade_out_curve: fade(fade_out_curve).map_err(|e| format!("fade_out_curve: {e}"))?,
            break_loop_at_end: *break_loop_at_end,
            mask: mask(filter, skeleton, unmatched),
            abort: abort.clone(),
            fade_out_request: fade_out_request.clone(),
            abort_on_reset: *abort_on_reset,
            autorestart: autorestart.then_some(Restart {
                delay: *autorestart_delay,
                random: *autorestart_random_delay,
            }),
            mix: Mix::bind(
                *mix,
                skeleton,
                bound_reference(reference.as_ref(), clips)?.as_ref(),
            )?,
        },
        AnimNode::TimeScale { input, scale } => Node::TimeScale {
            input: index(input),
            scale: scale.clone(),
        },
        AnimNode::TimeSeek {
            input,
            seek_request,
            explicit_elapse,
        } => Node::TimeSeek {
            input: index(input),
            request: seek_request.clone(),
            explicit_elapse: *explicit_elapse,
        },
        AnimNode::Transition {
            inputs,
            select,
            xfade,
            curve,
            allow_transition_to_self,
            request,
        } => Node::Transition {
            inputs: inputs.iter().map(|i| input(i, index)).collect(),
            select: select.clone(),
            xfade: *xfade,
            curve: fade(curve).map_err(|e| format!("curve: {e}"))?,
            allow_transition_to_self: *allow_transition_to_self,
            request: request.clone(),
        },
        AnimNode::StateMachine {
            states,
            start,
            transitions,
            max_transitions_per_tick,
        } => {
            let mut m = machine(states, start, transitions, index, parameters)?;
            debug_assert!(*max_transitions_per_tick >= 1, "validate checked it");
            m.max_transitions = *max_transitions_per_tick;
            Node::Machine(m)
        }
    })
}

fn input(i: &TransitionInput, index: &dyn Fn(&str) -> usize) -> Input {
    Input {
        node: index(&i.node),
        reset: i.reset,
        break_loop_at_end: i.break_loop_at_end,
        auto_advance: i.auto_advance,
    }
}

/// A fade curve bound for evaluation; points become M12's keyed curve.
fn fade(curve: &FadeCurve) -> Result<BoundFade, String> {
    BoundFade::bind(curve).map_err(|e| e.to_string())
}

/// Joints a filter names, as a mask (`None`: an empty filter, every joint); unknown names are
/// collected.
fn mask(
    filter: &[String],
    skeleton: &Skeleton,
    unmatched: &mut BTreeSet<String>,
) -> Option<Vec<bool>> {
    if filter.is_empty() {
        return None;
    }
    let mut mask = vec![false; skeleton.len()];
    for bone in filter {
        match skeleton.index_of(bone) {
            Some(j) => mask[j] = true,
            None => {
                unmatched.insert(bone.clone());
            }
        }
    }
    Some(mask)
}

fn machine(
    states: &BTreeMap<String, String>,
    start: &str,
    transitions: &[StateTransition],
    index: &dyn Fn(&str) -> usize,
    parameters: &BTreeMap<String, Parameter>,
) -> Result<Machine, String> {
    let names: Vec<String> = states.keys().cloned().collect();
    let state = |s: &str| {
        let i = names.binary_search_by(|k| k.as_str().cmp(s)).unwrap_or(0);
        u32::try_from(i).unwrap_or(0)
    };
    let edges: Vec<Edge> = transitions
        .iter()
        .enumerate()
        .map(|(i, t)| {
            Ok(Edge {
                from: state(&t.from),
                to: state(&t.to),
                switch: t.switch,
                advance: t.advance,
                condition: t.condition.clone(),
                expression: t
                    .checked_expression(parameters)
                    .map_err(|e| format!("transition {i} expression: {e}"))?,
                expression_text: t.expression.clone(),
                xfade: t.xfade,
                curve: fade(&t.curve).map_err(|e| format!("transition {i} curve: {e}"))?,
                reset: t.reset,
                break_loop_at_end: t.break_loop_at_end,
                trigger: t.trigger_seconds(),
            })
        })
        .collect::<Result<_, String>>()?;
    let mut by_priority: Vec<u32> = (0..edges.len())
        .map(|e| u32::try_from(e).unwrap_or(u32::MAX))
        .collect();
    by_priority.sort_by_key(|e| (transitions[*e as usize].priority, *e));
    Ok(Machine {
        nodes: states.values().map(|n| index(n)).collect(),
        start: state(start),
        states: names,
        edges,
        by_priority,
        max_transitions: 1,
    })
}
