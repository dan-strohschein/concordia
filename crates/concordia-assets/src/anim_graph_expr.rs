//! Advance expressions for state-machine transitions (ADR-0280): a small typed language over a
//! graph's parameters, parsed and checked at import and evaluated without allocating.

mod check;
mod eval;
mod lexer;
mod parser;

use std::collections::BTreeMap;

use crate::anim_graph::Parameter;

pub use eval::{CheckedExpr, EvalError, ParamValues};

/// The longest expression, in chars.
pub const MAX_CHARS: usize = 256;
/// The deepest expression tree: a leaf is 1 and each operator adds 1.
pub const MAX_DEPTH: usize = 32;

/// A parsed advance expression (not yet type-checked).
#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    root: Node,
}

/// A node of the syntax tree, with the 1-based char column it starts at (a binary node's
/// operator).
#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    /// 1-based column, in chars.
    pub column: usize,
    /// What the node is.
    pub kind: NodeKind,
}

/// The kinds of syntax-tree node.
#[derive(Debug, Clone, PartialEq)]
pub enum NodeKind {
    /// `true` or `false`.
    Bool(bool),
    /// An i32 literal.
    Int(i32),
    /// A finite f32 literal.
    Float(f32),
    /// A graph parameter by name.
    Param(String),
    /// `-x` or `!x`.
    Unary {
        /// The operator.
        op: UnaryOp,
        /// Its operand.
        operand: Box<Node>,
    },
    /// `lhs op rhs`.
    Binary {
        /// The operator.
        op: BinaryOp,
        /// Left operand.
        lhs: Box<Node>,
        /// Right operand.
        rhs: Box<Node>,
    },
}

/// Prefix operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    /// Arithmetic negation (`-`).
    Neg,
    /// Logical not (`!`).
    Not,
}

/// Infix operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinaryOp {
    /// `+`
    Add,
    /// `-`
    Sub,
    /// `*`
    Mul,
    /// `/`
    Div,
    /// `==`
    Eq,
    /// `!=`
    Ne,
    /// `<`
    Lt,
    /// `<=`
    Le,
    /// `>`
    Gt,
    /// `>=`
    Ge,
    /// `&&`
    And,
    /// `||`
    Or,
}

impl BinaryOp {
    /// The operator's source text.
    pub fn symbol(self) -> &'static str {
        match self {
            Self::Add => "+",
            Self::Sub => "-",
            Self::Mul => "*",
            Self::Div => "/",
            Self::Eq => "==",
            Self::Ne => "!=",
            Self::Lt => "<",
            Self::Le => "<=",
            Self::Gt => ">",
            Self::Ge => ">=",
            Self::And => "&&",
            Self::Or => "||",
        }
    }
}

/// Why an expression was rejected at parse or check time.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("column {column}: {message}")]
pub struct ExprError {
    /// 1-based column, in chars (one past the end for an unexpected end of input).
    pub column: usize,
    /// The kind of problem.
    pub kind: ExprErrorKind,
    /// What is wrong, for people and agents.
    pub message: String,
}

/// The kinds of [`ExprError`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExprErrorKind {
    /// Not in the grammar.
    Syntax,
    /// Longer than [`MAX_CHARS`].
    TooLong,
    /// Deeper than [`MAX_DEPTH`].
    TooDeep,
    /// Names no graph parameter.
    UnknownParameter,
    /// Operand types don't fit the operator, or the result isn't bool.
    Type,
}

impl ExprError {
    fn new(column: usize, kind: ExprErrorKind, message: impl Into<String>) -> Self {
        Self {
            column,
            kind,
            message: message.into(),
        }
    }
}

impl Expr {
    /// Parses `src` (at most [`MAX_CHARS`] chars and [`MAX_DEPTH`] deep).
    pub fn parse(src: &str) -> Result<Self, ExprError> {
        parser::parse(src).map(|root| Self { root })
    }

    /// The syntax tree.
    pub fn root(&self) -> &Node {
        &self.root
    }

    /// Type-checks against a graph's parameters; the result must be bool.
    pub fn check(&self, params: &BTreeMap<String, Parameter>) -> Result<CheckedExpr, ExprError> {
        check::check(&self.root, params)
    }
}

/// The parameter names `src` reads, in order, repeats included (text that doesn't tokenize reads
/// none).
pub fn parameter_names(src: &str) -> Vec<String> {
    let chars: Vec<char> = src.chars().collect();
    lexer::tokenize(&chars)
        .map(|tokens| {
            tokens
                .into_iter()
                .filter_map(|t| match t.tok {
                    lexer::Tok::Ident(name) => Some(name),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

/// `src` with every read of parameter `from` renamed `to`, the rest of the text untouched.
pub fn rename_parameter(src: &str, from: &str, to: &str) -> Result<String, ExprError> {
    let chars: Vec<char> = src.chars().collect();
    let mut out = String::with_capacity(src.len());
    let mut at = 0;
    for token in lexer::tokenize(&chars)? {
        if let lexer::Tok::Ident(name) = &token.tok
            && name == from
        {
            let start = token.column - 1;
            out.extend(&chars[at..start]);
            out.push_str(to);
            at = start + name.chars().count();
        }
    }
    out.extend(&chars[at..]);
    Ok(out)
}
