//! A Godot `AnimationTree`'s root node as an `.animgraph.ron` version 2 graph: blend trees are
//! flattened (nodes named by their parameter paths), Godot's defaults that differ from the
//! engine's are written explicitly (ADR-0282), and the nodes M13 left out are reported.

use std::collections::BTreeMap;

use concordia_assets::{
    AdvanceMode, AnimGraph, AnimNode, AssetRef, FadeCurve, MixMode, Parameter, StateTransition,
    SwitchMode, TransitionInput, one_shot_active,
};
use concordia_interchange::{ANIMATION_REF_KIND, IxId, ReportCategory, Severity};

use super::clips::{PlayerClips, RESET};
use super::curve::{fade_curve, mirrored};
use super::expression::{ExpressionOutcome, map_expression};
use super::{join, parameter_name};
use crate::map::value::number;
use crate::map::view::{MappedNode, NodeView};
use crate::map::world::res::Res;
use crate::text::GodotVariant;

/// Godot node types M13 left to the backlog: reported, never mapped (the plan's banner).
pub const UNMAPPED_NODES: [&str; 6] = [
    "AnimationNodeBlendSpace1D",
    "AnimationNodeBlendSpace2D",
    "AnimationNodeAdd2",
    "AnimationNodeAdd3",
    "AnimationNodeSub2",
    "AnimationNodeBlend3",
];

/// `AnimationNodeStateMachineTransition.SwitchMode`.
const SWITCH_SYNC: i64 = 1;
const SWITCH_AT_END: i64 = 2;
/// `AnimationNodeStateMachineTransition.AdvanceMode`.
const ADVANCE_DISABLED: i64 = 0;
const ADVANCE_AUTO: i64 = 2;
/// `AnimationNodeOneShot.MixMode.MIX_MODE_ADD`.
const MIX_MODE_ADD: i64 = 1;
/// `AnimationNodeStateMachine.StateMachineType.STATE_MACHINE_TYPE_ROOT`.
const MACHINE_ROOT: i64 = 0;
/// `AnimationNodeAnimation.PlayMode.PLAY_MODE_BACKWARD`.
const PLAY_BACKWARD: i64 = 1;
/// How close a custom timeline's length must be to its clip's to count as the same, in seconds.
const TIMELINE_EPSILON: f64 = 1e-3;
/// The state machines' special states.
const START: &str = "Start";
const END: &str = "End";

/// What graph building reads besides the tree's resources.
pub(crate) struct Inputs<'a, 'v> {
    /// The tree node (its `parameters/*` values are the defaults).
    pub tree: &'a NodeView<'v>,
    /// The player's clips by name.
    pub clips: &'a PlayerClips,
    /// The node advance expressions read (`advance_expression_base_node`).
    pub expression_base: Option<NodeView<'v>>,
}

/// A graph being built: the graph, the clips it uses (by index) and what was reported.
pub(crate) struct Builder<'a, 'v> {
    inputs: Inputs<'a, 'v>,
    graph: AnimGraph,
    animations: Vec<IxId>,
    /// Each node's inputs by port, as graph names (keyed by the node's graph name).
    ports: BTreeMap<String, Vec<Port>>,
    /// Blend-tree nodes already converted (graph name → what plays).
    converted: BTreeMap<String, Option<String>>,
    /// Graph nodes that already have a parent (a graph node has one).
    claimed: std::collections::BTreeSet<String>,
    out: &'a mut MappedNode,
}

/// A Godot path inside the tree (its parameter path, without `parameters/`).
type Path = Vec<String>;

/// One connected input of a blend-tree node.
struct Port {
    /// The input's index.
    index: usize,
    /// The blend-tree node connected there.
    from: String,
    /// What plays there, as a graph name (`None`: `from` plays nothing the engine can map).
    plays: Option<String>,
}

impl<'a, 'v> Builder<'a, 'v> {
    pub(crate) fn new(inputs: Inputs<'a, 'v>, out: &'a mut MappedNode) -> Self {
        Self {
            inputs,
            graph: AnimGraph::default(),
            animations: Vec::new(),
            ports: BTreeMap::new(),
            converted: BTreeMap::new(),
            claimed: std::collections::BTreeSet::new(),
            out,
        }
    }

