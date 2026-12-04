//! Declarations: classes and their signals, enums, constants, variables and functions, plus
//! `@tool`, `class_name` and `#region` blocks.

use tree_sitter::Node;

use super::syntax::{child_of_kind, declared_type, field_text, named, span, string_value, text};
use super::{Class, Constant, EnumDef, EnumValue, Function, Param, Region, Signal, Span, Variable};

/// `@tool`, `class_name`, the classes (the script's first) and the regions of a script.
pub(super) fn declarations(
    root: Node,
    source: &str,
) -> (bool, Option<String>, Vec<Class>, Vec<Region>) {
    let mut d = Decls {
        source,
        ..Decls::default()
    };
    let mut script = Class::default();
    d.body(root, &mut script);
    for (label, start) in std::mem::take(&mut d.open) {
        d.regions.push(region(label, start, span(root)));
    }
    let mut classes = vec![script];
    classes.append(&mut d.inner);
    (d.tool, d.class_name, classes, d.regions)
}

#[derive(Default)]
struct Decls<'s> {
    source: &'s str,
    tool: bool,
    class_name: Option<String>,
    inner: Vec<Class>,
    regions: Vec<Region>,
    open: Vec<(String, Span)>,
}

impl Decls<'_> {
    /// Fills `class` from the members of `node` (a script or class body).
    fn body(&mut self, node: Node, class: &mut Class) {
        let mut pending: Vec<String> = Vec::new();
        let mut header = true;
        for child in named(node) {
            let kind = child.kind();
            if !matches!(
                kind,
                "annotation" | "class_name_statement" | "extends_statement" | "comment"
            ) {
                header = false;
            }
            match kind {
                "annotation" => self.annotation(child, &mut pending),
                "class_name_statement" => self.class_name_statement(child, class),
                "extends_statement" => class.extends = extends_target(child, self.source),
                "comment" => doc_line(child, self.source, header, class),
                "region_start" => self.region_start(child),
                "region_end" => self.region_end(child),
                "signal_statement" => class.signals.push(self.signal(child)),
                "enum_definition" => class.enums.push(self.enumeration(child)),
                "const_statement" => class.constants.push(self.constant(child)),
                "variable_statement" => {
                    class.variables.push(self.variable(child, &pending));
                }
                "function_definition" => class.functions.push(self.function(child)),
                "class_definition" => self.inner_class(child, &class.name),
                _ => {}
            }
            if kind != "annotation" && kind != "comment" {
                pending.clear();
            }
        }
    }

    fn annotation(&mut self, node: Node, pending: &mut Vec<String>) {
        let name = child_of_kind(node, "identifier").map(|n| text(n, self.source));
        match name {
            Some("tool") => self.tool = true,
            _ => pending.push(text(node, self.source).to_owned()),
        }
    }

    fn class_name_statement(&mut self, node: Node, class: &mut Class) {
        if let Some(name) = field_text(node, "name", self.source) {
            class.name.clone_from(&name);
            self.class_name = Some(name);
        }
    }

    fn region_start(&mut self, node: Node) {
        let label = child_of_kind(node, "region_label")
            .map(|l| text(l, self.source).trim().to_owned())
            .unwrap_or_default();
        self.open.push((label, span(node)));
    }

    fn region_end(&mut self, node: Node) {
        if let Some((label, start)) = self.open.pop() {
            self.regions.push(region(label, start, span(node)));
        }
    }

    fn signal(&self, node: Node) -> Signal {
        Signal {
            name: field_text(node, "name", self.source).unwrap_or_default(),
            params: node
                .child_by_field_name("parameters")
                .map(|p| params(p, self.source))
                .unwrap_or_default(),
            span: span(node),
        }
    }

    fn enumeration(&self, node: Node) -> EnumDef {
        let values = node
            .child_by_field_name("body")
            .map(|body| {
                named(body)
                    .into_iter()
                    .filter(|e| e.kind() == "enumerator")
                    .map(|e| EnumValue {
                        name: field_text(e, "left", self.source).unwrap_or_default(),
                        value: field_text(e, "right", self.source),
                    })
                    .collect()
            })
            .unwrap_or_default();
        EnumDef {
            name: field_text(node, "name", self.source).unwrap_or_default(),
            values,
            span: span(node),
        }
    }

    fn constant(&self, node: Node) -> Constant {
        let value = node.child_by_field_name("value");
        Constant {
            name: field_text(node, "name", self.source).unwrap_or_default(),
            ty: declared_type(node, self.source),
            value: value
                .map(|v| text(v, self.source).to_owned())
                .unwrap_or_default(),
            preload: value.and_then(|v| preload_path(v, self.source)),
            span: span(node),
        }
    }

    fn variable(&self, node: Node, pending: &[String]) -> Variable {
        let mut annotations = pending.to_vec();
        if let Some(list) = child_of_kind(node, "annotations") {
            annotations.extend(
                named(list)
                    .into_iter()
                    .map(|a| text(a, self.source).to_owned()),
            );
        }
        let names: Vec<String> = annotations.iter().map(|a| annotation_name(a)).collect();
        let value = node.child_by_field_name("value");
        Variable {
            name: field_text(node, "name", self.source).unwrap_or_default(),
            ty: declared_type(node, self.source),
            default: value.map(|v| text(v, self.source).to_owned()),
            export: names.iter().any(|n| n.starts_with("export")),
            onready: names.iter().any(|n| n == "onready"),
            annotations,
            is_static: child_of_kind(node, "static_keyword").is_some(),
            node_path: value
                .filter(|v| v.kind() == "get_node")
                .map(|v| text(v, self.source).to_owned()),
            span: span(node),
        }
    }

    fn function(&self, node: Node) -> Function {
        Function {
            name: field_text(node, "name", self.source).unwrap_or_default(),
            params: node
                .child_by_field_name("parameters")
                .map(|p| params(p, self.source))
                .unwrap_or_default(),
            return_type: field_text(node, "return_type", self.source),
            is_static: child_of_kind(node, "static_keyword").is_some(),
            span: span(node),
        }
    }

    fn inner_class(&mut self, node: Node, outer: &str) {
        let mut class = Class {
            name: field_text(node, "name", self.source).unwrap_or_default(),
            outer: Some(outer.to_owned()),
            extends: node
                .child_by_field_name("extends")
                .and_then(|e| extends_target(e, self.source)),
            span: Some(span(node)),
            ..Class::default()
        };
        let at = self.inner.len();
        self.inner.push(Class::default());
        if let Some(body) = node.child_by_field_name("body") {
            self.body(body, &mut class);
        }
        self.inner[at] = class;
    }
}

