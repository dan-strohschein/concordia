//! Structured animgraph edits (M20 20.10, ADR-0422): what `animgraph.apply` takes. An edit that
//! can't apply (a missing or taken name, a loop) is refused; one that leaves the graph invalid
//! applies, and the graph's diagnostics say what to fix next (graphs are built in steps).

use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::anim_graph::{
    AnimGraph, AnimNode, Parameter, StateTransition, TransitionInput, check_name, state_key,
};
use crate::anim_graph_expr::{parameter_names, rename_parameter};

/// One edit of an animation graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub enum AnimGraphEdit {
    /// Adds a node.
    AddNode {
        /// Its name (letters, digits, `_` and `-`).
        name: String,
        /// The node.
        node: AnimNode,
        /// Where the editor draws it.
        #[serde(default)]
        at: Option<(f32, f32)>,
    },
    /// Removes a node, unplugging it everywhere it was played (and as the root).
    RemoveNode {
        /// The node.
        name: String,
    },
    /// Renames a node, rewriting every reference to it.
    RenameNode {
        /// The node.
        name: String,
        /// Its new name.
        to: String,
    },
    /// Replaces a node's settings (its kind may change).
    SetNode {
        /// The node.
        name: String,
        /// Its new settings.
        node: AnimNode,
    },
    /// Plugs `child` into one of `node`'s pins, or unplugs the pin (`child` absent). Pins: `a`,
    /// `b` (Blend2); `base`, `shot` (OneShot); `input` (TimeScale, TimeSeek); `inputs/<i>`
    /// (BlendN, Transition: `i` = the count appends, and unplugging removes the input);
    /// `states/<state>` (StateMachine).
    Connect {
        /// The node playing `child`.
        node: String,
        /// The pin.
        pin: String,
        /// The node played (absent: unplug).
        #[serde(default)]
        child: Option<String>,
    },
    /// Makes a node the graph's output.
    SetRoot {
        /// The node.
        name: String,
    },
    /// Adds a parameter.
    AddParameter {
        /// Its name.
        name: String,
        /// Its type and default.
        value: Parameter,
    },
    /// Sets a parameter's type and default.
    SetParameter {
        /// The parameter.
        name: String,
        /// Its type and default.
        value: Parameter,
    },
    /// Renames a parameter, rewriting every node, condition and expression that reads it.
    RenameParameter {
        /// The parameter.
        name: String,
        /// Its new name.
        to: String,
    },
    /// Removes a parameter nothing reads.
    RemoveParameter {
        /// The parameter.
        name: String,
    },
    /// Adds a state to a state machine (the first state becomes its start).
    AddState {
        /// The state machine node.
        machine: String,
        /// The state's name.
        state: String,
        /// The node it plays (absent: none yet).
        #[serde(default)]
        node: Option<String>,
        /// Where the editor draws it.
        #[serde(default)]
        at: Option<(f32, f32)>,
    },
    /// Removes a state and its transitions (the start only when it is the last state).
    RemoveState {
        /// The state machine node.
        machine: String,
        /// The state.
        state: String,
    },
    /// Renames a state, rewriting the start and its transitions.
    RenameState {
        /// The state machine node.
        machine: String,
        /// The state.
        state: String,
        /// Its new name.
        to: String,
    },
    /// Sets the state played first.
    SetStart {
        /// The state machine node.
        machine: String,
        /// The state.
        state: String,
    },
    /// Appends a transition.
    AddTransition {
        /// The state machine node.
        machine: String,
        /// The transition.
        transition: StateTransition,
    },
    /// Replaces a transition.
    SetTransition {
        /// The state machine node.
        machine: String,
        /// Its index.
        index: u32,
        /// The transition.
        transition: StateTransition,
    },
    /// Removes a transition.
    RemoveTransition {
        /// The state machine node.
        machine: String,
        /// Its index.
        index: u32,
    },
    /// Moves a transition to another place in the list (its order among equal priorities).
    MoveTransition {
        /// The state machine node.
        machine: String,
        /// Its index.
        index: u32,
        /// Its new index.
        to: u32,
    },
    /// Places a node, or a state of a state machine, in the editor (cosmetic).
    SetPosition {
        /// The node (the state machine, for a state).
        node: String,
        /// The state.
        #[serde(default)]
        state: Option<String>,
        /// The position.
        at: (f32, f32),
    },
}

