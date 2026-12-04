//! The Blueprint model (M5 5.12): what an agent needs to translate a Blueprint, from 5.11's parse
//! of the bundle's dump (`concordia_import_unreal::Blueprint`): events, functions, variables, the
//! component tree, timelines, and every node keyed by its member reference.

use std::collections::BTreeMap;

use concordia_import_unreal::Blueprint;
use concordia_import_unreal::blueprint::{GraphKind, Node, Timeline, Variable};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::error::TranslateError;

/// The model's format version.
pub const BLUEPRINT_MODEL_VERSION: u32 = 1;

/// A parsed dump with each node's original JSON (placeholders carry it).
#[derive(Debug, Clone, PartialEq)]
pub struct BlueprintDump {
    /// The Blueprint's short name (`BP_Door`).
    pub name: String,
    /// 5.11's validated parse.
    pub blueprint: Blueprint,
    raw: serde_json::Value,
}

impl BlueprintDump {
    /// Parses and validates a `blueprints/*.json` dump; `name` is its short name.
    pub fn from_json(name: &str, text: &str) -> Result<Self, TranslateError> {
        if name.trim().is_empty() {
            return Err(TranslateError::Blueprint(
                "the Blueprint needs a name".into(),
            ));
        }
        let blueprint =
            Blueprint::from_json(text).map_err(|e| TranslateError::Blueprint(e.to_string()))?;
        let raw =
            serde_json::from_str(text).map_err(|e| TranslateError::Blueprint(e.to_string()))?;
        Ok(Self {
            name: name.to_owned(),
            blueprint,
            raw,
        })
    }

    /// The original JSON of node `node` in graph `graph`.
    pub fn raw_node(&self, graph: &str, node: &str) -> Option<&serde_json::Value> {
        self.raw
            .get("graphs")?
            .as_array()?
            .iter()
            .find(|g| g.get("name").and_then(|n| n.as_str()) == Some(graph))?
            .get("nodes")?
            .as_array()?
            .iter()
            .find(|n| n.get("id").and_then(|i| i.as_str()) == Some(node))
    }

    /// Whether `name` is one of the Blueprint's components.
    pub fn is_component(&self, name: &str) -> bool {
        self.blueprint.components.iter().any(|c| c.name == name)
    }
}

/// `/Script/Engine.KismetMathLibrary` → `KismetMathLibrary`.
pub fn short_class(path: &str) -> &str {
    path.rsplit(['.', '/']).next().unwrap_or(path)
}

/// A node's member reference: `Class::Member` (`self::Member` for the Blueprint's own), or its
/// class when it refers to no member (`K2Node_Timeline`).
pub fn member_ref(node: &Node) -> String {
    match &node.member {
        Some(m) => format!("{}::{}", short_class(&m.parent), m.name),
        None => node.class.clone(),
    }
}

/// A component of the construction script.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ComponentSummary {
    /// Its variable name.
    pub name: String,
    /// Its class (short).
    pub class: String,
    /// The component it is attached to.
    pub parent: Option<String>,
}

/// A member variable.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct VariableSummary {
    /// Its name.
    pub name: String,
    /// Its pin category and sub-category (`real/double`, `bool`).
    pub ty: String,
    /// Its default, as Unreal's text.
    pub default: Option<String>,
    /// e.g. `instance_editable`.
    pub flags: Vec<String>,
}

/// An event a graph handles.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct EventSummary {
    /// The graph.
    pub graph: String,
    /// The node id.
    pub node: String,
    /// The event's member reference (`PrimitiveComponent::OnComponentBeginOverlap`).
    pub member: String,
    /// The component it is bound to, for component-bound events.
    pub component: Option<String>,
}

/// A timeline.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct TimelineSummary {
    /// Its name.
    pub name: String,
    /// Length in seconds.
    pub length: f64,
    /// Loops.
    pub looping: bool,
    /// Plays on begin play.
    pub auto_play: bool,
    /// Track names and kinds (`Alpha: float`).
    pub tracks: Vec<String>,
}

/// Where a node is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub struct NodeRef {
    /// The graph.
    pub graph: String,
    /// The node id.
    pub node: String,
}

