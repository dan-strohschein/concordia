//! The mechanical Blueprint skeleton (M5 5.12): each Blueprint graph transliterated to a
//! `.graph.ron` through `maps/unreal-k2.map.ron`. Mapped nodes become their graph nodes (pins
//! renamed, scaled inputs through `math.mul`); every other node becomes a `translate.placeholder`
//! carrying its original JSON, which fails checking until an agent replaces it. Structure only:
//! ids are name-based, so the same dump always gives the same text.

use std::collections::{BTreeMap, BTreeSet};

use concordia_graph::{
    ExecLink, Graph, GraphKind, Input, Literal, Node, PLACEHOLDER, Variable, named_id, new_graph,
};
use concordia_import_unreal::blueprint::{
    Graph as K2Graph, GraphKind as K2GraphKind, Node as K2Node, Pin, PinDirection, PinType,
};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::blueprint::{BlueprintDump, member_ref};
use crate::error::TranslateError;
use crate::maps::{Confidence, K2Entry, K2Map, MEMBER};

/// A source node the skeleton couldn't transliterate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Placeholder {
    /// The Blueprint graph (`EventGraph`).
    pub graph: String,
    /// The placeholder's graph node id.
    pub node: String,
    /// The K2 node id.
    pub source: String,
    /// Its map key (`K2Node_Timeline`).
    pub key: String,
    /// Why it has no graph node.
    pub reason: String,
}

/// A transliterated node the agent should review: an `Approximate` map entry, or a pin value
/// the graph node has no place for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct Review {
    /// The Blueprint graph.
    pub graph: String,
    /// The graph node id.
    pub node: String,
    /// The K2 node id.
    pub source: String,
    /// Its map key.
    pub key: String,
    /// What to check (the entry's coordinate note, else its semantics, else the pin's problem).
    pub note: String,
}

/// One Blueprint graph's skeleton.
#[derive(Debug, Clone, PartialEq)]
pub struct Skeleton {
    /// The Blueprint graph's name (`EventGraph`).
    pub name: String,
    /// The graph.
    pub graph: Graph,
    /// Nodes left to translate.
    pub placeholders: Vec<Placeholder>,
    /// Nodes to review.
    pub review: Vec<Review>,
}

/// One skeleton per graph of `dump` (event graphs are Event graphs; functions and macros are
/// Function graphs).
pub fn blueprint_skeletons(
    dump: &BlueprintDump,
    map: &K2Map,
) -> Result<Vec<Skeleton>, TranslateError> {
    dump.blueprint
        .graphs
        .iter()
        .map(|g| Skeletonizer::new(dump, map, g).run())
        .collect()
}

/// How one K2 node transliterates.
enum Plan<'m> {
    Mapped { entry: &'m K2Entry, op: String },
    Placeholder { key: String, reason: String },
}

struct Skeletonizer<'a> {
    dump: &'a BlueprintDump,
    graph: &'a K2Graph,
    plans: BTreeMap<&'a str, Plan<'a>>,
    out: Skeleton,
}

impl<'a> Skeletonizer<'a> {
    fn new(dump: &'a BlueprintDump, map: &'a K2Map, graph: &'a K2Graph) -> Self {
        let kind = match graph.kind {
            K2GraphKind::Ubergraph => GraphKind::Event,
            K2GraphKind::Function | K2GraphKind::Macro => GraphKind::Function,
        };
        let id = named_id(&format!("{}#{}", dump.blueprint.object_path, graph.name));
        let plans = graph
            .nodes
            .iter()
            .map(|n| (n.id.as_str(), plan(dump, map, n)))
            .collect();
        Self {
            dump,
            graph,
            plans,
            out: Skeleton {
                name: graph.name.clone(),
                graph: new_graph(kind, id),
                placeholders: Vec::new(),
                review: Vec::new(),
            },
        }
    }