/// Why an edit was refused: a pointer inside the edit, and what is wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphEditError {
    /// JSON Pointer relative to the edit (`""`: the edit itself).
    pub pointer: String,
    /// What is wrong.
    pub message: String,
}

impl GraphEditError {
    /// An error at `pointer`.
    pub fn at(pointer: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            pointer: pointer.into(),
            message: message.into(),
        }
    }
}

type Edited = Result<(), GraphEditError>;

/// Applies `edits` in order, all or nothing: on a refusal the graph is unchanged and the error
/// names the edit's index.
pub fn apply_graph_edits(
    graph: &mut AnimGraph,
    edits: &[AnimGraphEdit],
) -> Result<(), (usize, GraphEditError)> {
    let mut next = graph.clone();
    for (i, edit) in edits.iter().enumerate() {
        edit.apply(&mut next).map_err(|e| (i, e))?;
    }
    *graph = next;
    Ok(())
}

impl AnimGraphEdit {
    /// Applies this edit (on a refusal, `graph` may be part-changed: see [`apply_graph_edits`]).
    pub fn apply(&self, graph: &mut AnimGraph) -> Edited {
        match self {
            Self::AddNode { name, node, at } => add_node(graph, name, node, *at),
            Self::RemoveNode { name } => remove_node(graph, name),
            Self::RenameNode { name, to } => rename_node(graph, name, to),
            Self::SetNode { name, node } => {
                *node_mut(graph, name, "/name")? = node.clone();
                Ok(())
            }
            Self::Connect { node, pin, child } => connect(graph, node, pin, child.as_deref()),
            Self::SetRoot { name } => {
                existing(graph, name, "/name")?;
                graph.root.clone_from(name);
                Ok(())
            }
            Self::AddParameter { name, value } => add_parameter(graph, name, *value),
            Self::SetParameter { name, value } => {
                let slot = graph
                    .parameters
                    .get_mut(name)
                    .ok_or_else(|| no_parameter(name))?;
                *slot = check_value(*value)?;
                Ok(())
            }
            Self::RenameParameter { name, to } => rename_parameter_everywhere(graph, name, to),
            Self::RemoveParameter { name } => remove_parameter(graph, name),
            Self::SetPosition { node, state, at } => {
                set_position(graph, node, state.as_deref(), *at)
            }
            machine_edit => machine_edit.apply_to_machine(graph),
        }
    }

    /// The state machine edits.
    fn apply_to_machine(&self, graph: &mut AnimGraph) -> Edited {
        match self {
            Self::AddState {
                machine,
                state,
                node,
                at,
            } => add_state(graph, machine, state, node.as_deref(), *at),
            Self::RemoveState { machine, state } => remove_state(graph, machine, state),
            Self::RenameState { machine, state, to } => rename_state(graph, machine, state, to),
            Self::SetStart { machine, state } => {
                let m = machine_mut(graph, machine)?;
                known_state(m.states, state, "/state")?;
                m.start.clone_from(state);
                Ok(())
            }
            Self::AddTransition {
                machine,
                transition,
            } => {
                let m = machine_mut(graph, machine)?;
                check_ends(m.states, transition)?;
                m.transitions.push(transition.clone());
                Ok(())
            }
            Self::SetTransition {
                machine,
                index,
                transition,
            } => {
                let m = machine_mut(graph, machine)?;
                let i = transition_at(m.transitions, *index, "/index")?;
                check_ends(m.states, transition)?;
                m.transitions[i] = transition.clone();
                Ok(())
            }
            Self::RemoveTransition { machine, index } => {
                let m = machine_mut(graph, machine)?;
                let i = transition_at(m.transitions, *index, "/index")?;
                m.transitions.remove(i);
                Ok(())
            }
            Self::MoveTransition { machine, index, to } => {
                let m = machine_mut(graph, machine)?;
                let i = transition_at(m.transitions, *index, "/index")?;
                let to = transition_at(m.transitions, *to, "/to")?;
                let moved = m.transitions.remove(i);
                m.transitions.insert(to, moved);
                Ok(())
            }
            _ => unreachable!("apply handles every other edit"),
        }
    }
}

