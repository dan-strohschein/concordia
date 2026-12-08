//! A material's shader graph (ADR-0386): expression nodes by name, and the material inputs their
//! outputs drive. It is the `shader` field of a `.material.ron`.

use std::collections::BTreeMap;

use concordia_graph::{Input, Node};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

/// Expression nodes and what they drive.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[serde(default, deny_unknown_fields)]
pub struct ShaderGraph {
    /// Nodes by name: an op from the material library and its inputs.
    pub nodes: BTreeMap<String, Node>,
    /// Driven material inputs, as `<node>.<field>` (a slab's field, a blend's `mix`, a coverage's
    /// `coverage`), each taking a node's output.
    pub drives: BTreeMap<String, Input>,
}

impl ShaderGraph {
    /// No nodes and no drives.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty() && self.drives.is_empty()
    }
}
