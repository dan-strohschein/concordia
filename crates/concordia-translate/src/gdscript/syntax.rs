//! tree-sitter access: parsing, spans, text and error nodes.

use tree_sitter::{Node, Tree};

use super::Span;
use crate::error::TranslateError;

/// Parses GDScript.
pub(super) fn parse(source: &str) -> Result<Tree, TranslateError> {
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&tree_sitter_gdscript::LANGUAGE.into())
        .map_err(|e| TranslateError::Parser(e.to_string()))?;
    parser
        .parse(source, None)
        .ok_or_else(|| TranslateError::Parser("the parser gave no tree".into()))
}

/// A node's span (1-based).
pub(super) fn span(node: Node) -> Span {
    let (s, e) = (node.start_position(), node.end_position());
    Span {
        start_line: line(s.row),
        start_column: line(s.column),
        end_line: line(e.row),
        end_column: line(e.column),
    }
}

fn line(zero_based: usize) -> u32 {
    u32::try_from(zero_based).unwrap_or(u32::MAX - 1) + 1
}

/// A node's source text.
pub(super) fn text<'a>(node: Node, source: &'a str) -> &'a str {
    source.get(node.byte_range()).unwrap_or("")
}

/// The named children of `node`.
pub(super) fn named(node: Node) -> Vec<Node> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor).collect()
}

/// The first named child of `kind`.
pub(super) fn child_of_kind<'t>(node: Node<'t>, kind: &str) -> Option<Node<'t>> {
    named(node).into_iter().find(|c| c.kind() == kind)
}

/// A field's text.
pub(super) fn field_text(node: Node, field: &str, source: &str) -> Option<String> {
    node.child_by_field_name(field)
        .map(|n| text(n, source).to_owned())
}

/// The declared type of a declaration (`type` field; `:=` declares none).
pub(super) fn declared_type(node: Node, source: &str) -> Option<String> {
    node.child_by_field_name("type")
        .filter(|t| t.kind() != "inferred_type")
        .map(|t| text(t, source).to_owned())
}

/// The unquoted value of a string literal node.
pub(super) fn string_value(node: Node, source: &str) -> Option<String> {
    if node.kind() != "string" {
        return None;
    }
    let t = text(node, source);
    let inner = t
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .or_else(|| t.strip_prefix('\'').and_then(|t| t.strip_suffix('\'')))?;
    Some(inner.to_owned())
}

/// The path literal of a call to one of `callees` (`preload("res://x.gd")`).
pub(super) fn loaded_path(node: Node, source: &str, callees: &[&str]) -> Option<String> {
    if node.kind() != "call" {
        return None;
    }
    let callee = named(node).into_iter().next()?;
    if !callees.contains(&text(callee, source)) {
        return None;
    }
    let args = node.child_by_field_name("arguments")?;
    string_value(named(args).into_iter().next()?, source)
}

/// The calls that look a node up by path.
pub(super) const NODE_LOOKUPS: [&str; 3] = ["get_node", "get_node_or_null", "has_node"];

/// The top-level node a lookup names (`get_node("/root/X")`, `$"/root/X"`; after `root.`, a bare
/// `"X"` too): where autoloads live (M21 21.32).
pub(super) fn root_child(node: Node, source: &str, after_root: bool) -> Option<String> {
    let path = match node.kind() {
        "get_node" => {
            let t = text(node, source).strip_prefix('$')?;
            t.trim_matches(|c| c == '"' || c == '\'').to_owned()
        }
        "call" | "attribute_call" => {
            let callee = named(node).into_iter().next()?;
            if !NODE_LOOKUPS.contains(&text(callee, source)) {
                return None;
            }
            let args = node.child_by_field_name("arguments")?;
            string_value(named(args).into_iter().next()?, source)?
        }
        _ => return None,
    };
    let name = match path.strip_prefix("/root/") {
        Some(rest) => rest,
        None if after_root => path.as_str(),
        None => return None,
    };
    (!name.is_empty() && !name.contains('/')).then(|| name.to_owned())
}

/// Spans of every error or missing node, in order.
pub(super) fn errors(root: Node) -> Vec<Span> {
    let mut out = Vec::new();
    collect_errors(root, &mut out);
    out
}

fn collect_errors(node: Node, out: &mut Vec<Span>) {
    if node.is_error() || node.is_missing() {
        out.push(span(node));
        return;
    }
    if !node.has_error() {
        return;
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        collect_errors(child, out);
    }
}