// --- Nodes -------------------------------------------------------------------------------------

fn add_node(graph: &mut AnimGraph, name: &str, node: &AnimNode, at: Option<(f32, f32)>) -> Edited {
    free_name(graph.nodes.contains_key(name), name, "/name", "node")?;
    if let Some(at) = at {
        graph.layout.insert(name.to_owned(), finite(at)?);
    }
    graph.nodes.insert(name.to_owned(), node.clone());
    Ok(())
}

fn remove_node(graph: &mut AnimGraph, name: &str) -> Edited {
    existing(graph, name, "/name")?;
    graph.nodes.remove(name);
    for node in graph.nodes.values_mut() {
        unplug_everywhere(node, name);
    }
    if graph.root == name {
        graph.root.clear();
    }
    let prefix = state_key(name, "");
    graph
        .layout
        .retain(|k, _| k != name && !k.starts_with(&prefix));
    Ok(())
}

fn rename_node(graph: &mut AnimGraph, name: &str, to: &str) -> Edited {
    existing(graph, name, "/name")?;
    if name == to {
        return Ok(());
    }
    free_name(graph.nodes.contains_key(to), to, "/to", "node")?;
    let node = graph.nodes.remove(name).expect("checked above");
    graph.nodes.insert(to.to_owned(), node);
    for node in graph.nodes.values_mut() {
        for child in child_refs_mut(node) {
            if child == name {
                *child = to.to_owned();
            }
        }
    }
    if graph.root == name {
        graph.root = to.to_owned();
    }
    let prefix = state_key(name, "");
    let moved: Vec<String> = graph
        .layout
        .keys()
        .filter(|k| *k == name || k.starts_with(&prefix))
        .cloned()
        .collect();
    for key in moved {
        let at = graph.layout.remove(&key).expect("listed above");
        let rest = &key[name.len()..];
        graph.layout.insert(format!("{to}{rest}"), at);
    }
    Ok(())
}

fn connect(graph: &mut AnimGraph, node: &str, pin: &str, child: Option<&str>) -> Edited {
    existing(graph, node, "/node")?;
    let bad_pin = |reason| GraphEditError::at("/pin", reason);
    plug(&mut graph.nodes[node].clone(), pin, child).map_err(bad_pin)?;
    if let Some(child) = child {
        check_plug(graph, node, pin, child)?;
    }
    let target = graph.nodes.get_mut(node).expect("checked above");
    plug(target, pin, child).map_err(bad_pin)
}

/// `child` may be played by `node` at `pin`: it exists, isn't played elsewhere, makes no loop.
fn check_plug(graph: &AnimGraph, node: &str, pin: &str, child: &str) -> Edited {
    existing(graph, child, "/child")?;
    if child == node || graph_plays(graph, child, node) {
        return Err(GraphEditError::at(
            "/child",
            format!("{child:?} plays {node:?} already, so playing it from {node:?} makes a loop"),
        ));
    }
    let current = pin_child(&graph.nodes[node], pin);
    if current.as_deref() == Some(child) {
        return Ok(());
    }
    if let Some(parent) = graph
        .nodes
        .iter()
        .find(|(_, n)| n.children().contains(&child))
        .map(|(name, _)| name)
    {
        return Err(GraphEditError::at(
            "/child",
            format!("{child:?} is already played by {parent:?}; unplug it there first"),
        ));
    }
    Ok(())
}

/// Whether `from` plays `to`, directly or through other nodes.
fn graph_plays(graph: &AnimGraph, from: &str, to: &str) -> bool {
    let mut stack = vec![from];
    let mut seen = std::collections::BTreeSet::new();
    while let Some(name) = stack.pop() {
        if !seen.insert(name) {
            continue;
        }
        let Some(node) = graph.nodes.get(name) else {
            continue;
        };
        for child in node.children() {
            if child == to {
                return true;
            }
            stack.push(child);
        }
    }
    false
}