    /// The graph of `root` (the tree's `tree_root`) and the clips it references, by index.
    pub(crate) fn build(mut self, root: &Res<'v>) -> Result<(AnimGraph, Vec<IxId>), String> {
        let name = self
            .node(root, &Vec::new())
            .ok_or("the tree's root plays nothing the engine can map")?;
        self.graph.root = name;
        self.prune();
        self.graph.validate().map_err(|e| e.to_string())?;
        Ok((self.graph, self.animations))
    }

    /// Drops nodes the root doesn't play (inputs of nodes that were reported, not mapped).
    fn prune(&mut self) {
        let mut reached = std::collections::BTreeSet::new();
        let mut stack = vec![self.graph.root.clone()];
        while let Some(n) = stack.pop() {
            if !reached.insert(n.clone()) {
                continue;
            }
            if let Some(node) = self.graph.nodes.get(&n) {
                stack.extend(node.children().into_iter().map(str::to_owned));
            }
        }
        self.graph.nodes.retain(|n, _| reached.contains(n));
    }

    /// Converts the node `res` at `path`; returns its graph name (none: nothing to play).
    fn node(&mut self, res: &Res<'v>, path: &Path) -> Option<String> {
        let name = join(path.iter().map(String::as_str));
        let node = match res.type_name {
            "AnimationNodeAnimation" => self.clip(res, &name)?,
            "AnimationNodeBlendTree" => return self.blend_tree(res, path),
            "AnimationNodeStateMachine" => self.machine(res, path, &name)?,
            "AnimationNodeBlend2" => self.blend2(res, path, &name)?,
            "AnimationNodeOneShot" => self.one_shot(res, path, &name)?,
            "AnimationNodeTimeScale" => AnimNode::TimeScale {
                input: self.input(path, 0)?,
                scale: self.float_param(path, "scale", 1.0),
            },
            "AnimationNodeTimeSeek" => AnimNode::TimeSeek {
                input: self.input(path, 0)?,
                seek_request: self.float_param(path, "seek_request", -1.0),
                explicit_elapse: bool_of(res, "explicit_elapse", true),
            },
            "AnimationNodeTransition" => self.transition(res, path, &name)?,
            other => return self.unmapped(res, other, path),
        };
        self.graph.nodes.insert(name.clone(), node);
        Some(name)
    }

    // ---- clips -------------------------------------------------------------------------------

    fn clip(&mut self, res: &Res<'v>, name: &str) -> Option<AnimNode> {
        let wanted = res
            .get("animation")
            .and_then(GodotVariant::as_str)
            .unwrap_or("");
        let Some(anim) = self.inputs.clips.clips.get(wanted) else {
            let why = match self.inputs.clips.dropped.contains(wanted) {
                true => {
                    "which the tree's player has but the import couldn't map (see the player's libraries entries)"
                }
                false => "which the tree's player doesn't have",
            };
            self.note(
                Severity::Blocked,
                name,
                "animation",
                format!("{name} plays animation {wanted:?}, {why}"),
            );
            return None;
        };
        if res.get("play_mode").and_then(GodotVariant::as_int) == Some(PLAY_BACKWARD) {
            self.note(
                Severity::Approximated,
                name,
                "play_mode",
                format!("{name} plays backwards in Godot; the clip plays forwards"),
            );
        }
        let (looping, start_position) = match bool_of(res, "use_custom_timeline", false) {
            true => self.custom_timeline(res, name, anim.duration_s),
            false => (anim.looping, 0.0),
        };
        let index = self.animation(&anim.id.clone());
        Some(AnimNode::Clip {
            clip: animation_ref(index),
            looping,
            start_position,
        })
    }

    /// A custom timeline (Godot 4.3+) as the clip's loop flag and start position (Unreal's
    /// sequence player `bLoopAnimation` and `StartPosition`); a timeline whose length differs from
    /// the clip's (`duration`, 0 when unknown), or that stretches it, is reported.
    fn custom_timeline(&mut self, res: &Res<'v>, name: &str, duration: f64) -> (bool, f32) {
        let mode = int_of(res, "loop_mode", 0);
        let looping = super::track::loop_flag(mode, name, &format!("tree_root/{name}"), self.out);
        let offset = res.get("start_offset").and_then(number).unwrap_or(0.0);
        let start = match (offset.is_finite(), looping && duration > 0.0) {
            (false, _) => 0.0,
            (true, true) => offset.rem_euclid(duration),
            (true, false) => offset.max(0.0),
        };
        if start != offset {
            let message = format!("{name}'s start offset {offset} starts the clip at {start} s");
            self.note(Severity::Approximated, name, "start_offset", message);
        }
        self.timeline_length(res, name, duration);
        (looping, start as f32)
    }