    fn run(mut self) -> Result<Skeleton, TranslateError> {
        for n in &self.graph.nodes {
            let id = self.id(&n.id);
            let node = match &self.plans[n.id.as_str()] {
                Plan::Mapped { entry, op } => {
                    let (entry, op) = (*entry, op.clone());
                    self.mapped(n, entry, &op)
                }
                Plan::Placeholder { key, reason } => {
                    let (key, reason) = (key.clone(), reason.clone());
                    self.placeholder(n, key, reason)?
                }
            };
            self.out.graph.nodes.insert(id.clone(), node);
            let [x, y] = n.position;
            self.out.graph.layout.insert(id, (x as f32, y as f32));
            self.exec_links(n);
        }
        self.out.graph.variables = self.variables();
        self.out.graph.exec.sort();
        Ok(self.out)
    }

    /// A K2 node's graph id.
    fn id(&self, node: &str) -> String {
        named_id(&format!(
            "{}#{}/{}",
            self.dump.blueprint.object_path, self.graph.name, node
        ))
    }

    fn mapped(&mut self, n: &K2Node, entry: &K2Entry, op: &str) -> Node {
        let mut node = Node::new(op);
        for pin in n.pins.iter().filter(|p| is_data_input(p)) {
            let Some(to) = target_pin(entry, n, &pin.name) else {
                self.unlisted(n, entry, pin, op);
                continue;
            };
            let scale = entry.pins.get(&pin_key(n, &pin.name)).and_then(|p| p.scale);
            if let Some(input) = self.input(n, entry, pin, scale) {
                node.inputs.insert(to, input);
            }
        }
        if entry.confidence == Confidence::Approximate {
            let note = match entry.coordinate_note.is_empty() {
                true => entry.semantics.clone(),
                false => entry.coordinate_note.clone(),
            };
            self.review(n, entry, note);
        }
        node
    }

    /// An unlinked input with no graph pin: dropped when the entry ignores it or nothing is set
    /// on it, else listed for review (its value would otherwise vanish).
    fn unlisted(&mut self, n: &K2Node, entry: &K2Entry, pin: &Pin, op: &str) {
        debug_assert!(
            pin.links.is_empty(),
            "linked unmapped pins make placeholders"
        );
        let ignored = entry.ignore.contains(&pin_key(n, &pin.name));
        let value = pin.default.as_deref().map(str::trim).unwrap_or_default();
        if ignored || value.is_empty() {
            return;
        }
        let note = format!(
            "`{}` = `{value}` has no pin on `{op}` and was dropped: carry it over by hand if it \
             matters, or add it to the entry's `ignore`",
            pin.name
        );
        self.review(n, entry, note);
    }

    fn review(&mut self, n: &K2Node, entry: &K2Entry, note: String) {
        self.out.review.push(Review {
            graph: self.graph.name.clone(),
            node: self.id(&n.id),
            source: n.id.clone(),
            key: entry.source.clone(),
            note,
        });
    }

    fn placeholder(
        &mut self,
        n: &K2Node,
        key: String,
        reason: String,
    ) -> Result<Node, TranslateError> {
        let raw = self
            .dump
            .raw_node(&self.graph.name, &n.id)
            .ok_or_else(|| TranslateError::Scaffold(format!("{}: no JSON for the node", n.id)))?;
        let text =
            serde_json::to_string(raw).map_err(|e| TranslateError::Scaffold(e.to_string()))?;
        let mut node =
            Node::new(PLACEHOLDER).with_input(PAYLOAD, Input::Value(Literal::Text(text)));
        for pin in n.pins.iter().filter(|p| is_data_input(p)) {
            if let Some(input) = self.link(pin) {
                node.inputs.insert(placeholder_input(&pin.name), input);
            }
        }
        self.out.placeholders.push(Placeholder {
            graph: self.graph.name.clone(),
            node: self.id(&n.id),
            source: n.id.clone(),
            key,
            reason,
        });
        Ok(node)
    }

