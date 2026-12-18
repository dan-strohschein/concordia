//! One stage's code: the nodes the output reaches, in dependency order, each output a local (or
//! its expression, when that is a plain name), and the output node's writes.

use std::collections::{BTreeMap, BTreeSet};

use super::Graph;
use super::GraphNote;
use super::nodes::{self, NodeCx};
use super::stage::{Mode, Stage};
use super::types::{Ty, convert};
use crate::text::{GodotVariant, PropertyList, ResourceRef};

/// What every stage adds to: global declarations, node textures and notes.
#[derive(Debug, Default)]
pub(super) struct Shared {
    /// Uniforms and global code, each once, in first-use order.
    pub globals: Vec<String>,
    /// Node textures: sampler uniform → resource.
    pub textures: Vec<(String, ResourceRef)>,
    /// What stood in.
    pub notes: Vec<GraphNote>,
}

impl Shared {
    /// Declares `line` once.
    pub fn global(&mut self, line: String) {
        if !self.globals.contains(&line) {
            self.globals.push(line);
        }
    }
}

/// An output port's value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Port {
    pub ty: Ty,
    pub expr: String,
}

/// What reaches a node's input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Arrival {
    /// A connected value.
    Value(Port),
    /// A connection from a node that stood in: its expected type's zero.
    StoodIn,
}

/// The body of `stage`'s function (empty: nothing reaches its output).
pub(super) fn stage(
    graph: &Graph<'_>,
    stage: Stage,
    mode: Mode,
    shared: &mut Shared,
) -> Vec<String> {
    let mut walk = Walk {
        graph,
        stage,
        lines: Vec::new(),
        done: BTreeMap::new(),
        visiting: BTreeSet::new(),
        shared,
    };
    let mut writes: Vec<&[i64; 4]> = graph.edges.iter().filter(|e| e[2] == 0).collect();
    writes.sort_by_key(|e| e[3]);
    for e in writes {
        walk.output(e, mode);
    }
    walk.lines
}

struct Walk<'g, 's> {
    graph: &'g Graph<'g>,
    stage: Stage,
    lines: Vec<String>,
    /// Each lowered node's ports by Godot port index (expanded sub-ports included; `None`: stood in).
    done: BTreeMap<i64, Option<Vec<Option<Port>>>>,
    visiting: BTreeSet<i64>,
    shared: &'s mut Shared,
}

impl Walk<'_, '_> {
    /// The output node's write of connection `e`.
    fn output(&mut self, e: &[i64; 4], mode: Mode) {
        let outputs = self.stage.outputs(mode);
        let Some(&(target, ty)) = usize::try_from(e[3]).ok().and_then(|i| outputs.get(i)) else {
            self.note(
                0,
                "VisualShaderNodeOutput",
                format!("output port {} isn't known", e[3]),
            );
            return;
        };
        let arrival = self.arrival(e[0], e[1]);
        let expr = match arrival {
            Some(Arrival::Value(p)) => match convert(&p.expr, p.ty, ty) {
                Some(x) => x,
                None => {
                    self.note(
                        0,
                        "VisualShaderNodeOutput",
                        format!("{target} can't take a {}", p.ty.glsl()),
                    );
                    return;
                }
            },
            _ => return,
        };
        if expr != target {
            self.lines.push(format!("{target} = {expr};"));
        }
    }

    /// What port `port` of node `from` gives (`None`: nothing, and it was noted).
    fn arrival(&mut self, from: i64, port: i64) -> Option<Arrival> {
        if !self.lower(from) {
            return Some(Arrival::StoodIn);
        }
        let ports = self.done.get(&from)?.as_ref()?;
        match usize::try_from(port)
            .ok()
            .and_then(|i| ports.get(i))
            .cloned()
            .flatten()
        {
            Some(p) => Some(Arrival::Value(p)),
            None => {
                let class = self.class(from).to_owned();
                self.note(
                    from,
                    &class,
                    format!("output port {port} isn't known; it reads as zero"),
                );
                Some(Arrival::StoodIn)
            }
        }
    }

