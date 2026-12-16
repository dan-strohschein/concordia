//! A GDScript test suite's `test("label")` groups, for scaffolds.

use std::collections::{BTreeMap, BTreeSet};

use tree_sitter::Node;

use super::syntax::{named, parse, string_value, text};
use crate::error::TranslateError;

/// The statements of one `test("label")` group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelGroup {
    /// The label, verbatim.
    pub label: String,
    /// The set-up lines before it: its callers' lines before the call, then its function's own.
    pub setup: Vec<String>,
    /// Its statements' source lines, the `test(..)` call first.
    pub lines: Vec<String>,
}

/// A suite's groups.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SuiteGroups {
    /// The groups in order.
    pub groups: Vec<LabelGroup>,
}

/// The `test("label")` groups of every function, in call order: functions no other function
/// calls (such as `_run`) are walked in source order, and a call to a helper with groups (`_test_x()`,
/// `self._test_x()`) expands to the helper's groups where it is called. Each function is walked
/// once.
pub fn suite_groups(source: &str) -> Result<SuiteGroups, TranslateError> {
    let tree = parse(source)?;
    let mut functions = Vec::new();
    collect_functions(tree.root_node(), &mut functions);
    let suite = Suite::new(&functions, source);
    let mut walk = Walk {
        suite: &suite,
        visited: BTreeSet::new(),
        out: SuiteGroups::default(),
    };
    for name in suite.roots() {
        walk.function(name, &[]);
    }
    // Functions reached only through a cycle of calls.
    for name in &suite.order {
        walk.function(name, &[]);
    }
    Ok(walk.out)
}

fn collect_functions<'t>(node: Node<'t>, out: &mut Vec<Node<'t>>) {
    if node.kind() == "function_definition" {
        out.push(node);
    }
    for child in named(node) {
        collect_functions(child, out);
    }
}

/// The script's functions by name, with the local functions each one calls.
struct Suite<'t, 's> {
    source: &'s str,
    /// Names in source order.
    order: Vec<String>,
    bodies: BTreeMap<String, Node<'t>>,
    /// Functions that have groups themselves or through a helper.
    with_groups: BTreeSet<String>,
}

impl<'t, 's> Suite<'t, 's> {
    fn new(functions: &[Node<'t>], source: &'s str) -> Self {
        let mut order = Vec::new();
        let mut bodies = BTreeMap::new();
        for f in functions {
            let (Some(name), Some(body)) =
                (f.child_by_field_name("name"), f.child_by_field_name("body"))
            else {
                continue;
            };
            let name = text(name, source).to_owned();
            if bodies.insert(name.clone(), body).is_none() {
                order.push(name);
            }
        }
        let mut suite = Self {
            source,
            order,
            bodies,
            with_groups: BTreeSet::new(),
        };
        suite.with_groups = suite.functions_with_groups();
        suite
    }

    /// Functions with groups of their own, then (to a fixed point) their callers.
    fn functions_with_groups(&self) -> BTreeSet<String> {
        let mut out: BTreeSet<String> = self
            .order
            .iter()
            .filter(|n| {
                named(self.bodies[*n])
                    .into_iter()
                    .any(|s| test_label(s, self.source).is_some())
            })
            .cloned()
            .collect();
        loop {
            let before = out.len();
            for name in &self.order {
                if !out.contains(name)
                    && self
                        .local_calls(self.bodies[name])
                        .iter()
                        .any(|c| out.contains(c))
                {
                    out.insert(name.clone());
                }
            }
            if out.len() == before {
                return out;
            }
        }
    }

    /// Functions no other function calls, in source order.
    fn roots(&self) -> Vec<&str> {
        let called: BTreeSet<String> = self
            .order
            .iter()
            .flat_map(|n| {
                self.local_calls(self.bodies[n])
                    .into_iter()
                    .filter(move |c| c.as_str() != n.as_str())
            })
            .collect();
        self.order
            .iter()
            .filter(|n| !called.contains(*n))
            .map(String::as_str)
            .collect()
    }

    /// Calls under `node` to this script's functions, in source order.
    fn local_calls(&self, node: Node) -> Vec<String> {
        let mut out = Vec::new();
        self.collect_calls(node, &mut out);
        out
    }

    fn collect_calls(&self, node: Node, out: &mut Vec<String>) {
        if let Some(name) = local_callee(node, self.source).filter(|n| self.bodies.contains_key(n))
        {
            out.push(name);
        }
        for child in named(node) {
            self.collect_calls(child, out);
        }
    }
}

/// Walks functions once each, gathering groups.
struct Walk<'a, 't, 's> {
    suite: &'a Suite<'t, 's>,
    visited: BTreeSet<String>,
    out: SuiteGroups,
}

impl Walk<'_, '_, '_> {
    /// Walks `name`'s body with its callers' set-up `inherited`.
    fn function(&mut self, name: &str, inherited: &[String]) {
        if !self.suite.with_groups.contains(name) || !self.visited.insert(name.to_owned()) {
            return;
        }
        let source = self.suite.source;
        let mut setup = inherited.to_vec();
        let mut open = false;
        for statement in named(self.suite.bodies[name]) {
            if statement.kind() == "comment" {
                continue;
            }
            let lines: Vec<String> = text(statement, source).lines().map(str::to_owned).collect();
            if let Some(label) = test_label(statement, source) {
                self.out.groups.push(LabelGroup {
                    label,
                    setup: setup.clone(),
                    lines,
                });
                open = true;
                continue;
            }
            let helpers: Vec<String> = self
                .suite
                .local_calls(statement)
                .into_iter()
                .filter(|c| self.suite.with_groups.contains(c))
                .collect();
            if !helpers.is_empty() {
                for helper in helpers {
                    self.function(&helper, &setup);
                }
                open = false;
            } else if open {
                if let Some(group) = self.out.groups.last_mut() {
                    group.lines.extend(lines);
                }
            } else {
                setup.extend(lines);
            }
        }
    }
}

/// The local function a call node names: `f(..)` or `self.f(..)`.
fn local_callee(node: Node, source: &str) -> Option<String> {
    match node.kind() {
        "call" => {
            let callee = named(node).into_iter().next()?;
            (callee.kind() == "identifier").then(|| text(callee, source).to_owned())
        }
        "attribute" => {
            let parts = named(node);
            let (receiver, call) = (parts.first()?, parts.get(1)?);
            if parts.len() != 2 || text(*receiver, source) != "self" {
                return None;
            }
            if call.kind() != "attribute_call" {
                return None;
            }
            named(*call)
                .into_iter()
                .find(|c| c.kind() == "identifier")
                .map(|c| text(c, source).to_owned())
        }
        _ => None,
    }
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
