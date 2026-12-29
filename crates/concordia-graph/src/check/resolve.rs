//! Each node's definition: the library's, a variable's, or the graph signature's.

use std::collections::BTreeMap;

use crate::library::{flow, out, pin_number, pure, req};
use crate::{Graph, Input, Literal, Node, NodeDef, NodeLibrary, PinDecl, PinDef, PinType};

use super::{Code, Diagnostic};

/// The definitions of the nodes that resolve; diagnostics for those that don't.
pub(super) fn resolve<'g>(
    graph: &'g Graph,
    lib: &NodeLibrary,
    diags: &mut Vec<Diagnostic>,
) -> BTreeMap<&'g str, NodeDef> {
    let mut defs = BTreeMap::new();
    for (id, node) in &graph.nodes {
        match resolve_node(graph, lib, id, node) {
            Ok(def) => {
                defs.insert(id.as_str(), def);
            }
            Err(d) => diags.push(d),
        }
    }
    defs
}

fn resolve_node(
    graph: &Graph,
    lib: &NodeLibrary,
    id: &str,
    node: &Node,
) -> Result<NodeDef, Diagnostic> {
    let op = node.op.as_str();
    if op == crate::PLACEHOLDER {
        return Err(placeholder(id, node));
    }
    if let Some(name) = op.strip_prefix("var.get.") {
        return variable(graph, id, op, name).map(|ty| {
            pure(
                op,
                "Variables",
                "Reads a graph variable.",
                vec![],
                vec![out("value", ty)],
            )
        });
    }
    if let Some(name) = op.strip_prefix("var.set.") {
        return variable(graph, id, op, name).map(|ty| {
            flow(
                op,
                "Variables",
                "Writes a graph variable.",
                (&["in"], &["out"]),
                vec![req("value", ty)],
                vec![],
            )
        });
    }
    let def = lib.get(op).ok_or_else(|| {
        Diagnostic::at(
            Code::unknown_op,
            Some(id),
            None,
            format!("no node `{op}` in the library"),
        )
        .suggesting(op, lib.ops())
    })?;
    match op {
        "graph.input" => Ok(NodeDef {
            outputs: pins(id, &graph.signature.inputs, false)?,
            ..def.clone()
        }),
        "graph.output" => Ok(NodeDef {
            inputs: pins(id, &graph.signature.outputs, true)?,
            ..def.clone()
        }),
        _ => Ok(with_used_pins(graph, id, node, def.clone())),
    }
}

/// `def` with the numbered pins this node uses beyond those it lists.
fn with_used_pins(graph: &Graph, id: &str, node: &Node, mut def: NodeDef) -> NodeDef {
    if let Some(more) = &def.more_inputs {
        for pin in node.inputs.keys() {
            if pin_number(pin, &more.name).is_some() && def.input(pin).is_none() {
                def.inputs.push(PinDef {
                    name: pin.clone(),
                    ..more.clone()
                });
            }
        }
    }
    if let Some(prefix) = &def.more_exec_out {
        for link in graph.exec.iter().filter(|l| l.0 == id) {
            if pin_number(&link.1, prefix).is_some() && !def.exec_out.contains(&link.1) {
                def.exec_out.push(link.1.clone());
            }
        }
    }
    def
}

/// A placeholder never checks: it names the source node (its `source` JSON) to translate.
fn placeholder(id: &str, node: &Node) -> Diagnostic {
    let source = match node.inputs.get("source") {
        Some(Input::Value(Literal::Text(t))) => t.as_str(),
        _ => "",
    };
    let json: serde_json::Value = serde_json::from_str(source).unwrap_or_default();
    let field = |k: &str| {
        json.get(k)
            .and_then(serde_json::Value::as_str)
            .unwrap_or("?")
    };
    let member = json
        .get("member")
        .and_then(|m| m.get("name"))
        .and_then(serde_json::Value::as_str)
        .map(|m| format!(" ({m})"))
        .unwrap_or_default();
    Diagnostic::at(
        Code::placeholder,
        Some(id),
        None,
        format!(
            "untranslated `{}` `{}`{member}: replace this placeholder with engine nodes",
            field("class"),
            field("id")
        ),
    )
}

/// The declared type of variable `name`.
fn variable(graph: &Graph, id: &str, op: &str, name: &str) -> Result<PinType, Diagnostic> {
    let Some(var) = graph.variables.iter().find(|v| v.name == name) else {
        let prefix = &op[..op.len() - name.len()];
        let ops: Vec<String> = graph
            .variables
            .iter()
            .map(|v| format!("{prefix}{}", v.name))
            .collect();
        return Err(Diagnostic::at(
            Code::unknown_variable,
            Some(id),
            None,
            format!("`{op}` names no declared variable"),
        )
        .suggesting(op, ops.iter().map(String::as_str)));
    };
    parse_type(&var.ty, Some(id), &format!("variable `{name}`"))
}

/// A signature's pins as node pins.
fn pins(id: &str, decls: &[PinDecl], required: bool) -> Result<Vec<PinDef>, Diagnostic> {
    decls
        .iter()
        .map(|d| {
            let ty = parse_type(&d.ty, Some(id), &format!("signature pin `{}`", d.name))?;
            Ok(PinDef {
                name: d.name.clone(),
                ty,
                required,
            })
        })
        .collect()
}

/// Parses a declared type name.
pub(super) fn parse_type(
    text: &str,
    node: Option<&str>,
    what: &str,
) -> Result<PinType, Diagnostic> {
    PinType::parse(text)
        .map_err(|e| Diagnostic::at(Code::unknown_type, node, None, format!("{what}: {e}")))
}
