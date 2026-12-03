//! The evaluator: a typed, flat program walked without allocating.

/// A player's parameter values, as an expression reads them.
pub trait ParamValues {
    /// A float parameter's value.
    fn float(&self, name: &str) -> Option<f32>;
    /// An int parameter's value.
    fn int(&self, name: &str) -> Option<i32>;
    /// A bool parameter's value.
    fn bool(&self, name: &str) -> Option<bool>;
    /// Whether a trigger fired this tick.
    fn fired(&self, name: &str) -> bool;
}

/// Why an expression has no value this tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EvalError {
    /// An int divided by zero.
    #[error("column {column}: integer division by zero")]
    DivisionByZero {
        /// The `/`'s column.
        column: usize,
    },
    /// A parameter had no value.
    #[error("column {column}: the parameter has no value")]
    MissingParameter {
        /// The parameter's column.
        column: usize,
    },
}

/// A type-checked expression, ready to evaluate: one arena per type, operands by index.
#[derive(Debug, Clone, PartialEq)]
pub struct CheckedExpr {
    pub(super) bools: Vec<BoolOp>,
    pub(super) ints: Vec<IntOp>,
    pub(super) floats: Vec<FloatOp>,
    /// The root, in `bools`.
    pub(super) root: Id,
}

/// An index into one of [`CheckedExpr`]'s arenas.
pub(super) type Id = u32;

/// A parameter read: its name and column.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Param {
    pub(super) name: Box<str>,
    pub(super) column: usize,
}

/// Comparison operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Cmp {
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
}

/// Arithmetic operators.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Arith {
    Add,
    Sub,
    Mul,
    Div,
}

/// A bool-valued operation.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum BoolOp {
    Lit(bool),
    Param(Param),
    Trigger(Box<str>),
    Not(Id),
    And(Id, Id),
    Or(Id, Id),
    /// `==` / `!=` over two bools.
    Bools(Cmp, Id, Id),
    Ints(Cmp, Id, Id),
    Floats(Cmp, Id, Id),
}

/// An int-valued operation (wrapping).
#[derive(Debug, Clone, PartialEq)]
pub(super) enum IntOp {
    Lit(i32),
    Param(Param),
    Neg(Id),
    /// The operator, its operands and its column (for division by zero).
    Arith(Arith, Id, Id, usize),
}

/// A float-valued operation (IEEE f32).
#[derive(Debug, Clone, PartialEq)]
pub(super) enum FloatOp {
    Lit(f32),
    Param(Param),
    /// An int promoted to f32.
    FromInt(Id),
    Neg(Id),
    Arith(Arith, Id, Id),
}

impl CheckedExpr {
    /// Evaluates against parameter values; `&&` and `||` short-circuit.
    pub fn eval(&self, values: &impl ParamValues) -> Result<bool, EvalError> {
        self.bool_at(self.root, values)
    }

    fn bool_at(&self, id: Id, v: &impl ParamValues) -> Result<bool, EvalError> {
        Ok(match &self.bools[id as usize] {
            BoolOp::Lit(b) => *b,
            BoolOp::Param(p) => read(p, v.bool(&p.name))?,
            BoolOp::Trigger(name) => v.fired(name),
            BoolOp::Not(a) => !self.bool_at(*a, v)?,
            BoolOp::And(a, b) => self.bool_at(*a, v)? && self.bool_at(*b, v)?,
            BoolOp::Or(a, b) => self.bool_at(*a, v)? || self.bool_at(*b, v)?,
            BoolOp::Bools(cmp, a, b) => compare(*cmp, self.bool_at(*a, v)?, self.bool_at(*b, v)?),
            BoolOp::Ints(cmp, a, b) => compare(*cmp, self.int_at(*a, v)?, self.int_at(*b, v)?),
            BoolOp::Floats(cmp, a, b) => {
                compare(*cmp, self.float_at(*a, v)?, self.float_at(*b, v)?)
            }
        })
    }

    fn int_at(&self, id: Id, v: &impl ParamValues) -> Result<i32, EvalError> {
        Ok(match &self.ints[id as usize] {
            IntOp::Lit(i) => *i,
            IntOp::Param(p) => read(p, v.int(&p.name))?,
            IntOp::Neg(a) => self.int_at(*a, v)?.wrapping_neg(),
            IntOp::Arith(op, a, b, column) => {
                let (a, b) = (self.int_at(*a, v)?, self.int_at(*b, v)?);
                match op {
                    Arith::Add => a.wrapping_add(b),
                    Arith::Sub => a.wrapping_sub(b),
                    Arith::Mul => a.wrapping_mul(b),
                    Arith::Div if b == 0 => {
                        return Err(EvalError::DivisionByZero { column: *column });
                    }
                    Arith::Div => a.wrapping_div(b),
                }
            }
        })
    }

    fn float_at(&self, id: Id, v: &impl ParamValues) -> Result<f32, EvalError> {
        Ok(match &self.floats[id as usize] {
            FloatOp::Lit(f) => *f,
            FloatOp::Param(p) => read(p, v.float(&p.name))?,
            FloatOp::FromInt(a) => self.int_at(*a, v)? as f32,
            FloatOp::Neg(a) => -self.float_at(*a, v)?,
            FloatOp::Arith(op, a, b) => {
                let (a, b) = (self.float_at(*a, v)?, self.float_at(*b, v)?);
                match op {
                    Arith::Add => a + b,
                    Arith::Sub => a - b,
                    Arith::Mul => a * b,
                    Arith::Div => a / b,
                }
            }
        })
    }
}

fn read<T>(param: &Param, value: Option<T>) -> Result<T, EvalError> {
    value.ok_or(EvalError::MissingParameter {
        column: param.column,
    })
}

fn compare<T: PartialOrd>(cmp: Cmp, a: T, b: T) -> bool {
    match cmp {
        Cmp::Eq => a == b,
        Cmp::Ne => a != b,
        Cmp::Lt => a < b,
        Cmp::Le => a <= b,
        Cmp::Gt => a > b,
        Cmp::Ge => a >= b,
    }
}