    /// Reports a custom timeline's length when the engine can't follow it: a stretched timeline
    /// (the engine plays the clip at its own speed), or one whose length isn't the clip's.
    fn timeline_length(&mut self, res: &Res<'v>, name: &str, duration: f64) {
        let length = res.get("timeline_length").and_then(number).unwrap_or(1.0);
        let same = duration > 0.0 && (length - duration).abs() < TIMELINE_EPSILON;
        let why = match (bool_of(res, "stretch_time_scale", true), same) {
            (_, true) => return,
            (true, false) => "stretches the clip to it; the clip plays at its own speed",
            (false, false) if duration > 0.0 => {
                "differs from the clip's; the clip's own length is used"
            }
            (false, false) => {
                "is the clip's own length in the engine (a model clip's isn't known at import)"
            }
        };
        let message = format!("{name}'s timeline length {length} s {why}");
        self.note(Severity::Approximated, name, "timeline_length", message);
    }

    /// The index of `id` in the graph's clip list (added once).
    fn animation(&mut self, id: &IxId) -> usize {
        match self.animations.iter().position(|a| a == id) {
            Some(i) => i,
            None => {
                self.animations.push(id.clone());
                self.animations.len() - 1
            }
        }
    }

    // ---- blend trees -------------------------------------------------------------------------

    /// A blend tree: its nodes join the graph; returns what its output plays.
    fn blend_tree(&mut self, res: &Res<'v>, path: &Path) -> Option<String> {
        let (connections, skipped) = connections(res);
        let tree_name = join(path.iter().map(String::as_str));
        for why in skipped {
            self.note(Severity::Dropped, &tree_name, "node_connections", why);
        }
        let source = connections
            .iter()
            .find(|c| c.to == "output" && c.port == 0)
            .map(|c| c.from.clone());
        let Some(source) = source else {
            self.note(
                Severity::Blocked,
                &tree_name,
                "output",
                "the blend tree's output is not connected".to_owned(),
            );
            return None;
        };
        self.tree_node(res, path, &connections, &source)
    }

    /// Converts blend-tree node `name` (inside the tree at `path`).
    fn tree_node(
        &mut self,
        tree: &Res<'v>,
        path: &Path,
        connections: &[Connection],
        name: &str,
    ) -> Option<String> {
        let mut here = path.clone();
        here.push(name.to_owned());
        let graph_name = join(here.iter().map(String::as_str));
        if let Some(done) = self.converted.get(&graph_name) {
            return done.clone();
        }
        // Marked first, so a cycle stops here instead of recursing.
        self.converted.insert(graph_name.clone(), None);
        let Some(res) = tree.sub(&format!("nodes/{name}/node")) else {
            self.note(
                Severity::Blocked,
                &graph_name,
                "node_connections",
                format!("node_connections names {name}, which is not a node of the blend tree"),
            );
            return None;
        };
        let mut ports = Vec::new();
        for c in connections.iter().filter(|c| c.to == name) {
            let input = self.tree_node(tree, path, connections, &c.from);
            ports.push(Port {
                index: c.port,
                from: c.from.clone(),
                plays: input.and_then(|i| self.claim(i, &graph_name)),
            });
        }
        self.ports.insert(graph_name.clone(), ports);
        let played = self.node(&res, &here);
        self.converted.insert(graph_name, played.clone());
        played
    }

    /// `input` as an input of `consumer`: a clip feeding a second input is copied (Godot lets
    /// one node feed several; a graph node has one parent); anything else is reported.
    fn claim(&mut self, input: String, consumer: &str) -> Option<String> {
        if self.claimed.insert(input.clone()) {
            return Some(input);
        }
        let node = self.graph.nodes.get(&input).cloned();
        match node {
            Some(clip @ AnimNode::Clip { .. }) => {
                let copy = (2..)
                    .map(|i| format!("{input}-{i}"))
                    .find(|n| !self.graph.nodes.contains_key(n))?;
                self.graph.nodes.insert(copy.clone(), clip);
                self.claimed.insert(copy.clone());
                Some(copy)
            }
            _ => {
                self.note(Severity::Blocked, consumer, "fan_out", format!("{input} feeds more than one input ({consumer} too); only clips can be copied for that"));
                None
            }
        }
    }