    /// Lowers node `id` (and what it reads) once; whether it has ports.
    fn lower(&mut self, id: i64) -> bool {
        if let Some(done) = self.done.get(&id) {
            return done.is_some();
        }
        if !self.visiting.insert(id) {
            let class = self.class(id).to_owned();
            self.note(id, &class, "is in a cycle; it reads as zero".to_owned());
            return false;
        }
        let ports = self.ports_of(id);
        self.visiting.remove(&id);
        let ok = ports.is_some();
        self.done.insert(id, ports);
        ok
    }

    /// Node `id`'s ports, lowered from its inputs.
    fn ports_of(&mut self, id: i64) -> Option<Vec<Option<Port>>> {
        let Some(&Some((class, props))) = self.graph.nodes.get(&id) else {
            self.note(
                id,
                "?",
                "isn't a sub-resource of the file; it reads as zero".to_owned(),
            );
            return None;
        };
        let mut arrivals = BTreeMap::new();
        let edges: Vec<[i64; 4]> = self
            .graph
            .edges
            .iter()
            .filter(|e| e[2] == id)
            .copied()
            .collect();
        for e in edges {
            if let Some(a) = self.arrival(e[0], e[1]) {
                arrivals.insert(e[3], a);
            }
        }
        let mut cx = NodeCx {
            id,
            stage: self.stage,
            props,
            arrivals,
            lines: Vec::new(),
            shared: self.shared,
        };
        let lowered = nodes::lower(class, &mut cx);
        let lines = std::mem::take(&mut cx.lines);
        match lowered {
            Ok(outputs) => {
                self.lines.extend(lines);
                Some(self.expand(id, props, outputs))
            }
            Err(why) => {
                self.note(id, class, format!("{why}; its outputs read as zero"));
                None
            }
        }
    }

    /// `outputs` as locals (plain names stay inline), with each expanded port's components after it.
    fn expand(
        &mut self,
        id: i64,
        props: &[crate::text::Property],
        outputs: Vec<(Ty, String)>,
    ) -> Vec<Option<Port>> {
        let expanded: Vec<i64> = props
            .value("expanded_output_ports")
            .and_then(GodotVariant::as_array)
            .map(|a| a.iter().filter_map(GodotVariant::as_int).collect())
            .unwrap_or_default();
        let mut ports = Vec::new();
        for (k, (ty, expr)) in outputs.into_iter().enumerate() {
            let expr = if is_plain(&expr) || ty == Ty::Sampler {
                expr
            } else {
                let name = format!("n_out{id}p{k}");
                self.lines.push(format!("{} {name} = {expr};", ty.glsl()));
                name
            };
            let width = ty.width().filter(|w| *w > 1);
            let index = i64::try_from(k).unwrap_or(i64::MAX);
            ports.push(Some(Port {
                ty,
                expr: expr.clone(),
            }));
            if let (Some(w), true) = (width, expanded.contains(&index)) {
                for c in "xyzw".chars().take(w) {
                    ports.push(Some(Port {
                        ty: Ty::Float,
                        expr: format!("{expr}.{c}"),
                    }));
                }
            }
        }
        ports
    }

    fn class(&self, id: i64) -> &str {
        match self.graph.nodes.get(&id) {
            Some(Some((class, _))) => class,
            _ => "?",
        }
    }

    fn note(&mut self, id: i64, class: &str, message: String) {
        let at = format!("nodes/{}/{id}", self.graph.stage);
        let note = GraphNote {
            at,
            class: class.to_owned(),
            message,
        };
        if !self.shared.notes.contains(&note) {
            self.shared.notes.push(note);
        }
    }
}

/// Whether `expr` is a plain name or literal, read inline rather than through a local.
pub(super) fn is_plain(expr: &str) -> bool {
    expr.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.')
}
