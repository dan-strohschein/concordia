//! The syntax tree of a Godot shader: its top-level declarations, statements and expressions,
//! each at its position.

use super::error::At;

/// A whole shader.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shader {
    /// `shader_type` (`spatial`, `canvas_item`, `particles`, `sky`, `fog`).
    pub shader_type: Option<(String, At)>,
    /// Every `render_mode` name, in order.
    pub render_modes: Vec<(String, At)>,
    /// Uniforms, in order.
    pub uniforms: Vec<Uniform>,
    /// Varyings, in order.
    pub varyings: Vec<Varying>,
    /// Global constants, in order.
    pub consts: Vec<VarDecl>,
    /// Structs, in order.
    pub structs: Vec<StructDef>,
    /// Functions (stage functions included), in order.
    pub functions: Vec<Function>,
    /// Top-level statements read but not modelled (`stencil_mode`), by keyword.
    pub other: Vec<(String, At)>,
}

impl Shader {
    /// The function named `name`.
    pub fn function(&self, name: &str) -> Option<&Function> {
        self.functions.iter().find(|f| f.name == name)
    }
}

/// A type: a name (built-in or struct) and an optional array size.
#[derive(Debug, Clone, PartialEq)]
pub struct Type {
    /// `float`, `vec3`, `sampler2D`, a struct's name...
    pub name: String,
    /// `None`: not an array; `Some(None)`: an array sized by its initializer.
    pub array: Option<Option<Box<Expr>>>,
}

impl Type {
    /// A plain (non-array) type.
    pub fn named(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            array: None,
        }
    }
}

/// Where a uniform's value lives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UniformScope {
    /// Per material (`uniform`).
    Material,
    /// Per instance (`instance uniform`).
    Instance,
    /// Project-wide (`global uniform`).
    Global,
}

/// A uniform hint: `source_color`, `hint_range(0, 1)`, `filter_nearest`...
#[derive(Debug, Clone, PartialEq)]
pub struct Hint {
    /// The hint's name.
    pub name: String,
    /// Its arguments.
    pub args: Vec<Expr>,
}

/// `uniform type name : hints = default;`
#[derive(Debug, Clone, PartialEq)]
pub struct Uniform {
    /// The name.
    pub name: String,
    /// The type.
    pub ty: Type,
    /// Material, instance or global.
    pub scope: UniformScope,
    /// The hints.
    pub hints: Vec<Hint>,
    /// The default value.
    pub default: Option<Expr>,
    /// Where.
    pub at: At,
}

impl Uniform {
    /// Whether it has hint `name`.
    pub fn has_hint(&self, name: &str) -> bool {
        self.hints.iter().any(|h| h.name == name)
    }
}

/// `varying [flat|smooth] type name;`
#[derive(Debug, Clone, PartialEq)]
pub struct Varying {
    /// The name.
    pub name: String,
    /// The type.
    pub ty: Type,
    /// Where.
    pub at: At,
}

/// A variable or constant declaration.
#[derive(Debug, Clone, PartialEq)]
pub struct VarDecl {
    /// The name.
    pub name: String,
    /// The type.
    pub ty: Type,
    /// The initializer.
    pub init: Option<Expr>,
    /// Declared `const`.
    pub constant: bool,
    /// Where.
    pub at: At,
}

/// `struct Name { type field; ... };`
#[derive(Debug, Clone, PartialEq)]
pub struct StructDef {
    /// The name.
    pub name: String,
    /// The fields, in order.
    pub fields: Vec<(Type, String)>,
    /// Where.
    pub at: At,
}

/// A parameter's direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamDir {
    /// `in` (the default).
    In,
    /// `out`.
    Out,
    /// `inout`.
    InOut,
}

/// A function parameter.
#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    /// The name.
    pub name: String,
    /// The type.
    pub ty: Type,
    /// Its direction.
    pub dir: ParamDir,
}

/// A function: `vertex`, `fragment`, `light`, or the shader's own.
#[derive(Debug, Clone, PartialEq)]
pub struct Function {
    /// The name.
    pub name: String,
    /// The return type.
    pub ret: Type,
    /// The parameters.
    pub params: Vec<Param>,
    /// The body.
    pub body: Vec<Stmt>,
    /// Where.
    pub at: At,
}

/// A statement and where it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Stmt {
    /// What it does.
    pub kind: StmtKind,
    /// Where.
    pub at: At,
}

/// Statements.
#[derive(Debug, Clone, PartialEq)]
pub enum StmtKind {
    /// `{ ... }`
    Block(Vec<Stmt>),
    /// `type a = x, b;`
    Decl(Vec<VarDecl>),
    /// An expression.
    Expr(Expr),
    /// `if (c) a else b`
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    /// `for (init; cond; step) body`
    For {
        /// The initializer.
        init: Option<Box<Stmt>>,
        /// The condition.
        cond: Option<Expr>,
        /// The step.
        step: Option<Expr>,
        /// The body.
        body: Box<Stmt>,
    },
    /// `while (c) body`
    While(Expr, Box<Stmt>),
    /// `do body while (c);`
    DoWhile(Box<Stmt>, Expr),
    /// `switch (x) { case 1: ... default: ... }`
    Switch(Expr, Vec<Case>),
    /// `break;`
    Break,
    /// `continue;`
    Continue,
    /// `return x;`
    Return(Option<Expr>),
    /// `discard;`
    Discard,
    /// `;`
    Empty,
}

/// One `case` (or `default`, without a label) and the statements after it.
#[derive(Debug, Clone, PartialEq)]
pub struct Case {
    /// The label (`None`: `default`).
    pub label: Option<Expr>,
    /// The statements.
    pub body: Vec<Stmt>,
}

/// An expression and where it is.
#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    /// What it is.
    pub kind: ExprKind,
    /// Where.
    pub at: At,
}

/// Literals.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Lit {
    /// A float.
    Float(f64),
    /// An integer (`unsigned` with a `u` suffix).
    Int(i64, bool),
    /// `true` or `false`.
    Bool(bool),
}

/// Expressions.
#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    /// A literal.
    Lit(Lit),
    /// A name: a variable, uniform, constant or built-in.
    Ident(String),
    /// `a op b`.
    Binary(&'static str, Box<Expr>, Box<Expr>),
    /// `a op= b` (`=` included).
    Assign(&'static str, Box<Expr>, Box<Expr>),
    /// A prefix operator: `-x`, `!x`, `~x`, `++x`, `--x`.
    Unary(&'static str, Box<Expr>),
    /// A postfix operator: `x++`, `x--`.
    Postfix(&'static str, Box<Expr>),
    /// `c ? a : b`.
    Ternary(Box<Expr>, Box<Expr>, Box<Expr>),
    /// A call: a function, built-in or constructor (`vec3(...)`).
    Call(String, Vec<Expr>),
    /// An array constructor: `float[3](a, b, c)`.
    ArrayCtor(Type, Vec<Expr>),
    /// `{a, b, c}` (an array initializer).
    List(Vec<Expr>),
    /// `a[i]`.
    Index(Box<Expr>, Box<Expr>),
    /// `a.field` (also swizzles).
    Field(Box<Expr>, String),
}

impl Expr {
    /// The name, when the expression is one.
    pub fn ident(&self) -> Option<&str> {
        match &self.kind {
            ExprKind::Ident(n) => Some(n),
            _ => None,
        }
    }
}