    /// The graph name of input `port` of the node at `path`.
    fn input(&mut self, path: &Path, port: usize) -> Option<String> {
        let name = join(path.iter().map(String::as_str));
        let connected = self
            .ports
            .get(&name)
            .and_then(|p| p.iter().find(|p| p.index == port))
            .map(|p| (p.from.clone(), p.plays.clone()));
        let why = match connected {
            Some((_, Some(plays))) => return Some(plays),
            Some((from, None)) => format!(
                "{name}'s input {port} is {from}, which plays nothing the engine can map (see {from}'s entries)"
            ),
            None => format!("{name}'s input {port} is not connected"),
        };
        self.note(Severity::Blocked, &name, "input", why);
        None
    }

    fn blend2(&mut self, res: &Res<'v>, path: &Path, name: &str) -> Option<AnimNode> {
        if res.get("sync") == Some(&GodotVariant::Bool(true)) {
            self.note(Severity::NeedsAgent, name, "unmapped:sync", format!("{name} syncs its inputs (Godot's sync); M13 left sync to the backlog, so they play unsynced"));
        }
        Some(AnimNode::Blend2 {
            a: self.input(path, 0)?,
            b: self.input(path, 1)?,
            amount: self.float_param(path, "blend_amount", 0.0),
            filter: filter(res),
        })
    }

    fn one_shot(&mut self, res: &Res<'v>, path: &Path, name: &str) -> Option<AnimNode> {
        let base = self.input(path, 0)?;
        let shot = self.input(path, 1)?;
        let trigger = |b: &mut Self, what: &str| {
            let n = format!("{name}-{what}");
            b.graph.parameters.insert(n.clone(), Parameter::Trigger);
            n
        };
        let request = trigger(self, "request");
        // Godot's read-only `parameters/<name>/active`, written by the engine each evaluation.
        self.graph
            .parameters
            .insert(one_shot_active(name), Parameter::Bool(false));
        let abort = Some(trigger(self, "abort"));
        let fade_out_request = Some(trigger(self, "fade_out"));
        if let Some(pending) = self
            .default_of(path, "request")
            .and_then(GodotVariant::as_int)
            .filter(|r| *r != 0)
        {
            self.note(Severity::Approximated, name, "request", format!("{name}'s request {pending} is pending in the scene; the game fires it on its first tick"));
        }
        let mix = match int_of(res, "mix_mode", 0) == MIX_MODE_ADD {
            true => MixMode::Add,
            false => MixMode::Blend,
        };
        let reference = match mix {
            MixMode::Add => self.reset_reference(name),
            MixMode::Blend => None,
        };
        Some(AnimNode::OneShot {
            base,
            shot,
            request,
            fade_in: seconds(res, "fadein_time"),
            fade_out: seconds(res, "fadeout_time"),
            fade_in_curve: self.curve(res, "fadein_curve", name, false),
            fade_out_curve: self.curve(res, "fadeout_curve", name, false),
            break_loop_at_end: bool_of(res, "break_loop_at_end", false),
            filter: filter(res),
            abort,
            fade_out_request,
            abort_on_reset: bool_of(res, "abort_on_reset", false),
            autorestart: bool_of(res, "autorestart", false),
            autorestart_delay: res.get("autorestart_delay").and_then(number).unwrap_or(1.0) as f32,
            autorestart_random_delay: seconds(res, "autorestart_random_delay"),
            mix,
            reference,
        })
    }

    /// The player's `RESET` animation as an additive one-shot's reference (none without one).
    fn reset_reference(&mut self, name: &str) -> Option<AssetRef> {
        let reset = self.inputs.clips.clips.get(RESET)?.id.clone();
        self.note(
            Severity::Info,
            name,
            "reference",
            format!("{name} adds against the player's RESET animation, as Godot does"),
        );
        Some(animation_ref(self.animation(&reset)))
    }

