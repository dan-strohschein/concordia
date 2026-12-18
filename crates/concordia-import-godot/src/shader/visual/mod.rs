//! Godot `VisualShader` node graphs (M21 21.65, ADR-0500): read from a resource's `nodes/<stage>/*`
//! properties and generated as shading-language code, which [`super::translate`] then lowers to a
//! Slang material and its material-graph stand-in like any `.gdshader`. A node this doesn't know
//! stands in as zeros and is noted, so one node never drops the material.

mod emit;
mod nodes;
mod stage;
mod types;

use crate::document::ResourceDocument;
use crate::text::{GodotVariant, Property, PropertyList, ResourceRef};

use emit::Shared;
use stage::{Mode, Stage};

/// A graph generated as code.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct VisualCode {
    /// The shading-language code.
    pub code: String,
    /// Each texture node's own texture: its sampler uniform and the resource it names.
    pub textures: Vec<(String, ResourceRef)>,
    /// What stood in: unknown or unsupported nodes and ports.
    pub notes: Vec<GraphNote>,
}

/// A node or port generation stood in for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraphNote {
    /// The node's key prefix (`nodes/fragment/5`).
    pub at: String,
    /// The node class (`VisualShaderNodeOutput` for an output port).
    pub class: String,
    /// What happened.
    pub message: String,
}

/// Why a graph can't be generated at all.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct VisualError(pub String);

/// The code of the `VisualShader` with `properties`, its nodes read from `doc`.
pub fn generate(
    doc: &ResourceDocument,
    properties: &[Property],
) -> Result<VisualCode, VisualError> {
    let mode = Mode::of(properties)?;
    let mut shared = Shared::default();
    let bodies: Vec<(Stage, Vec<String>)> = Stage::ALL
        .into_iter()
        .filter_map(|s| {
            let graph = Graph::read(doc, properties, s);
            let body = emit::stage(&graph, s, mode, &mut shared);
            (!body.is_empty()).then_some((s, body))
        })
        .collect();
    let mut code = format!("shader_type {};\n", mode.shader_type());
    let modes = stage::render_modes(properties, mode, &mut shared.notes);
    if !modes.is_empty() {
        code.push_str(&format!("render_mode {};\n", modes.join(", ")));
    }
    for g in &shared.globals {
        code.push_str(&format!("\n{g}"));
    }
    for (s, body) in bodies {
        code.push_str(&format!("\nvoid {}() {{\n", s.key()));
        for line in body {
            code.push_str(&format!("\t{line}\n"));
        }
        code.push_str("}\n");
    }
    Ok(VisualCode {
        code,
        textures: shared.textures,
        notes: shared.notes,
    })
}

/// One stage's nodes and connections.
pub(super) struct Graph<'d> {
    /// The stage key (`fragment`).
    pub stage: &'static str,
    /// Node id → its class and properties (`None`: not a sub-resource of this file).
    pub nodes: std::collections::BTreeMap<i64, Option<(&'d str, &'d [Property])>>,
    /// `(from, from_port, to, to_port)`.
    pub edges: Vec<[i64; 4]>,
}

impl<'d> Graph<'d> {
    /// The `stage` graph of the shader with `properties`.
    fn read(doc: &'d ResourceDocument, properties: &'d [Property], stage: Stage) -> Self {
        let prefix = format!("nodes/{}/", stage.key());
        let mut nodes = std::collections::BTreeMap::new();
        for p in properties {
            let Some(rest) = p.key.strip_prefix(&prefix) else {
                continue;
            };
            let Some(id) = rest
                .strip_suffix("/node")
                .and_then(|i| i.parse::<i64>().ok())
            else {
                continue;
            };
            let node = match &p.value {
                GodotVariant::Resource(ResourceRef::Internal(sub)) => doc
                    .sub_resource(sub)
                    .map(|s| (s.type_name.as_str(), s.properties.as_slice())),
                _ => None,
            };
            nodes.insert(id, node);
        }
        let edges = match properties.value(&format!("{prefix}connections")) {
            Some(GodotVariant::PackedInt32Array(v)) => v
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| c.map(i64::from))
                .collect(),
            _ => Vec::new(),
        };
        Self {
            stage: stage.key(),
            nodes,
            edges,
        }
    }
}
