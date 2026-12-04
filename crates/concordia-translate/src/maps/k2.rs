//! The Unreal K2 map (`maps/unreal-k2.map.ron`, M5 5.12): how Blueprint nodes transliterate to
//! gameplay graph nodes, each `graph_node` checked against the engine's graph library.

use std::collections::BTreeMap;

use concordia_graph::NodeLibrary;
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use super::MapProblem;
use crate::error::TranslateError;

/// The K2 map's text.
const K2_MAP: &str = include_str!("../../maps/unreal-k2.map.ron");

/// Stands for the node's member name in `graph_node` and pin keys (`var.get.{member}`).
pub const MEMBER: &str = "{member}";

/// What a K2 node is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum K2Kind {
    /// A function call (`K2Node_CallFunction`).
    Function,
    /// An event (`K2Node_Event`, `K2Node_ComponentBoundEvent`).
    Event,
    /// A variable read or write.
    Variable,
    /// Control flow (branch, sequence).
    Flow,
    /// A node with its own behaviour (timeline, delay).
    Node,
}

/// How faithfully an entry transliterates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum Confidence {
    /// Same behaviour once transliterated (pins and units converted by the map).
    Exact,
    /// Transliterated, but the semantics or coordinate notes need the agent's review.
    Approximate,
    /// No graph node: the skeleton puts a placeholder here.
    Unmapped,
}

/// Where a K2 pin goes on the graph node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct K2Pin {
    /// The graph node's pin.
    pub to: String,
    /// A factor applied to the value (unit and handedness changes, e.g. degrees → radians).
    #[serde(default)]
    pub scale: Option<f64>,
}

/// One K2 node and its translation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct K2Entry {
    /// `Class::Member` (`KismetMathLibrary::Lerp`), or the node class (`K2Node_Timeline`);
    /// variable nodes reading a component are `K2Node_VariableGet:component`.
    pub source: String,
    /// What the node is.
    pub kind: K2Kind,
    /// The graph node's op (`{member}` stands for the member name); none when unmapped.
    #[serde(default)]
    pub graph_node: Option<String>,
    /// K2 pin → graph pin (exec pins included).
    #[serde(default)]
    pub pins: BTreeMap<String, K2Pin>,
    /// K2 inputs with no counterpart, dropped when unlinked (e.g. `bSweep`); other unlinked
    /// inputs with a value set are listed for review.
    #[serde(default)]
    pub ignore: Vec<String>,
    /// What it does and how the graph node differs (from the Blueprint API reference).
    pub semantics: String,
    /// Units and axes: Unreal is cm, Z up, left-handed; the engine is m, Y up, right-handed.
    #[serde(default)]
    pub coordinate_note: String,
    /// How faithful the transliteration is.
    pub confidence: Confidence,
}

/// The K2 map.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct K2Map {
    /// Format version (1).
    pub version: u32,
    /// The entries.
    pub entries: Vec<K2Entry>,
}

impl K2Map {
    /// The table shipped in `maps/`.
    pub fn builtin() -> Result<Self, TranslateError> {
        Self::parse(K2_MAP)
    }

    /// A table from its text.
    pub fn parse(text: &str) -> Result<Self, TranslateError> {
        concordia_scene::read_document(text).map_err(|e| TranslateError::Map {
            file: "unreal-k2.map.ron".into(),
            message: e.to_string(),
        })
    }

    /// The entry for `source`.
    pub fn entry(&self, source: &str) -> Option<&K2Entry> {
        self.entries.iter().find(|e| e.source == source)
    }
}

/// Every problem in `map`, checked against the graph library `library`.
pub fn validate_k2(map: &K2Map, library: &NodeLibrary) -> Vec<MapProblem> {
    let mut out = Vec::new();
    super::validate::duplicates(map.entries.iter().map(|e| e.source.as_str()), &mut out);
    for e in &map.entries {
        entry(e, library, &mut out);
    }
    out
}

fn entry(e: &K2Entry, library: &NodeLibrary, out: &mut Vec<MapProblem>) {
    let key = || e.source.clone();
    let Some(op) = &e.graph_node else {
        if e.confidence != Confidence::Unmapped {
            out.push(MapProblem::MappedWithoutTarget { key: key() });
        }
        return;
    };
    if e.confidence == Confidence::Unmapped {
        out.push(MapProblem::InvalidStatus { key: key() });
    }
    // Variable nodes are declared per graph: their pins are `value` (and `in`/`out` to set).
    if let Some(kind) = variable_op(op) {
        let allowed: &[&str] = match kind {
            "get" => &["value"],
            _ => &["in", "out", "value"],
        };
        for p in e
            .pins
            .values()
            .filter(|p| !allowed.contains(&p.to.as_str()))
        {
            out.push(MapProblem::UnknownPin {
                key: key(),
                pin: p.to.clone(),
            });
        }
        return;
    }
    let Some(def) = library.get(op) else {
        out.push(MapProblem::UnknownTarget {
            key: key(),
            target: op.clone(),
        });
        return;
    };
    for p in e.pins.values() {
        let known = def.input(&p.to).is_some()
            || def.output(&p.to).is_some()
            || def.exec_in.contains(&p.to)
            || def.exec_out.contains(&p.to);
        if !known {
            out.push(MapProblem::UnknownPin {
                key: key(),
                pin: p.to.clone(),
            });
        }
    }
}

/// `var.get.{member}` → `get`; `var.set.{member}` → `set`.
fn variable_op(op: &str) -> Option<&str> {
    let rest = op.strip_prefix("var.")?;
    let (kind, name) = rest.split_once('.')?;
    (name == MEMBER && (kind == "get" || kind == "set")).then_some(kind)
}