    /// A data input: its link (through a scale node), else its default as a literal.
    fn input(
        &mut self,
        n: &K2Node,
        entry: &K2Entry,
        pin: &Pin,
        scale: Option<f64>,
    ) -> Option<Input> {
        match (self.link(pin), scale) {
            (Some(link), Some(s)) => {
                let id = named_id(&format!("{}/scale/{}", self.id(&n.id), pin.name));
                let mul = Node::new("math.mul")
                    .with_input("a", link)
                    .with_input("b", Input::Value(Literal::Float(s)));
                self.out.graph.nodes.insert(id.clone(), mul);
                Some(Input::Link(id, "out".into()))
            }
            (Some(link), None) => Some(link),
            (None, _) => {
                let value = literal(&pin.pin_type, pin.default.as_deref()?)?;
                match (value, scale) {
                    // `+ 0.0` keeps a flipped zero `0.0`, not `-0.0`.
                    (Literal::Float(v), Some(s)) => Some(Input::Value(Literal::Float(v * s + 0.0))),
                    (Literal::Int(i), Some(s)) if s != 1.0 => {
                        let note = format!(
                            "integer `{}` = {i} has scale {s} in the map, which an integer \
                             can't take: set the input by hand",
                            pin.name
                        );
                        self.review(n, entry, note);
                        None
                    }
                    (value, _) => Some(Input::Value(value)),
                }
            }
        }
    }

    /// The pin's first link, as a link to the source's graph output.
    fn link(&self, pin: &Pin) -> Option<Input> {
        let l = pin.links.first()?;
        let src = self.graph.nodes.iter().find(|m| m.id == l.node)?;
        let out = match &self.plans[src.id.as_str()] {
            Plan::Mapped { entry, .. } => target_pin(entry, src, &l.pin)?,
            Plan::Placeholder { .. } => l.pin.clone(),
        };
        Some(Input::Link(self.id(&src.id), out))
    }

    /// Exec links from `n`'s exec outputs.
    fn exec_links(&mut self, n: &K2Node) {
        let outputs = n
            .pins
            .iter()
            .filter(|p| p.direction == PinDirection::Output && is_exec(p));
        for pin in outputs {
            for l in &pin.links {
                let Some(dst) = self.graph.nodes.iter().find(|m| m.id == l.node) else {
                    continue;
                };
                let (Some(from), Some(to)) =
                    (self.exec_pin(n, &pin.name), self.exec_pin(dst, &l.pin))
                else {
                    continue;
                };
                self.out
                    .graph
                    .exec
                    .push(ExecLink(self.id(&n.id), from, self.id(&dst.id), to));
            }
        }
    }

    fn exec_pin(&self, n: &K2Node, pin: &str) -> Option<String> {
        match &self.plans[n.id.as_str()] {
            Plan::Mapped { entry, .. } => target_pin(entry, n, pin),
            Plan::Placeholder { .. } => Some(pin.to_owned()),
        }
    }

    /// The Blueprint variables this graph reads or writes, typed for graphs.
    fn variables(&self) -> Vec<Variable> {
        let used: BTreeSet<&str> = self
            .graph
            .nodes
            .iter()
            .filter(|n| matches!(self.plans[n.id.as_str()], Plan::Mapped { .. }))
            .filter(|n| n.class.starts_with("K2Node_Variable"))
            .filter_map(|n| n.member.as_ref().map(|m| m.name.as_str()))
            .collect();
        self.dump
            .blueprint
            .variables
            .iter()
            .filter(|v| used.contains(v.name.as_str()))
            .filter_map(|v| {
                let ty = graph_type(&v.pin_type)?;
                Some(Variable {
                    name: v.name.clone(),
                    ty: ty.to_owned(),
                    default: v.default.as_deref().and_then(|d| literal(&v.pin_type, d)),
                })
            })
            .collect()
    }
}