    fn transition(&mut self, res: &Res<'v>, path: &Path, name: &str) -> Option<AnimNode> {
        let count = transition_inputs(res);
        let mut inputs = Vec::with_capacity(count);
        let mut names = Vec::with_capacity(count);
        for i in 0..count {
            let key = |k: &str| format!("input_{i}/{k}");
            names.push(
                res.get(&key("name"))
                    .and_then(GodotVariant::as_str)
                    .unwrap_or("")
                    .to_owned(),
            );
            inputs.push(TransitionInput {
                node: self.input(path, i)?,
                reset: bool_of(res, &key("reset"), true),
                break_loop_at_end: bool_of(res, &key("break_loop_at_end"), false),
                auto_advance: bool_of(res, &key("auto_advance"), false),
            });
        }
        let select = format!("{name}-current_index");
        let current = ["transition_request", "current_state"]
            .iter()
            .find_map(|k| {
                self.default_of(path, k)
                    .and_then(GodotVariant::as_str)
                    .filter(|s| !s.is_empty())
            })
            .and_then(|s| names.iter().position(|n| n == s))
            .unwrap_or(0);
        self.graph
            .parameters
            .insert(select.clone(), Parameter::Int(current as i32));
        let request = format!("{name}-transition_request");
        self.graph
            .parameters
            .insert(request.clone(), Parameter::Trigger);
        Some(AnimNode::Transition {
            inputs,
            select,
            xfade: seconds(res, "xfade_time"),
            curve: self.curve(res, "xfade_curve", name, true),
            allow_transition_to_self: bool_of(res, "allow_transition_to_self", false),
            request: Some(request),
        })
    }

    // ---- state machines ----------------------------------------------------------------------

    fn machine(&mut self, res: &Res<'v>, path: &Path, name: &str) -> Option<AnimNode> {
        if int_of(res, "state_machine_type", MACHINE_ROOT) != MACHINE_ROOT {
            self.note(Severity::NeedsAgent, name, "unmapped:state_machine_type", format!("{name} is a nested or grouped machine; M13 left those to the backlog, so it plays as an independent machine (no travel across levels, no End exit)"));
        }
        if bool_of(res, "allow_transition_to_self", false) {
            self.note(Severity::NeedsAgent, name, "unmapped:allow_transition_to_self", format!("{name} lets travel restart the current state; travel to the current state does nothing in the engine"));
        }
        let mut states = BTreeMap::new();
        let order = state_names(res);
        for state in order.iter().cloned() {
            let Some(node) = res.sub(&format!("states/{state}/node")) else {
                continue;
            };
            if node.type_name == "AnimationNodeStateMachine" {
                self.note(Severity::NeedsAgent, name, "unmapped:nested_machine", format!("state {state} of {name} is a machine; M13 left nested machines to the backlog, so it plays as an independent machine"));
            }
            let mut here = path.clone();
            here.push(state.clone());
            if let Some(n) = self.node(&node, &here) {
                states.insert(state, n);
            }
        }
        let mut transitions = Vec::new();
        let mut start = None;
        for (from, to, t) in machine_transitions(res) {
            if from == START {
                // Godot starts with the last transition from Start (measured, 4.7).
                start = Some(to);
                continue;
            }
            if from == END || to == END {
                self.note(Severity::NeedsAgent, name, "unmapped:end_state", format!("{name}: the transition {from} → {to} uses the End state, which M13 left to the backlog; it is dropped"));
                continue;
            }
            if !(states.contains_key(&from) && states.contains_key(&to)) {
                continue;
            }
            if let Some(t) = t {
                let mapped = self.state_transition(&t, path, name, &from, &to);
                transitions.push(mapped);
            }
        }
        let start = start.filter(|s| states.contains_key(s)).or_else(|| {
            self.note(
                Severity::Approximated,
                name,
                "start",
                format!("{name} has no transition from Start (Godot plays nothing); it starts in its first state"),
            );
            order.iter().find(|s| states.contains_key(*s)).cloned()
        })?;
        let count = u32::try_from(states.len()).unwrap_or(u32::MAX);
        Some(AnimNode::StateMachine {
            states,
            start,
            transitions,
            // Godot chains without limit (ADR-0282 point 11); a chain longer than the states
            // would revisit one, so this never stops a chain Godot takes.
            max_transitions_per_tick: count.max(1),
        })
    }