/// What `translate.inspect` serves for a Blueprint (versioned).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct BlueprintModel {
    /// [`BLUEPRINT_MODEL_VERSION`].
    pub version: u32,
    /// Short name.
    pub name: String,
    /// Object path.
    pub object_path: String,
    /// The parent class.
    pub parent_class: String,
    /// Components, parents before children.
    pub components: Vec<ComponentSummary>,
    /// Member variables.
    pub variables: Vec<VariableSummary>,
    /// Events handled.
    pub events: Vec<EventSummary>,
    /// Function graphs.
    pub functions: Vec<String>,
    /// Macro graphs.
    pub macros: Vec<String>,
    /// Timelines.
    pub timelines: Vec<TimelineSummary>,
    /// Every node, by member reference.
    pub nodes: BTreeMap<String, Vec<NodeRef>>,
}

impl BlueprintModel {
    /// The model of `dump`.
    pub fn of(dump: &BlueprintDump) -> Self {
        let bp = &dump.blueprint;
        let graphs = |kind: GraphKind| {
            bp.graphs
                .iter()
                .filter(|g| g.kind == kind)
                .map(|g| g.name.clone())
                .collect()
        };
        Self {
            version: BLUEPRINT_MODEL_VERSION,
            name: dump.name.clone(),
            object_path: bp.object_path.clone(),
            parent_class: bp.parent_class.clone(),
            components: components(bp),
            variables: bp.variables.iter().map(variable).collect(),
            events: events(bp),
            functions: graphs(GraphKind::Function),
            macros: graphs(GraphKind::Macro),
            timelines: bp.timelines.iter().map(timeline).collect(),
            nodes: nodes(bp),
        }
    }
}

/// Components with parents before children (siblings in dump order).
fn components(bp: &Blueprint) -> Vec<ComponentSummary> {
    let mut out: Vec<ComponentSummary> = Vec::new();
    let mut pending: Vec<_> = bp.components.iter().collect();
    while !pending.is_empty() {
        let before = pending.len();
        pending.retain(|c| {
            let ready = c
                .parent
                .as_ref()
                .is_none_or(|p| out.iter().any(|o| &o.name == p));
            if ready {
                out.push(ComponentSummary {
                    name: c.name.clone(),
                    class: short_class(&c.class).to_owned(),
                    parent: c.parent.clone(),
                });
            }
            !ready
        });
        if pending.len() == before {
            // Parents missing from the dump: list the rest as they are.
            out.extend(pending.drain(..).map(|c| ComponentSummary {
                name: c.name.clone(),
                class: short_class(&c.class).to_owned(),
                parent: c.parent.clone(),
            }));
        }
    }
    out
}

fn variable(v: &Variable) -> VariableSummary {
    VariableSummary {
        name: v.name.clone(),
        ty: match &v.pin_type.sub_category {
            Some(sub) => format!("{}/{sub}", v.pin_type.category),
            None => v.pin_type.category.clone(),
        },
        default: v.default.clone(),
        flags: v.flags.clone(),
    }
}

fn events(bp: &Blueprint) -> Vec<EventSummary> {
    bp.graphs
        .iter()
        .flat_map(|g| g.nodes.iter().map(move |n| (g, n)))
        .filter(|(_, n)| n.class.contains("Event"))
        .map(|(g, n)| EventSummary {
            graph: g.name.clone(),
            node: n.id.clone(),
            member: member_ref(n),
            component: n
                .extra
                .get("component")
                .and_then(|c| c.as_str())
                .map(str::to_owned),
        })
        .collect()
}

fn timeline(t: &Timeline) -> TimelineSummary {
    TimelineSummary {
        name: t.name.clone(),
        length: t.length,
        looping: t.looping,
        auto_play: t.auto_play,
        tracks: t
            .tracks
            .iter()
            .map(|k| format!("{}: {}", k.name, k.kind))
            .collect(),
    }
}

fn nodes(bp: &Blueprint) -> BTreeMap<String, Vec<NodeRef>> {
    let mut out: BTreeMap<String, Vec<NodeRef>> = BTreeMap::new();
    for g in &bp.graphs {
        for n in &g.nodes {
            out.entry(member_ref(n)).or_default().push(NodeRef {
                graph: g.name.clone(),
                node: n.id.clone(),
            });
        }
    }
    out
}
