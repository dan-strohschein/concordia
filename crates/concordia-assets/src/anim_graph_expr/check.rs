//! The type checker: resolves parameters, applies ADR-0280's type rules and lowers the tree to a
//! [`CheckedExpr`].

use std::collections::BTreeMap;

use concordia_core::suggest::did_you_mean;

use super::eval::{Arith, BoolOp, Cmp, FloatOp, Id, IntOp, Param};
use super::{BinaryOp, CheckedExpr, ExprError, ExprErrorKind, Node, NodeKind, UnaryOp};
use crate::anim_graph::Parameter;

/// Checks `root` against `params` and lowers it; the result must be bool.
pub(super) fn check(
    root: &Node,
    params: &BTreeMap<String, Parameter>,
) -> Result<CheckedExpr, ExprError> {
    let mut lower = Lower {
        params,
        out: CheckedExpr {
            bools: Vec::new(),
            ints: Vec::new(),
            floats: Vec::new(),
            root: 0,
        },
    };
    match lower.node(root)? {
        Value::Bool(id) => {
            lower.out.root = id;
            Ok(lower.out)
        }
        other => Err(ExprError::new(
            1,
            ExprErrorKind::Type,
            format!(
                "the expression is {}; a transition needs a bool (compare it, e.g. `x > 0`)",
                other.ty().article()
            ),
        )),
    }
}

/// A static type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ty {
    Bool,
    Int,
    Float,
}

impl Ty {
    fn article(self) -> &'static str {
        match self {
            Self::Bool => "a bool",
            Self::Int => "an int",
            Self::Float => "a float",
        }
    }
}

/// A lowered sub-expression: its type and its index in that type's arena.
#[derive(Debug, Clone, Copy)]
enum Value {
    Bool(Id),
    Int(Id),
    Float(Id),
}

impl Value {
    fn ty(self) -> Ty {
        match self {
            Self::Bool(_) => Ty::Bool,
            Self::Int(_) => Ty::Int,
            Self::Float(_) => Ty::Float,
        }
    }
}

/// The parameters and the program being built.
struct Lower<'a> {
    params: &'a BTreeMap<String, Parameter>,
    out: CheckedExpr,
}

fn push<T>(arena: &mut Vec<T>, op: T) -> Id {
    arena.push(op);
    debug_assert!(arena.len() <= Id::MAX as usize, "bounded by MAX_CHARS");
    (arena.len() - 1) as Id
}

fn type_error(column: usize, message: String) -> ExprError {
    ExprError::new(column, ExprErrorKind::Type, message)
}