    fn state_transition(
        &mut self,
        t: &Res<'v>,
        path: &Path,
        machine: &str,
        from: &str,
        to: &str,
    ) -> StateTransition {
        let switch = match int_of(t, "switch_mode", 0) {
            SWITCH_SYNC => SwitchMode::Sync,
            SWITCH_AT_END => SwitchMode::AtEnd,
            _ => SwitchMode::Immediate,
        };
        let advance = match int_of(t, "advance_mode", 1) {
            ADVANCE_DISABLED => AdvanceMode::Disabled,
            ADVANCE_AUTO => AdvanceMode::Auto,
            _ => AdvanceMode::Enabled,
        };
        let mut condition = t
            .get("advance_condition")
            .and_then(GodotVariant::as_str)
            .filter(|c| !c.is_empty())
            .map(|c| {
                let mut p = path.clone();
                p.extend(["conditions".to_owned(), c.to_owned()]);
                let name = join(p.iter().map(String::as_str));
                let default = self.default_at(&p).and_then(|v| match v {
                    GodotVariant::Bool(b) => Some(*b),
                    _ => None,
                });
                self.graph
                    .parameters
                    .insert(name.clone(), Parameter::Bool(default.unwrap_or(false)));
                name
            });
        let expression = t
            .get("advance_expression")
            .and_then(GodotVariant::as_str)
            .filter(|e| !e.trim().is_empty())
            .and_then(|e| self.expression(e, machine, from, to, &mut condition));
        StateTransition {
            from: from.to_owned(),
            to: to.to_owned(),
            switch,
            advance,
            condition,
            expression,
            xfade: seconds(t, "xfade_time"),
            curve: self.curve(t, "xfade_curve", machine, true),
            reset: bool_of(t, "reset", true),
            priority: u32::try_from(int_of(t, "priority", 1)).unwrap_or(1),
            break_loop_at_end: bool_of(t, "break_loop_at_end", false),
            // Godot's AtEnd fires when the state ends (ADR-0282 point 6).
            trigger_time: (switch == SwitchMode::AtEnd).then_some(0.0),
        }
    }

    /// The expression in the grammar, or none with a stand-in condition the game drives.
    fn expression(
        &mut self,
        text: &str,
        machine: &str,
        from: &str,
        to: &str,
        condition: &mut Option<String>,
    ) -> Option<String> {
        let base = self.inputs.expression_base.as_ref();
        match map_expression(text, base, &mut self.graph.parameters) {
            ExpressionOutcome::Mapped {
                text: mapped,
                reads,
                guessed,
            } => {
                let mut message = format!(
                    "{machine}: {from} → {to} advances on {mapped:?}; Godot read {} from the base node, so the game sets those parameters",
                    reads.join(", ")
                );
                if !guessed.is_empty() {
                    message.push_str(&format!(
                        " (types guessed from use: {})",
                        guessed.join(", ")
                    ));
                }
                self.note(Severity::NeedsAgent, machine, "advance_expression", message);
                Some(mapped)
            }
            ExpressionOutcome::Unmapped(why) => {
                let stand_in = join([machine, "expression", from, to]);
                self.graph
                    .parameters
                    .insert(stand_in.clone(), Parameter::Bool(false));
                let both = match condition.take() {
                    Some(c) => format!("{stand_in} (and {c}, which no longer gates it)"),
                    None => stand_in.clone(),
                };
                self.note(Severity::NeedsAgent, machine, "unmapped:advance_expression", format!("{machine}: {from} → {to}: {why}; it advances on the bool parameter {both}, which the game sets"));
                *condition = Some(stand_in);
                None
            }
        }
    }

    // ---- what M13 left out ---------------------------------------------------------------------