/// What `pin` of `node` plays now (`None`: an unknown or empty pin).
fn pin_child(node: &AnimNode, pin: &str) -> Option<String> {
    let mut probe = node.clone();
    single_pin(&mut probe, pin)
        .map(|s| s.clone())
        .or_else(|| list_pin(node, pin))
        .filter(|s| !s.is_empty())
}

fn list_pin(node: &AnimNode, pin: &str) -> Option<String> {
    let rest = pin.strip_prefix("inputs/")?;
    let i: usize = rest.parse().ok()?;
    match node {
        AnimNode::BlendN { inputs, .. } => inputs.get(i).cloned(),
        AnimNode::Transition { inputs, .. } => inputs.get(i).map(|t| t.node.clone()),
        _ => None,
    }
}

/// The name a single-node pin holds (a, b, base, shot, input, states/<state>).
fn single_pin<'a>(node: &'a mut AnimNode, pin: &str) -> Option<&'a mut String> {
    match (node, pin) {
        (AnimNode::Blend2 { a, .. }, "a") => Some(a),
        (AnimNode::Blend2 { b, .. }, "b") => Some(b),
        (AnimNode::OneShot { base, .. }, "base") => Some(base),
        (AnimNode::OneShot { shot, .. }, "shot") => Some(shot),
        (AnimNode::TimeScale { input, .. } | AnimNode::TimeSeek { input, .. }, "input") => {
            Some(input)
        }
        (AnimNode::StateMachine { states, .. }, pin) => {
            states.get_mut(pin.strip_prefix("states/")?)
        }
        _ => None,
    }
}

/// Plugs or unplugs `pin` (the error is the reason the pin isn't one of the node's).
fn plug(node: &mut AnimNode, pin: &str, child: Option<&str>) -> Result<(), String> {
    let kind = kind_name(node);
    let pins = pin_names(node);
    if let Some(slot) = single_pin(node, pin) {
        *slot = child.unwrap_or_default().to_owned();
        return Ok(());
    }
    let index = pin
        .strip_prefix("inputs/")
        .and_then(|i| i.parse::<usize>().ok());
    match (node, index) {
        (AnimNode::BlendN { inputs, weights }, Some(i)) if i <= inputs.len() => {
            plug_list(inputs, i, child, |c: &str| c.to_owned());
            if child.is_none() && i < weights.len() {
                weights.remove(i);
            } else if child.is_some() && i == weights.len() {
                weights.push(String::new());
            }
            Ok(())
        }
        (AnimNode::Transition { inputs, .. }, Some(i)) if i <= inputs.len() => {
            match (child, inputs.get_mut(i)) {
                // Re-plugging an input keeps its settings.
                (Some(c), Some(input)) => c.clone_into(&mut input.node),
                _ => plug_list(inputs, i, child, |c| TransitionInput {
                    node: c.to_owned(),
                    reset: true,
                    break_loop_at_end: true,
                    auto_advance: false,
                }),
            }
            Ok(())
        }
        _ => Err(format!("{kind} has no pin {pin:?}; its pins: {pins}")),
    }
}

/// Plugs `child` at `i` (`i` = the count appends) or removes entry `i`.
fn plug_list<T>(list: &mut Vec<T>, i: usize, child: Option<&str>, make: impl Fn(&str) -> T) {
    match child {
        Some(c) if i == list.len() => list.push(make(c)),
        Some(c) => list[i] = make(c),
        None if i < list.len() => {
            list.remove(i);
        }
        None => {}
    }
}

/// A node kind's pins, for messages.
fn pin_names(node: &AnimNode) -> String {
    match node {
        AnimNode::Clip { .. } => "none".to_owned(),
        AnimNode::Blend2 { .. } => "a, b".to_owned(),
        AnimNode::OneShot { .. } => "base, shot".to_owned(),
        AnimNode::TimeScale { .. } | AnimNode::TimeSeek { .. } => "input".to_owned(),
        AnimNode::BlendN { inputs, .. } => format!("inputs/0..=inputs/{}", inputs.len()),
        AnimNode::Transition { inputs, .. } => format!("inputs/0..=inputs/{}", inputs.len()),
        AnimNode::StateMachine { states, .. } => states
            .keys()
            .map(|s| format!("states/{s}"))
            .collect::<Vec<_>>()
            .join(", "),
    }
}

