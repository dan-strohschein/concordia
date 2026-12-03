//! The recursive-descent parser (one function per precedence level; ADR-0280's grammar).

use super::lexer::{Tok, Token, tokenize};
use super::{BinaryOp, ExprError, ExprErrorKind, MAX_CHARS, MAX_DEPTH, Node, NodeKind, UnaryOp};

/// Parses `src` into a tree no longer than [`MAX_CHARS`] and no deeper than [`MAX_DEPTH`].
pub(super) fn parse(src: &str) -> Result<Node, ExprError> {
    let chars: Vec<char> = src.chars().collect();
    if chars.len() > MAX_CHARS {
        return Err(ExprError::new(
            MAX_CHARS + 1,
            ExprErrorKind::TooLong,
            format!(
                "the expression is {} chars long; at most {MAX_CHARS} are allowed",
                chars.len()
            ),
        ));
    }
    let mut parser = Parser {
        tokens: tokenize(&chars)?,
        at: 0,
    };
    let root = parser.or()?;
    parser.end()?;
    check_depth(&root, 1)?;
    Ok(root)
}

/// The tokens and the index of the next one.
struct Parser {
    tokens: Vec<Token>,
    at: usize,
}

/// The comparison levels, which don't chain.
const EQUALITY: &[BinaryOp] = &[BinaryOp::Eq, BinaryOp::Ne];
const RELATIONAL: &[BinaryOp] = &[BinaryOp::Lt, BinaryOp::Le, BinaryOp::Gt, BinaryOp::Ge];

impl Parser {
    fn peek(&self) -> &Token {
        // `tokenize` always ends with `End`, and `bump` never moves past it.
        &self.tokens[self.at.min(self.tokens.len() - 1)]
    }

    fn bump(&mut self) -> Token {
        let token = self.peek().clone();
        if token.tok != Tok::End {
            self.at += 1;
        }
        token
    }

    /// The next token's operator, if it is one of `ops`.
    fn op_in(&self, ops: &[BinaryOp]) -> Option<BinaryOp> {
        match self.peek().tok {
            Tok::Op(op) if ops.contains(&op) => Some(op),
            _ => None,
        }
    }

    fn or(&mut self) -> Result<Node, ExprError> {
        self.left_assoc(&[BinaryOp::Or], Self::and)
    }

    fn and(&mut self) -> Result<Node, ExprError> {
        self.left_assoc(&[BinaryOp::And], Self::equality)
    }

    fn equality(&mut self) -> Result<Node, ExprError> {
        self.non_assoc(EQUALITY, Self::relational)
    }

    fn relational(&mut self) -> Result<Node, ExprError> {
        self.non_assoc(RELATIONAL, Self::additive)
    }

    fn additive(&mut self) -> Result<Node, ExprError> {
        self.left_assoc(&[BinaryOp::Add, BinaryOp::Sub], Self::multiplicative)
    }

    fn multiplicative(&mut self) -> Result<Node, ExprError> {
        self.left_assoc(&[BinaryOp::Mul, BinaryOp::Div], Self::unary)
    }

    /// `operand (op operand)*`, grouping to the left.
    fn left_assoc(
        &mut self,
        ops: &[BinaryOp],
        operand: fn(&mut Self) -> Result<Node, ExprError>,
    ) -> Result<Node, ExprError> {
        let mut lhs = operand(self)?;
        while let Some(op) = self.op_in(ops) {
            let column = self.bump().column;
            let rhs = operand(self)?;
            lhs = binary(op, column, lhs, rhs);
        }
        Ok(lhs)
    }

    /// `operand (op operand)?`: a second operator of the level is an error.
    fn non_assoc(
        &mut self,
        ops: &[BinaryOp],
        operand: fn(&mut Self) -> Result<Node, ExprError>,
    ) -> Result<Node, ExprError> {
        let lhs = operand(self)?;
        let Some(op) = self.op_in(ops) else {
            return Ok(lhs);
        };
        let column = self.bump().column;
        let rhs = operand(self)?;
        if self.op_in(ops).is_some() {
            return Err(self.syntax(
                "comparisons don't chain; group them with parentheses or join them with `&&`",
            ));
        }
        Ok(binary(op, column, lhs, rhs))
    }

    /// `('-' | '!') unary | primary`.
    fn unary(&mut self) -> Result<Node, ExprError> {
        let op = match self.peek().tok {
            Tok::Op(BinaryOp::Sub) => UnaryOp::Neg,
            Tok::Bang => UnaryOp::Not,
            _ => return self.primary(),
        };
        let column = self.bump().column;
        let operand = Box::new(self.unary()?);
        Ok(Node {
            column,
            kind: NodeKind::Unary { op, operand },
        })
    }

    /// A literal, a parameter or a parenthesized expression.
    fn primary(&mut self) -> Result<Node, ExprError> {
        let Token { tok, column } = self.bump();
        let kind = match tok {
            Tok::Bool(b) => NodeKind::Bool(b),
            Tok::Int(i) => NodeKind::Int(i),
            Tok::Float(f) => NodeKind::Float(f),
            Tok::Ident(name) => {
                if self.peek().tok == Tok::Open {
                    return Err(self.syntax("calls are not allowed; name a graph parameter"));
                }
                NodeKind::Param(name)
            }
            Tok::Open => return self.group(),
            other => {
                return Err(ExprError::new(
                    column,
                    ExprErrorKind::Syntax,
                    format!("expected a value, found {}", other.describe()),
                ));
            }
        };
        Ok(Node { column, kind })
    }

    /// The rest of `'(' expr ')'`.
    fn group(&mut self) -> Result<Node, ExprError> {
        let inner = self.or()?;
        if self.peek().tok != Tok::Close {
            return Err(self.syntax(format!(
                "expected `)`, found {}",
                self.peek().tok.describe()
            )));
        }
        self.bump();
        Ok(inner)
    }

    /// Fails unless every token was used.
    fn end(&self) -> Result<(), ExprError> {
        match &self.peek().tok {
            Tok::End => Ok(()),
            other => Err(self.syntax(format!(
                "expected an operator or the end, found {}",
                other.describe()
            ))),
        }
    }

    /// A syntax error at the next token.
    fn syntax(&self, message: impl Into<String>) -> ExprError {
        ExprError::new(self.peek().column, ExprErrorKind::Syntax, message)
    }
}

fn binary(op: BinaryOp, column: usize, lhs: Node, rhs: Node) -> Node {
    Node {
        column,
        kind: NodeKind::Binary {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        },
    }
}

/// Fails at the first node (in pre-order) deeper than [`MAX_DEPTH`]; `depth` is `node`'s.
fn check_depth(node: &Node, depth: usize) -> Result<(), ExprError> {
    if depth > MAX_DEPTH {
        return Err(ExprError::new(
            node.column,
            ExprErrorKind::TooDeep,
            format!(
                "the expression nests deeper than {MAX_DEPTH} operators; split it with parameters"
            ),
        ));
    }
    match &node.kind {
        NodeKind::Unary { operand, .. } => check_depth(operand, depth + 1),
        NodeKind::Binary { lhs, rhs, .. } => {
            check_depth(lhs, depth + 1)?;
            check_depth(rhs, depth + 1)
        }
        _ => Ok(()),
    }
}