impl Lower<'_> {
    fn node(&mut self, node: &Node) -> Result<Value, ExprError> {
        match &node.kind {
            NodeKind::Bool(b) => Ok(Value::Bool(push(&mut self.out.bools, BoolOp::Lit(*b)))),
            NodeKind::Int(i) => Ok(Value::Int(push(&mut self.out.ints, IntOp::Lit(*i)))),
            NodeKind::Float(f) => Ok(Value::Float(push(&mut self.out.floats, FloatOp::Lit(*f)))),
            NodeKind::Param(name) => self.param(name, node.column),
            NodeKind::Unary { op, operand } => {
                let value = self.node(operand)?;
                self.unary(*op, value, node.column)
            }
            NodeKind::Binary { op, lhs, rhs } => {
                let (a, b) = (self.node(lhs)?, self.node(rhs)?);
                self.binary(*op, a, b, node.column)
            }
        }
    }

    /// A parameter read, typed by its declaration.
    fn param(&mut self, name: &str, column: usize) -> Result<Value, ExprError> {
        let Some(param) = self.params.get(name) else {
            return Err(self.unknown(name, column));
        };
        let read = Param {
            name: name.into(),
            column,
        };
        Ok(match param {
            Parameter::Float(_) => Value::Float(push(&mut self.out.floats, FloatOp::Param(read))),
            Parameter::Int(_) => Value::Int(push(&mut self.out.ints, IntOp::Param(read))),
            Parameter::Bool(_) => Value::Bool(push(&mut self.out.bools, BoolOp::Param(read))),
            Parameter::Trigger => {
                Value::Bool(push(&mut self.out.bools, BoolOp::Trigger(read.name)))
            }
        })
    }

    /// An unknown parameter, with the nearest names or the known ones.
    fn unknown(&self, name: &str, column: usize) -> ExprError {
        let names = self.params.keys().map(String::as_str);
        let near = did_you_mean(name, names.clone());
        let hint = if let Some(best) = near.first() {
            format!("did you mean `{best}`?")
        } else if self.params.is_empty() {
            "the graph has no parameters".to_owned()
        } else {
            format!("parameters: {}", names.collect::<Vec<_>>().join(", "))
        };
        ExprError::new(
            column,
            ExprErrorKind::UnknownParameter,
            format!("unknown parameter `{name}`; {hint}"),
        )
    }

    fn unary(&mut self, op: UnaryOp, value: Value, column: usize) -> Result<Value, ExprError> {
        match (op, value) {
            (UnaryOp::Not, Value::Bool(a)) => {
                Ok(Value::Bool(push(&mut self.out.bools, BoolOp::Not(a))))
            }
            (UnaryOp::Neg, Value::Int(a)) => {
                Ok(Value::Int(push(&mut self.out.ints, IntOp::Neg(a))))
            }
            (UnaryOp::Neg, Value::Float(a)) => {
                Ok(Value::Float(push(&mut self.out.floats, FloatOp::Neg(a))))
            }
            (UnaryOp::Not, v) => Err(type_error(
                column,
                format!("`!` needs a bool, but its operand is {}", v.ty().article()),
            )),
            (UnaryOp::Neg, v) => Err(type_error(
                column,
                format!(
                    "`-` needs a number, but its operand is {}",
                    v.ty().article()
                ),
            )),
        }
    }

    fn binary(
        &mut self,
        op: BinaryOp,
        a: Value,
        b: Value,
        column: usize,
    ) -> Result<Value, ExprError> {
        match op {
            BinaryOp::And | BinaryOp::Or => self.logic(op, a, b, column),
            BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div => {
                self.arith(op, a, b, column)
            }
            BinaryOp::Eq
            | BinaryOp::Ne
            | BinaryOp::Lt
            | BinaryOp::Le
            | BinaryOp::Gt
            | BinaryOp::Ge => self.compare(op, a, b, column),
        }
    }

    /// `&&` and `||`: both sides bool.
    fn logic(
        &mut self,
        op: BinaryOp,
        a: Value,
        b: Value,
        column: usize,
    ) -> Result<Value, ExprError> {
        let (Value::Bool(a), Value::Bool(b)) = (a, b) else {
            return Err(operand_error(op, "bools", |t| t == Ty::Bool, a, b, column));
        };
        let op = if op == BinaryOp::And {
            BoolOp::And(a, b)
        } else {
            BoolOp::Or(a, b)
        };
        Ok(Value::Bool(push(&mut self.out.bools, op)))
    }

    /// `+ - * /`: numbers; int with int stays int, anything with a float is float.
    fn arith(
        &mut self,
        op: BinaryOp,
        a: Value,
        b: Value,
        column: usize,
    ) -> Result<Value, ExprError> {
        let arith = match op {
            BinaryOp::Add => Arith::Add,
            BinaryOp::Sub => Arith::Sub,
            BinaryOp::Mul => Arith::Mul,
            _ => Arith::Div,
        };
        match self.numbers(op, a, b, column)? {
            Numbers::Ints(a, b) => Ok(Value::Int(push(
                &mut self.out.ints,
                IntOp::Arith(arith, a, b, column),
            ))),
            Numbers::Floats(a, b) => Ok(Value::Float(push(
                &mut self.out.floats,
                FloatOp::Arith(arith, a, b),
            ))),
        }
    }

    /// Comparisons: numbers (promoted alike), or two bools for `==` and `!=`.
    fn compare(
        &mut self,
        op: BinaryOp,
        a: Value,
        b: Value,
        column: usize,
    ) -> Result<Value, ExprError> {
        let cmp = match op {
            BinaryOp::Eq => Cmp::Eq,
            BinaryOp::Ne => Cmp::Ne,
            BinaryOp::Lt => Cmp::Lt,
            BinaryOp::Le => Cmp::Le,
            BinaryOp::Gt => Cmp::Gt,
            _ => Cmp::Ge,
        };
        let lowered = match (a, b) {
            (Value::Bool(a), Value::Bool(b)) if matches!(cmp, Cmp::Eq | Cmp::Ne) => {
                BoolOp::Bools(cmp, a, b)
            }
            (Value::Bool(_), _) | (_, Value::Bool(_)) if matches!(cmp, Cmp::Eq | Cmp::Ne) => {
                return Err(type_error(
                    column,
                    format!(
                        "`{}` compares {} with {}; both sides must be bools or both numbers",
                        op.symbol(),
                        a.ty().article(),
                        b.ty().article()
                    ),
                ));
            }
            _ => match self.numbers(op, a, b, column)? {
                Numbers::Ints(a, b) => BoolOp::Ints(cmp, a, b),
                Numbers::Floats(a, b) => BoolOp::Floats(cmp, a, b),
            },
        };
        Ok(Value::Bool(push(&mut self.out.bools, lowered)))
    }

    /// Two numbers as ints, or both as floats (an int beside a float is promoted).
    fn numbers(
        &mut self,
        op: BinaryOp,
        a: Value,
        b: Value,
        column: usize,
    ) -> Result<Numbers, ExprError> {
        match (Num::of(a), Num::of(b)) {
            (Some(Num::Int(a)), Some(Num::Int(b))) => Ok(Numbers::Ints(a, b)),
            (Some(x), Some(y)) => Ok(Numbers::Floats(self.float(x), self.float(y))),
            _ => Err(operand_error(
                op,
                "numbers",
                |t| t != Ty::Bool,
                a,
                b,
                column,
            )),
        }
    }

    /// A number as a float, promoting an int.
    fn float(&mut self, num: Num) -> Id {
        match num {
            Num::Float(id) => id,
            Num::Int(id) => push(&mut self.out.floats, FloatOp::FromInt(id)),
        }
    }
}

/// A numeric [`Value`].
#[derive(Debug, Clone, Copy)]
enum Num {
    Int(Id),
    Float(Id),
}

impl Num {
    fn of(value: Value) -> Option<Self> {
        match value {
            Value::Int(id) => Some(Self::Int(id)),
            Value::Float(id) => Some(Self::Float(id)),
            Value::Bool(_) => None,
        }
    }
}

/// Two operands of one numeric type.
enum Numbers {
    Ints(Id, Id),
    Floats(Id, Id),
}

/// `op` needs operands whose type `fits`; names the first that doesn't.
fn operand_error(
    op: BinaryOp,
    needs: &str,
    fits: fn(Ty) -> bool,
    a: Value,
    b: Value,
    column: usize,
) -> ExprError {
    let (side, value) = if fits(a.ty()) {
        ("right", b)
    } else {
        ("left", a)
    };
    type_error(
        column,
        format!(
            "`{}` needs {needs}, but its {side} operand is {}",
            op.symbol(),
            value.ty().article()
        ),
    )
}