/// A region from its start line to its end.
fn region(label: String, start: Span, end: Span) -> Region {
    Region {
        label,
        span: Span {
            end_line: end.end_line,
            end_column: end.end_column,
            ..start
        },
    }
}

/// A `##` comment in the header documents the class.
fn doc_line(node: Node, source: &str, header: bool, class: &mut Class) {
    let Some(line) = text(node, source).strip_prefix("##") else {
        return;
    };
    if !header {
        return;
    }
    if !class.doc.is_empty() {
        class.doc.push('\n');
    }
    class.doc.push_str(line.strip_prefix(' ').unwrap_or(line));
}

/// What `extends` names: a `res://` path or a class.
fn extends_target(node: Node, source: &str) -> Option<String> {
    let target = named(node).into_iter().next()?;
    string_value(target, source).or_else(|| Some(text(target, source).to_owned()))
}

/// `@export_range(0, 1)` → `export_range`.
fn annotation_name(text: &str) -> String {
    text.trim_start_matches('@')
        .split(|c: char| c == '(' || c.is_whitespace())
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// The path of a `preload("...")` call.
pub(super) fn preload_path(node: Node, source: &str) -> Option<String> {
    if node.kind() != "call" {
        return None;
    }
    let callee = named(node).into_iter().next()?;
    if text(callee, source) != "preload" {
        return None;
    }
    let args = node.child_by_field_name("arguments")?;
    string_value(named(args).into_iter().next()?, source)
}

/// Parameters of a function or signal.
fn params(node: Node, source: &str) -> Vec<Param> {
    named(node)
        .into_iter()
        .filter_map(|p| match p.kind() {
            "identifier" => Some(Param {
                name: text(p, source).to_owned(),
                ty: None,
                default: None,
            }),
            "typed_parameter" | "default_parameter" | "typed_default_parameter" => Some(Param {
                name: child_of_kind(p, "identifier")
                    .map(|n| text(n, source).to_owned())
                    .unwrap_or_default(),
                ty: declared_type(p, source),
                default: field_text(p, "value", source),
            }),
            _ => None,
        })
        .collect()
}