fn kind_name(node: &AnimNode) -> &'static str {
    match node {
        AnimNode::Clip { .. } => "Clip",
        AnimNode::Blend2 { .. } => "Blend2",
        AnimNode::BlendN { .. } => "BlendN",
        AnimNode::OneShot { .. } => "OneShot",
        AnimNode::TimeScale { .. } => "TimeScale",
        AnimNode::TimeSeek { .. } => "TimeSeek",
        AnimNode::Transition { .. } => "Transition",
        AnimNode::StateMachine { .. } => "StateMachine",
    }
}

/// Every name a node plays, to rewrite in place.
fn child_refs_mut(node: &mut AnimNode) -> Vec<&mut String> {
    match node {
        AnimNode::Clip { .. } => Vec::new(),
        AnimNode::Blend2 { a, b, .. } => vec![a, b],
        AnimNode::BlendN { inputs, .. } => inputs.iter_mut().collect(),
        AnimNode::OneShot { base, shot, .. } => vec![base, shot],
        AnimNode::TimeScale { input, .. } | AnimNode::TimeSeek { input, .. } => vec![input],
        AnimNode::Transition { inputs, .. } => inputs.iter_mut().map(|i| &mut i.node).collect(),
        AnimNode::StateMachine { states, .. } => states.values_mut().collect(),
    }
}

/// Unplugs `name` from every pin of `node`: list inputs are removed, other pins emptied.
fn unplug_everywhere(node: &mut AnimNode, name: &str) {
    match node {
        AnimNode::BlendN { inputs, weights } => {
            while let Some(i) = inputs.iter().position(|n| n == name) {
                inputs.remove(i);
                if i < weights.len() {
                    weights.remove(i);
                }
            }
        }
        AnimNode::Transition { inputs, .. } => inputs.retain(|i| i.node != name),
        other => {
            for child in child_refs_mut(other) {
                if child == name {
                    child.clear();
                }
            }
        }
    }
}

// --- Parameters --------------------------------------------------------------------------------

fn add_parameter(graph: &mut AnimGraph, name: &str, value: Parameter) -> Edited {
    free_name(
        graph.parameters.contains_key(name),
        name,
        "/name",
        "parameter",
    )?;
    graph
        .parameters
        .insert(name.to_owned(), check_value(value)?);
    Ok(())
}

fn check_value(value: Parameter) -> Result<Parameter, GraphEditError> {
    match value {
        Parameter::Float(v) if !v.is_finite() => Err(GraphEditError::at(
            "/value",
            format!("default {v} is not finite"),
        )),
        ok => Ok(ok),
    }
}

fn rename_parameter_everywhere(graph: &mut AnimGraph, name: &str, to: &str) -> Edited {
    if !graph.parameters.contains_key(name) {
        return Err(no_parameter(name));
    }
    if name == to {
        return Ok(());
    }
    free_name(graph.parameters.contains_key(to), to, "/to", "parameter")?;
    let value = graph.parameters.remove(name).expect("checked above");
    graph.parameters.insert(to.to_owned(), value);
    for node in graph.nodes.values_mut() {
        for p in parameter_refs_mut(node) {
            if p == name {
                *p = to.to_owned();
            }
        }
        for text in expressions_mut(node) {
            // An expression that doesn't tokenize can't read the parameter by name.
            if let Ok(renamed) = rename_parameter(text, name, to) {
                *text = renamed;
            }
        }
    }
    Ok(())
}

fn remove_parameter(graph: &mut AnimGraph, name: &str) -> Edited {
    if !graph.parameters.contains_key(name) {
        return Err(no_parameter(name));
    }
    let mut nodes = graph.nodes.clone();
    for (node_name, node) in &mut nodes {
        let reads = parameter_refs_mut(node).iter().any(|p| *p == name)
            || expressions_mut(node)
                .iter()
                .any(|t| parameter_names(t).iter().any(|n| n == name));
        if reads {
            return Err(GraphEditError::at(
                "/name",
                format!("parameter {name:?} is read by node {node_name:?}; change it first"),
            ));
        }
    }
    graph.parameters.remove(name);
    Ok(())
}

