//! A Blueprint as the exporter's C++ module dumps it (`blueprints/*.json`): components, variables,
//! graphs of K2 nodes with pins and links, and timelines. Parsed only; 5.12 translates it.

use concordia_interchange::IxTrs;
use serde::Deserialize;
use serde_json::{Map, Value};

use crate::error::UnrealError;

/// A Blueprint class.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Blueprint {
    /// Its object path, e.g. `/Game/BP_Door.BP_Door`.
    pub object_path: String,
    /// The class it generates, e.g. `/Game/BP_Door.BP_Door_C`.
    pub generated_class: String,
    /// The native or Blueprint parent class.
    pub parent_class: String,
    /// Components from the construction script.
    #[serde(default)]
    pub components: Vec<BlueprintComponent>,
    /// Member variables.
    #[serde(default)]
    pub variables: Vec<Variable>,
    /// Event graphs, functions and macros.
    #[serde(default)]
    pub graphs: Vec<Graph>,
    /// Timelines.
    #[serde(default)]
    pub timelines: Vec<Timeline>,
    /// Objects it references.
    #[serde(default)]
    pub references: Vec<String>,
}

/// A construction-script component.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct BlueprintComponent {
    /// Its class.
    pub class: String,
    /// Its variable name.
    pub name: String,
    /// The component it is attached to.
    pub parent: Option<String>,
    /// Template property values.
    #[serde(default)]
    pub properties: Map<String, Value>,
    /// Relative to its parent.
    pub relative_transform: IxTrs,
}

/// A member variable.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Variable {
    /// Its name.
    pub name: String,
    /// Its type.
    #[serde(rename = "type")]
    pub pin_type: PinType,
    /// Its default, as Unreal's text.
    pub default: Option<String>,
    /// e.g. `instance_editable`.
    #[serde(default)]
    pub flags: Vec<String>,
}

/// A graph.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Graph {
    /// `ubergraph`, `function` or `macro`.
    pub kind: GraphKind,
    /// Its name.
    pub name: String,
    /// Its nodes.
    pub nodes: Vec<Node>,
}

/// What a graph is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GraphKind {
    /// The event graph.
    Ubergraph,
    /// A function.
    Function,
    /// A macro.
    Macro,
}

/// A K2 node.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Node {
    /// `K2Node_*`.
    pub class: String,
    /// Unique in its graph.
    pub id: String,
    /// The function, event or variable it refers to.
    pub member: Option<Member>,
    /// Its pins.
    pub pins: Vec<Pin>,
    /// Editor position.
    pub position: [f64; 2],
    /// Class-specific fields (e.g. `component`, `timeline`).
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A member reference.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Member {
    /// Its name.
    pub name: String,
    /// Its owner (`self` for the Blueprint's own).
    pub parent: String,
}

/// A pin.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Pin {
    /// Its name.
    pub name: String,
    /// Input or output.
    pub direction: PinDirection,
    /// Its type.
    #[serde(rename = "type")]
    pub pin_type: PinType,
    /// Its default, as Unreal's text.
    pub default: Option<String>,
    /// Pins it connects to.
    #[serde(default)]
    pub links: Vec<PinLink>,
}

/// A pin's direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PinDirection {
    /// In.
    Input,
    /// Out.
    Output,
}

/// A pin's type.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PinType {
    /// e.g. `exec`, `real`, `object`, `struct`.
    pub category: String,
    /// e.g. `double`.
    pub sub_category: Option<String>,
    /// The class or struct, for object and struct pins.
    pub object: Option<String>,
    /// `none`, `array`, `set` or `map`.
    pub container: String,
}

/// The other end of a link.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PinLink {
    /// The node id.
    pub node: String,
    /// The pin name.
    pub pin: String,
}

/// A timeline.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Timeline {
    /// Its name.
    pub name: String,
    /// Length in seconds.
    pub length: f64,
    /// Loops.
    #[serde(rename = "loop")]
    pub looping: bool,
    /// Plays on begin play.
    pub auto_play: bool,
    /// Its tracks.
    pub tracks: Vec<Track>,
}

/// A timeline track.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Track {
    /// Its name (the timeline node's output pin).
    pub name: String,
    /// `float`, `vector`, `color` or `event`.
    pub kind: String,
    /// Its keys.
    pub keys: Vec<Key>,
}

/// A track key.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Key {
    /// Seconds.
    pub time: f64,
    /// The value (a number, or an array for vectors and colours).
    pub value: Value,
    /// e.g. `cubic`, `linear`, `constant`.
    pub interp: String,
    /// Arriving slope in value per second (`FRichCurveKey::ArriveTangent`); absent before bundle 1.2.
    #[serde(default)]
    pub arrive_tangent: Option<f64>,
    /// Leaving slope in value per second (`FRichCurveKey::LeaveTangent`); absent before bundle 1.2.
    #[serde(default)]
    pub leave_tangent: Option<f64>,
}

impl Blueprint {
    /// Parses and validates a dump (`blueprints/*.json` text).
    pub fn from_json(text: &str) -> Result<Self, UnrealError> {
        let path = "blueprint";
        let value: Value = serde_json::from_str(text).map_err(|e| UnrealError::Json {
            path: path.into(),
            reason: e.to_string(),
        })?;
        Self::from_value(path, value)
    }

    /// Validates and reads a dump already parsed as JSON (`path` names it in errors).
    pub(crate) fn from_value(path: &str, value: Value) -> Result<Self, UnrealError> {
        crate::bundle::validate(path, &value, "Blueprint")?;
        let bp: Self = serde_json::from_value(value).map_err(|e| UnrealError::Json {
            path: path.into(),
            reason: e.to_string(),
        })?;
        bp.check_links()?;
        Ok(bp)
    }

    /// The node `id` of graph `graph`.
    pub fn node(&self, graph: &str, id: &str) -> Option<&Node> {
        self.graphs
            .iter()
            .find(|g| g.name == graph)?
            .nodes
            .iter()
            .find(|n| n.id == id)
    }

    /// Every link names an existing pin that links back.
    fn check_links(&self) -> Result<(), UnrealError> {
        for g in &self.graphs {
            for n in &g.nodes {
                for p in &n.pins {
                    for l in &p.links {
                        let back = g
                            .nodes
                            .iter()
                            .find(|m| m.id == l.node)
                            .and_then(|m| m.pins.iter().find(|q| q.name == l.pin))
                            .is_some_and(|q| {
                                q.links.iter().any(|b| b.node == n.id && b.pin == p.name)
                            });
                        if !back {
                            return Err(UnrealError::Json {
                                path: self.object_path.clone(),
                                reason: format!(
                                    "{}: {}.{} links to {}.{}, which doesn't link back",
                                    g.name, n.id, p.name, l.node, l.pin
                                ),
                            });
                        }
                    }
                }
            }
        }
        Ok(())
    }
}