/// How `n` transliterates under `map`.
fn plan<'m>(dump: &BlueprintDump, map: &'m K2Map, n: &K2Node) -> Plan<'m> {
    let key = map_key(dump, n);
    let Some(entry) = map.entry(&key) else {
        return Plan::Placeholder {
            reason: format!("no entry for `{key}` in unreal-k2.map.ron"),
            key,
        };
    };
    let Some(template) = entry.graph_node.as_deref() else {
        return Plan::Placeholder {
            reason: format!(
                "`{key}` has no graph node: translate.map {{\"k2\": \"{key}\"}} says how"
            ),
            key,
        };
    };
    if let Some(pin) = n
        .pins
        .iter()
        .find(|p| !p.links.is_empty() && target_pin(entry, n, &p.name).is_none())
    {
        return Plan::Placeholder {
            reason: format!("`{key}`'s linked pin `{}` has no mapping", pin.name),
            key,
        };
    }
    let member = n.member.as_ref().map_or("", |m| m.name.as_str());
    Plan::Mapped {
        entry,
        op: template.replace(MEMBER, member),
    }
}

/// The map key: variable nodes by class (`:component` when the variable is a component),
/// other nodes by member reference.
fn map_key(dump: &BlueprintDump, n: &K2Node) -> String {
    if n.class == "K2Node_VariableGet" || n.class == "K2Node_VariableSet" {
        let component = n
            .member
            .as_ref()
            .is_some_and(|m| m.parent == "self" && dump.is_component(&m.name));
        return match component {
            true => format!("{}:component", n.class),
            false => n.class.clone(),
        };
    }
    member_ref(n)
}

/// `pin` as the entry's pin key (`{member}` for the variable's own pin).
fn pin_key(n: &K2Node, pin: &str) -> String {
    match &n.member {
        Some(m) if m.name == pin && n.class.starts_with("K2Node_Variable") => MEMBER.to_owned(),
        _ => pin.to_owned(),
    }
}

/// The graph pin `pin` maps to.
fn target_pin(entry: &K2Entry, n: &K2Node, pin: &str) -> Option<String> {
    entry.pins.get(&pin_key(n, pin)).map(|p| p.to.clone())
}

fn is_exec(p: &Pin) -> bool {
    p.pin_type.category == "exec"
}

fn is_data_input(p: &Pin) -> bool {
    p.direction == PinDirection::Input && !is_exec(p)
}

/// A pin type's graph type name (scalars and bools; vectors as `Vec3`).
fn graph_type(t: &PinType) -> Option<&'static str> {
    if t.container != "none" {
        return None;
    }
    match t.category.as_str() {
        "real" | "float" | "double" => Some("f32"),
        "bool" => Some("bool"),
        "int" | "byte" => Some("i32"),
        "int64" => Some("i64"),
        "struct" if t.object.as_deref().is_some_and(|o| o.ends_with(".Vector")) => Some("Vec3"),
        _ => None,
    }
}

/// The placeholder's input holding the source node's JSON.
const PAYLOAD: &str = "source";

/// The placeholder input for K2 pin `pin`: its own name, with `k2.` in front of names that
/// would take the payload's (`source`) or another escaped pin's.
fn placeholder_input(pin: &str) -> String {
    match pin == PAYLOAD || pin.starts_with("k2.") {
        true => format!("k2.{pin}"),
        false => pin.to_owned(),
    }
}

/// Unreal's default text as a literal of the pin's graph type.
fn literal(t: &PinType, text: &str) -> Option<Literal> {
    let text = text.trim();
    match graph_type(t)? {
        "f32" => text
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(Literal::Float),
        "bool" => match text {
            "true" => Some(Literal::Bool(true)),
            "false" => Some(Literal::Bool(false)),
            _ => None,
        },
        "i32" | "i64" => text.parse::<i64>().ok().map(Literal::Int),
        _ => None,
    }
}