/// Every parameter name a node reads (not expressions), to rewrite in place.
fn parameter_refs_mut(node: &mut AnimNode) -> Vec<&mut String> {
    match node {
        AnimNode::Clip { .. } => Vec::new(),
        AnimNode::Blend2 { amount, .. } => vec![amount],
        AnimNode::BlendN { weights, .. } => weights.iter_mut().collect(),
        AnimNode::OneShot {
            request,
            abort,
            fade_out_request,
            ..
        } => {
            let mut out = vec![request];
            out.extend(abort.as_mut());
            out.extend(fade_out_request.as_mut());
            out
        }
        AnimNode::TimeScale { scale, .. } => vec![scale],
        AnimNode::TimeSeek { seek_request, .. } => vec![seek_request],
        AnimNode::Transition {
            select, request, ..
        } => {
            let mut out = vec![select];
            out.extend(request.as_mut());
            out
        }
        AnimNode::StateMachine { transitions, .. } => transitions
            .iter_mut()
            .filter_map(|t| t.condition.as_mut())
            .collect(),
    }
}

/// A state machine's advance expressions.
fn expressions_mut(node: &mut AnimNode) -> Vec<&mut String> {
    match node {
        AnimNode::StateMachine { transitions, .. } => transitions
            .iter_mut()
            .filter_map(|t| t.expression.as_mut())
            .collect(),
        _ => Vec::new(),
    }
}

// --- State machines ----------------------------------------------------------------------------

/// A state machine's parts, borrowed for an edit.
struct Machine<'a> {
    states: &'a mut std::collections::BTreeMap<String, String>,
    start: &'a mut String,
    transitions: &'a mut Vec<StateTransition>,
}

fn machine_mut<'a>(graph: &'a mut AnimGraph, machine: &str) -> Result<Machine<'a>, GraphEditError> {
    match node_mut(graph, machine, "/machine")? {
        AnimNode::StateMachine {
            states,
            start,
            transitions,
            ..
        } => Ok(Machine {
            states,
            start,
            transitions,
        }),
        other => Err(GraphEditError::at(
            "/machine",
            format!("{machine:?} is a {}, not a StateMachine", kind_name(other)),
        )),
    }
}

fn add_state(
    graph: &mut AnimGraph,
    machine: &str,
    state: &str,
    node: Option<&str>,
    at: Option<(f32, f32)>,
) -> Edited {
    existing(graph, machine, "/machine")?;
    if let Some(node) = node {
        existing(graph, node, "/node")?;
        check_plug(graph, machine, "", node).map_err(|e| GraphEditError::at("/node", e.message))?;
    }
    let at = at.map(finite).transpose()?;
    let m = machine_mut(graph, machine)?;
    free_name(m.states.contains_key(state), state, "/state", "state")?;
    m.states
        .insert(state.to_owned(), node.unwrap_or_default().to_owned());
    if !m.states.contains_key(m.start.as_str()) {
        *m.start = state.to_owned();
    }
    if let Some(at) = at {
        graph.layout.insert(state_key(machine, state), at);
    }
    Ok(())
}

fn remove_state(graph: &mut AnimGraph, machine: &str, state: &str) -> Edited {
    let m = machine_mut(graph, machine)?;
    known_state(m.states, state, "/state")?;
    if m.start == state && m.states.len() > 1 {
        return Err(GraphEditError::at(
            "/state",
            format!("{state:?} is the start state; SetStart another state first"),
        ));
    }
    m.states.remove(state);
    if m.start == state {
        m.start.clear();
    }
    m.transitions.retain(|t| t.from != state && t.to != state);
    graph.layout.remove(&state_key(machine, state));
    Ok(())
}