    /// A node type the engine doesn't have: its main input plays in its place (none: nothing).
    fn unmapped(&mut self, res: &Res<'v>, type_name: &str, path: &Path) -> Option<String> {
        let name = join(path.iter().map(String::as_str));
        let main = match type_name {
            "AnimationNodeAdd3" | "AnimationNodeBlend3" => 1,
            _ => 0,
        };
        let stand_in = match type_name {
            "AnimationNodeBlendSpace1D" | "AnimationNodeBlendSpace2D" => {
                self.blend_point(res, path)
            }
            _ => self
                .ports
                .get(&name)
                .and_then(|p| p.iter().find(|p| p.index == main))
                .and_then(|p| p.plays.clone()),
        };
        // The stand-in is played by this node's consumer, not by this node.
        if let Some(s) = &stand_in {
            self.claimed.remove(s);
        }
        let what = match &stand_in {
            Some(s) => format!("{s} plays in its place"),
            None => "nothing plays in its place".to_owned(),
        };
        let backlog = match UNMAPPED_NODES.contains(&type_name) {
            true => "M13 left it to the backlog",
            false => "the engine has no such node",
        };
        self.note(
            Severity::NeedsAgent,
            &name,
            &format!("unmapped:{type_name}"),
            format!("{name} is a {type_name}; {backlog}, so {what}"),
        );
        stand_in
    }

    /// A blend space's first point stands in for it.
    fn blend_point(&mut self, res: &Res<'v>, path: &Path) -> Option<String> {
        let point = res.sub("blend_point_0/node")?;
        let mut here = path.clone();
        here.push("blend_point_0".to_owned());
        self.node(&point, &here)
    }

    // ---- parameters, curves and notes ----------------------------------------------------------

    /// A float parameter `<path>-<key>`, its default the tree's value or `default`.
    fn float_param(&mut self, path: &Path, key: &str, default: f32) -> String {
        let name = param_path_name(path, key);
        let value = self
            .default_of(path, key)
            .and_then(number)
            .map_or(default, |v| v as f32);
        let value = if value.is_finite() { value } else { default };
        self.graph
            .parameters
            .insert(name.clone(), Parameter::Float(value));
        name
    }

    /// The tree node's stored value for parameter `key` of the node at `path`.
    fn default_of(&self, path: &Path, key: &str) -> Option<&'v GodotVariant> {
        let mut p = path.clone();
        p.push(key.to_owned());
        self.default_at(&p)
    }

    fn default_at(&self, path: &Path) -> Option<&'v GodotVariant> {
        self.inputs
            .tree
            .get(&format!("parameters/{}", path.join("/")))
    }

    fn curve(&mut self, res: &Res<'v>, key: &str, name: &str, cross_fade: bool) -> FadeCurve {
        let curve = res.sub(key);
        match fade_curve(curve.as_ref()) {
            Ok(c) if cross_fade => mirrored(c),
            Ok(c) => c,
            Err(why) => {
                self.note(
                    Severity::Approximated,
                    name,
                    key,
                    format!("{name}'s {key}: {why}; linear is used"),
                );
                FadeCurve::Linear
            }
        }
    }

    fn note(&mut self, severity: Severity, node: &str, feature: &str, message: String) {
        self.out.note(
            severity,
            ReportCategory::Animation,
            &format!("tree_root/{node}"),
            feature,
            message,
        );
    }
}

/// The reference to the n-th clip of an `IxAnimGraph`.
pub(crate) fn animation_ref(index: usize) -> AssetRef {
    AssetRef::Builtin {
        kind: ANIMATION_REF_KIND.to_owned(),
        name: index.to_string(),
    }
}

fn param_path_name(path: &Path, key: &str) -> String {
    let mut p = path.clone();
    p.push(key.to_owned());
    parameter_name(&p.join("/"))
}

/// One `node_connections` entry: `to`'s input `port` plays `from`.
#[derive(Debug, Clone, PartialEq)]
struct Connection {
    to: String,
    port: usize,
    from: String,
}

/// `node_connections = [&"to", port, &"from", …]` (names as `StringName`s or strings): the
/// connections, and why each entry that can't be one was skipped. A second connection to the
/// same input is skipped too.
fn connections(res: &Res<'_>) -> (Vec<Connection>, Vec<String>) {
    let items = match res.get("node_connections") {
        None => return (Vec::new(), Vec::new()),
        Some(GodotVariant::Array(items)) => items,
        Some(other) => {
            let why = format!("node_connections is {}, not an array", other.type_name());
            return (Vec::new(), vec![why]);
        }
    };
    let mut found: Vec<Connection> = Vec::new();
    let mut problems = Vec::new();
    for (i, entry) in items.chunks(3).enumerate() {
        match connection(entry) {
            Ok(c) if found.iter().any(|f| f.to == c.to && f.port == c.port) => problems.push(
                format!("node_connections entry {i} connects {}'s input {} again; the first connection is kept", c.to, c.port),
            ),
            Ok(c) => found.push(c),
            Err(why) => problems.push(format!("node_connections entry {i} is skipped: {why}")),
        }
    }
    (found, problems)
}

