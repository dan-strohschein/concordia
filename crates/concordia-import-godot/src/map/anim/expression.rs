//! A state-machine transition's `advance_expression` (a GDScript `Expression` over the base
//! node's properties) as an ADR-0280 expression over graph parameters, when it fits the grammar.

use std::collections::{BTreeMap, BTreeSet};

use concordia_assets::Parameter;
use concordia_assets::anim_graph_expr::{Expr, Node, NodeKind};

use crate::map::view::NodeView;
use crate::text::GodotVariant;

/// Most names whose types are guessed (2^n combinations are tried).
const MAX_GUESSED: usize = 6;

/// What became of an expression.
#[derive(Debug, Clone, PartialEq)]
pub enum ExpressionOutcome {
    /// It fits: the grammar's text, the parameters it reads (new ones added to the graph) and
    /// which of their types were guessed (the base node had no value for them).
    Mapped {
        /// The expression in ADR-0280's grammar.
        text: String,
        /// The parameters it reads.
        reads: Vec<String>,
        /// Parameters whose types were inferred from their use.
        guessed: Vec<String>,
    },
    /// It doesn't fit (calls, members, strings, …): why.
    Unmapped(String),
}

/// GDScript's word operators as the grammar's symbols (`and` → `&&`, `or` → `||`, `not` → `!`);
/// strings and other tokens are left for the parser to refuse.
pub fn godot_to_grammar(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        out.push_str(match word.as_str() {
            "and" => "&&",
            "or" => "||",
            "not" => "!",
            w => w,
        });
        word.clear();
    };
    for c in text.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

/// `text` mapped onto `params`: its names become parameters, typed by the `base` node's values
/// where it has them (a guess otherwise); `params` only changes when it maps.
pub fn map_expression(
    text: &str,
    base: Option<&NodeView<'_>>,
    params: &mut BTreeMap<String, Parameter>,
) -> ExpressionOutcome {
    let grammar = godot_to_grammar(text);
    let expr = match Expr::parse(&grammar) {
        Ok(e) => e,
        Err(e) => {
            return ExpressionOutcome::Unmapped(format!(
                "{text:?} is outside the expression grammar (ADR-0280: no calls, members, strings \
                 or constants): {e:?}"
            ));
        }
    };
    let mut names = BTreeSet::new();
    collect(expr.root(), &mut names);
    let mut known = params.clone();
    let mut unknown = Vec::new();
    for name in &names {
        if known.contains_key(name) {
            continue;
        }
        match base.and_then(|b| b.get(name)).and_then(typed) {
            Some(p) => {
                known.insert(name.clone(), p);
            }
            None => unknown.push(name.clone()),
        }
    }
    let Some(typed) = guess(&expr, &known, &unknown) else {
        return ExpressionOutcome::Unmapped(format!(
            "{text:?} doesn't type-check over bool and float parameters"
        ));
    };
    *params = typed;
    ExpressionOutcome::Mapped {
        text: grammar.trim().to_owned(),
        reads: names.into_iter().collect(),
        guessed: unknown,
    }
}

fn collect(node: &Node, names: &mut BTreeSet<String>) {
    match &node.kind {
        NodeKind::Param(name) => {
            names.insert(name.clone());
        }
        NodeKind::Unary { operand, .. } => collect(operand, names),
        NodeKind::Binary { lhs, rhs, .. } => {
            collect(lhs, names);
            collect(rhs, names);
        }
        _ => {}
    }
}

/// A parameter for a base-node value (its scene value is the default).
fn typed(value: &GodotVariant) -> Option<Parameter> {
    match value {
        GodotVariant::Bool(b) => Some(Parameter::Bool(*b)),
        GodotVariant::Int(i) => Some(Parameter::Int(i32::try_from(*i).ok()?)),
        GodotVariant::Float(f) if f.is_finite() => Some(Parameter::Float(*f as f32)),
        _ => None,
    }
}

/// The first assignment of bool or float to `unknown` (bool first) under which `expr` checks.
fn guess(
    expr: &Expr,
    known: &BTreeMap<String, Parameter>,
    unknown: &[String],
) -> Option<BTreeMap<String, Parameter>> {
    if unknown.len() > MAX_GUESSED {
        return None;
    }
    (0u32..1 << unknown.len()).find_map(|bits| {
        let mut params = known.clone();
        for (i, name) in unknown.iter().enumerate() {
            let p = match bits >> i & 1 {
                0 => Parameter::Bool(false),
                _ => Parameter::Float(0.0),
            };
            params.insert(name.clone(), p);
        }
        expr.check(&params).ok().map(|_| params)
    })
}
