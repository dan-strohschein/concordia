//! Constant expressions: uniform defaults, hint arguments and array sizes, evaluated from
//! literals, constructors, arithmetic and global constants.

use std::collections::BTreeMap;

use crate::shader::ast::{Expr, ExprKind, Lit, VarDecl};

/// A constant: numbers (a scalar, vector or matrix, flat) or an array of constants.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// Components, flat (matrices column by column).
    Num(Vec<f64>),
    /// Elements.
    Array(Vec<Value>),
}

impl Value {
    /// Every component, flat.
    pub fn flatten(self) -> Vec<f64> {
        match self {
            Self::Num(v) => v,
            Self::Array(items) => items.into_iter().flat_map(Self::flatten).collect(),
        }
    }
}

/// The global constants known so far.
#[derive(Debug, Clone, Default)]
pub struct ConstEnv {
    values: BTreeMap<String, Value>,
}

impl ConstEnv {
    /// The environment of `consts`, each evaluated after the ones above it (those that aren't
    /// constant are left out).
    pub fn new(consts: &[VarDecl]) -> Self {
        let mut env = Self::default();
        for c in consts {
            if let Some(v) = c.init.as_ref().and_then(|e| env.eval(e)) {
                env.values.insert(c.name.clone(), v);
            }
        }
        env
    }

    /// The value of `e`, when it is constant.
    pub fn eval(&self, e: &Expr) -> Option<Value> {
        self.eval_depth(e, 0)
    }

    /// `e` as an array length (a positive integer).
    pub fn length(&self, e: &Expr) -> Option<usize> {
        let v = self.eval(e)?.flatten();
        let n = *v.first()?;
        (v.len() == 1 && (1.0..=65536.0).contains(&n) && n.fract() == 0.0).then_some(n as usize)
    }

    fn eval_depth(&self, e: &Expr, depth: usize) -> Option<Value> {
        if depth > 64 {
            return None;
        }
        let num = |e: &Expr| match self.eval_depth(e, depth + 1)? {
            Value::Num(v) => Some(v),
            Value::Array(_) => None,
        };
        match &e.kind {
            ExprKind::Lit(Lit::Float(f)) => Some(Value::Num(vec![*f])),
            ExprKind::Lit(Lit::Int(i, _)) => Some(Value::Num(vec![*i as f64])),
            ExprKind::Lit(Lit::Bool(b)) => Some(Value::Num(vec![f64::from(u8::from(*b))])),
            ExprKind::Ident(n) => self.values.get(n).cloned().or_else(|| builtin_constant(n)),
            ExprKind::Unary("-", x) => Some(Value::Num(num(x)?.iter().map(|v| -v).collect())),
            ExprKind::Binary(op, a, b) => Some(Value::Num(arith(op, &num(a)?, &num(b)?)?)),
            ExprKind::Call(name, args) => {
                let parts = args.iter().map(num).collect::<Option<Vec<_>>>()?;
                construct(name, parts).map(Value::Num)
            }
            ExprKind::ArrayCtor(_, items) | ExprKind::List(items) => items
                .iter()
                .map(|i| self.eval_depth(i, depth + 1))
                .collect::<Option<Vec<_>>>()
                .map(Value::Array),
            _ => None,
        }
    }
}

/// Constants every shader has.
fn builtin_constant(name: &str) -> Option<Value> {
    let v = match name {
        "PI" => std::f64::consts::PI,
        "TAU" => std::f64::consts::TAU,
        "E" => std::f64::consts::E,
        _ => return None,
    };
    Some(Value::Num(vec![v]))
}

/// `a op b`, component-wise, a scalar side broadcast (matrix products aren't constant-folded).
fn arith(op: &str, a: &[f64], b: &[f64]) -> Option<Vec<f64>> {
    let n = a.len().max(b.len());
    if (a.len() != n && a.len() != 1) || (b.len() != n && b.len() != 1) {
        return None;
    }
    let at = |v: &[f64], i: usize| if v.len() == 1 { v[0] } else { v[i] };
    (0..n)
        .map(|i| {
            let (x, y) = (at(a, i), at(b, i));
            match op {
                "+" => Some(x + y),
                "-" => Some(x - y),
                "*" => Some(x * y),
                "/" if y != 0.0 => Some(x / y),
                _ => None,
            }
        })
        .collect()
}

/// A constructor's components: a scalar splats to the type's width; otherwise the arguments'
/// components in order.
fn construct(name: &str, parts: Vec<Vec<f64>>) -> Option<Vec<f64>> {
    let width = match name {
        "float" | "int" | "uint" | "bool" => 1,
        n => {
            let digit = n.chars().last()?.to_digit(10)? as usize;
            match n.trim_end_matches(char::is_numeric) {
                "vec" | "ivec" | "uvec" | "bvec" => digit,
                "mat" => digit * digit,
                _ => return None,
            }
        }
    };
    let flat: Vec<f64> = parts.into_iter().flatten().collect();
    let truncate = |v: f64| match name.starts_with('i') || name.starts_with('u') || name == "int" {
        true => v.trunc(),
        false => v,
    };
    match flat.len() {
        1 if name.starts_with("mat") => {
            let n = (width as f64).sqrt() as usize;
            Some(
                (0..width)
                    .map(|i| if i % (n + 1) == 0 { flat[0] } else { 0.0 })
                    .collect(),
            )
        }
        1 => Some(vec![truncate(flat[0]); width]),
        len if len >= width => Some(flat[..width].iter().map(|v| truncate(*v)).collect()),
        _ => None,
    }
}