/// One `[to, port, from]` triple.
fn connection(entry: &[GodotVariant]) -> Result<Connection, String> {
    let [to, port, from] = entry else {
        return Err(format!(
            "it has {} of its 3 values (to node, input index, from node)",
            entry.len()
        ));
    };
    let name = |v: &GodotVariant, what: &str| {
        v.as_str()
            .map(str::to_owned)
            .ok_or_else(|| format!("its {what} node is {}, not a name", v.type_name()))
    };
    let port = match port.as_int() {
        Some(p) => usize::try_from(p).map_err(|_| format!("its input index {p} is negative"))?,
        None => {
            return Err(format!(
                "its input index is {}, not an int",
                port.type_name()
            ));
        }
    };
    Ok(Connection {
        to: name(to, "to")?,
        port,
        from: name(from, "from")?,
    })
}

/// The machine's states (`states/<name>/node`), Start and End aside, in file order.
fn state_names(res: &Res<'_>) -> Vec<String> {
    let mut names = Vec::new();
    for p in res.properties {
        if let Some(state) = p
            .key
            .strip_prefix("states/")
            .and_then(|k| k.strip_suffix("/node"))
            && state != START
            && state != END
            && !names.iter().any(|n| n == state)
        {
            names.push(state.to_owned());
        }
    }
    names
}

/// `transitions = ["from", "to", SubResource(…), …]`.
fn machine_transitions<'v>(res: &Res<'v>) -> Vec<(String, String, Option<Res<'v>>)> {
    let Some(GodotVariant::Array(items)) = res.get("transitions") else {
        return Vec::new();
    };
    items
        .chunks(3)
        .filter_map(|c| match c {
            [from, to, t] => Some((
                from.as_str()?.to_owned(),
                to.as_str()?.to_owned(),
                res.follow_value(t),
            )),
            _ => None,
        })
        .collect()
}

/// A transition node's input count: `input_count`, else its highest `input_<i>/name` + 1.
fn transition_inputs(res: &Res<'_>) -> usize {
    if let Some(n) = res.get("input_count").and_then(GodotVariant::as_int) {
        return usize::try_from(n).unwrap_or(0);
    }
    res.properties
        .iter()
        .filter_map(|p| {
            p.key
                .strip_prefix("input_")?
                .split_once('/')?
                .0
                .parse::<usize>()
                .ok()
        })
        .map(|i| i + 1)
        .max()
        .unwrap_or(0)
}

/// The bones a filtered node drives (`filter_enabled` and `filters`, `Skeleton3D:<bone>` paths).
fn filter(res: &Res<'_>) -> Vec<String> {
    if res.get("filter_enabled") != Some(&GodotVariant::Bool(true)) {
        return Vec::new();
    }
    let items = match res.get("filters") {
        Some(GodotVariant::Array(items)) | Some(GodotVariant::TypedArray { items, .. }) => items,
        _ => return Vec::new(),
    };
    let mut bones: Vec<String> = items
        .iter()
        .filter_map(|i| match i {
            GodotVariant::NodePath(p) | GodotVariant::String(p) => {
                p.split_once(':').map(|(_, b)| b.to_owned())
            }
            _ => None,
        })
        .collect();
    bones.sort();
    bones.dedup();
    bones
}

fn bool_of(res: &Res<'_>, key: &str, default: bool) -> bool {
    match res.get(key) {
        Some(GodotVariant::Bool(b)) => *b,
        _ => default,
    }
}

fn int_of(res: &Res<'_>, key: &str, default: i64) -> i64 {
    res.get(key)
        .and_then(GodotVariant::as_int)
        .unwrap_or(default)
}

/// A non-negative finite duration (0 when absent or invalid).
fn seconds(res: &Res<'_>, key: &str) -> f32 {
    res.get(key)
        .and_then(number)
        .filter(|v| *v >= 0.0)
        .map_or(0.0, |v| v as f32)
}
