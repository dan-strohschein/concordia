//! A GDScript test suite's `test("label")` groups, for scaffolds.

use tree_sitter::Node;

use super::syntax::{named, parse, string_value, text};
use crate::error::TranslateError;

/// The statements of one `test("label")` group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelGroup {
    /// The label, verbatim.
    pub label: String,
    /// Its statements' source lines, the `test(..)` call first.
    pub lines: Vec<String>,
}

/// A suite's groups and the set-up lines before its first label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuiteGroups {
    /// Statements before the first label (in the same function).
    pub setup: Vec<String>,
    /// The groups in order.
    pub groups: Vec<LabelGroup>,
}

/// The `test("label")` groups of the first function that has any.
pub fn suite_groups(source: &str) -> Result<SuiteGroups, TranslateError> {
    let tree = parse(source)?;
    let mut functions = Vec::new();
    collect_functions(tree.root_node(), &mut functions);
    for f in functions {
        let Some(body) = f.child_by_field_name("body") else {
            continue;
        };
        let groups = groups_of(body, source);
        if !groups.groups.is_empty() {
            return Ok(groups);
        }
    }
    Ok(SuiteGroups {
        setup: Vec::new(),
        groups: Vec::new(),
    })
}

fn collect_functions<'t>(node: Node<'t>, out: &mut Vec<Node<'t>>) {
    if node.kind() == "function_definition" {
        out.push(node);
    }
    for child in named(node) {
        collect_functions(child, out);
    }
}

fn groups_of(body: Node, source: &str) -> SuiteGroups {
    let mut out = SuiteGroups {
        setup: Vec::new(),
        groups: Vec::new(),
    };
    for statement in named(body) {
        if statement.kind() == "comment" {
            continue;
        }
        let lines: Vec<String> = text(statement, source).lines().map(str::to_owned).collect();
        match (test_label(statement, source), out.groups.last_mut()) {
            (Some(label), _) => out.groups.push(LabelGroup { label, lines }),
            (None, Some(group)) => group.lines.extend(lines),
            (None, None) => out.setup.extend(lines),
        }
    }
    out
}

/// The label of a `test("label")` statement.
fn test_label(statement: Node, source: &str) -> Option<String> {
    let call = match statement.kind() {
        "expression_statement" => named(statement).into_iter().next()?,
        _ => statement,
    };
    if call.kind() != "call" {
        return None;
    }
    let callee = named(call).into_iter().next()?;
    if text(callee, source) != "test" {
        return None;
    }
    let args = call.child_by_field_name("arguments")?;
    string_value(named(args).into_iter().next()?, source)
}