fn rename_state(graph: &mut AnimGraph, machine: &str, state: &str, to: &str) -> Edited {
    let m = machine_mut(graph, machine)?;
    known_state(m.states, state, "/state")?;
    if state == to {
        return Ok(());
    }
    free_name(m.states.contains_key(to), to, "/to", "state")?;
    let node = m.states.remove(state).expect("checked above");
    m.states.insert(to.to_owned(), node);
    if m.start == state {
        *m.start = to.to_owned();
    }
    for t in m.transitions.iter_mut() {
        for end in [&mut t.from, &mut t.to] {
            if end == state {
                *end = to.to_owned();
            }
        }
    }
    if let Some(at) = graph.layout.remove(&state_key(machine, state)) {
        graph.layout.insert(state_key(machine, to), at);
    }
    Ok(())
}

fn known_state(
    states: &std::collections::BTreeMap<String, String>,
    state: &str,
    pointer: &str,
) -> Edited {
    if states.contains_key(state) {
        return Ok(());
    }
    let known = states.keys().cloned().collect::<Vec<_>>().join(", ");
    Err(GraphEditError::at(
        pointer,
        format!("no state {state:?}; states: {known}"),
    ))
}

/// A transition's ends are two different states of the machine.
fn check_ends(states: &std::collections::BTreeMap<String, String>, t: &StateTransition) -> Edited {
    known_state(states, &t.from, "/transition/from")?;
    known_state(states, &t.to, "/transition/to")?;
    if t.from == t.to {
        return Err(GraphEditError::at(
            "/transition/to",
            format!(
                "a transition goes from {:?} to another state, not itself",
                t.from
            ),
        ));
    }
    Ok(())
}

/// Transition `index` as a list position, if the machine has it.
fn transition_at(
    transitions: &[StateTransition],
    index: u32,
    pointer: &str,
) -> Result<usize, GraphEditError> {
    match usize::try_from(index) {
        Ok(i) if i < transitions.len() => Ok(i),
        _ => Err(GraphEditError::at(
            pointer,
            format!(
                "no transition {index}; the machine has {}",
                transitions.len()
            ),
        )),
    }
}

// --- Layout and lookups ------------------------------------------------------------------------

fn set_position(graph: &mut AnimGraph, node: &str, state: Option<&str>, at: (f32, f32)) -> Edited {
    let at = finite(at)?;
    let key = match state {
        Some(state) => {
            let m = machine_mut(graph, node).map_err(|e| GraphEditError::at("/node", e.message))?;
            known_state(m.states, state, "/state")?;
            state_key(node, state)
        }
        None => {
            existing(graph, node, "/node")?;
            node.to_owned()
        }
    };
    graph.layout.insert(key, at);
    Ok(())
}

fn finite(at: (f32, f32)) -> Result<(f32, f32), GraphEditError> {
    if at.0.is_finite() && at.1.is_finite() {
        Ok(at)
    } else {
        Err(GraphEditError::at(
            "/at",
            format!("position ({}, {}) must be finite", at.0, at.1),
        ))
    }
}

fn existing(graph: &AnimGraph, name: &str, pointer: &str) -> Edited {
    if graph.nodes.contains_key(name) {
        return Ok(());
    }
    let known = graph.nodes.keys().cloned().collect::<Vec<_>>().join(", ");
    Err(GraphEditError::at(
        pointer,
        format!("no node {name:?}; nodes: {known}"),
    ))
}

fn node_mut<'a>(
    graph: &'a mut AnimGraph,
    name: &str,
    pointer: &str,
) -> Result<&'a mut AnimNode, GraphEditError> {
    existing(graph, name, pointer)?;
    Ok(graph.nodes.get_mut(name).expect("checked above"))
}

/// `name` is a valid name nothing of its `what` holds yet.
fn free_name(taken: bool, name: &str, pointer: &str, what: &str) -> Edited {
    check_name(name).map_err(|reason| GraphEditError::at(pointer, reason))?;
    if taken {
        return Err(GraphEditError::at(
            pointer,
            format!("a {what} named {name:?} already exists"),
        ));
    }
    Ok(())
}

fn no_parameter(name: &str) -> GraphEditError {
    GraphEditError::at("/name", format!("no parameter {name:?}"))
}
