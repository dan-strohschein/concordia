//! A recursive-descent parser for Godot's shading language (after preprocessing): top-level
//! declarations, statements and C-precedence expressions. Nesting is capped, so hostile input
//! can't overflow the stack.

use std::collections::BTreeSet;

use super::ast::{
    Case, Expr, ExprKind, Function, Hint, Lit, Param, ParamDir, Shader, Stmt, StmtKind, StructDef,
    Type, Uniform, UniformScope, VarDecl, Varying,
};
use super::error::{At, ShaderProblem};
use super::lexer::{Tok, Token};

/// How deep statements and expressions may nest.
const MAX_DEPTH: usize = 64;

/// The built-in type names.
pub const BUILTIN_TYPES: [&str; 35] = [
    "void",
    "bool",
    "bvec2",
    "bvec3",
    "bvec4",
    "int",
    "ivec2",
    "ivec3",
    "ivec4",
    "uint",
    "uvec2",
    "uvec3",
    "uvec4",
    "float",
    "vec2",
    "vec3",
    "vec4",
    "mat2",
    "mat3",
    "mat4",
    "sampler2D",
    "isampler2D",
    "usampler2D",
    "sampler2DArray",
    "isampler2DArray",
    "usampler2DArray",
    "sampler3D",
    "isampler3D",
    "usampler3D",
    "samplerCube",
    "samplerCubeArray",
    "samplerExternalOES",
    "mat2x2",
    "mat3x3",
    "mat4x4",
];

/// Precision qualifiers, read and dropped.
const PRECISIONS: [&str; 3] = ["lowp", "mediump", "highp"];

/// Assignment operators.
const ASSIGN: [&str; 11] = [
    "=", "+=", "-=", "*=", "/=", "%=", "<<=", ">>=", "&=", "|=", "^=",
];

/// Binary operators by precedence, loosest first.
const LEVELS: [&[&str]; 10] = [
    &["||"],
    &["^^"],
    &["&&"],
    &["|"],
    &["^"],
    &["&"],
    &["==", "!="],
    &["<", ">", "<=", ">="],
    &["<<", ">>"],
    &["+", "-"],
];

/// Parses preprocessed `tokens` into a shader.
pub fn parse(tokens: &[Token]) -> Result<Shader, ShaderProblem> {
    let mut p = Parser {
        tokens,
        pos: 0,
        structs: BTreeSet::new(),
        depth: 0,
    };
    let mut shader = Shader::default();
    while p.pos < tokens.len() {
        p.top_level(&mut shader)?;
    }
    Ok(shader)
}

struct Parser<'t> {
    tokens: &'t [Token],
    pos: usize,
    structs: BTreeSet<String>,
    depth: usize,
}

impl Parser<'_> {
    fn at(&self) -> At {
        self.tokens
            .get(self.pos)
            .or_else(|| self.tokens.last())
            .map_or_else(At::default, |t| t.at)
    }

    fn fail<T>(&self, message: impl Into<String>) -> Result<T, ShaderProblem> {
        Err(ShaderProblem::new(self.at(), message))
    }

    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.pos)
    }

    fn peek_at(&self, k: usize) -> Option<&Token> {
        self.tokens.get(self.pos + k)
    }

    fn peek_is(&self, p: &str) -> bool {
        self.peek().is_some_and(|t| t.is(p))
    }

    fn peek_ident(&self) -> Option<&str> {
        self.peek().and_then(Token::ident)
    }

    fn eat(&mut self, p: &str) -> bool {
        let yes = self.peek_is(p);
        self.pos += usize::from(yes);
        yes
    }

    fn eat_word(&mut self, w: &str) -> bool {
        let yes = self.peek_ident() == Some(w);
        self.pos += usize::from(yes);
        yes
    }

    fn expect(&mut self, p: &str) -> Result<(), ShaderProblem> {
        match self.eat(p) {
            true => Ok(()),
            false => self.fail(format!("expected `{p}`, found {}", self.describe())),
        }
    }

    fn describe(&self) -> String {
        match self.peek().map(|t| &t.tok) {
            None => "the end of the shader".to_owned(),
            Some(Tok::Ident(s)) => format!("`{s}`"),
            Some(Tok::Punct(p)) => format!("`{p}`"),
            Some(Tok::Float(f)) => format!("`{f}`"),
            Some(Tok::Int { value, .. }) => format!("`{value}`"),
            Some(Tok::Str(s)) => format!("\"{s}\""),
        }
    }

    fn name(&mut self) -> Result<String, ShaderProblem> {
        match self.peek_ident() {
            Some(n) => {
                let n = n.to_owned();
                self.pos += 1;
                Ok(n)
            }
            None => self.fail(format!("expected a name, found {}", self.describe())),
        }
    }

    fn enter(&mut self) -> Result<(), ShaderProblem> {
        self.depth += 1;
        match self.depth > MAX_DEPTH {
            true => self.fail("nested too deeply"),
            false => Ok(()),
        }
    }

    fn is_type(&self, name: &str) -> bool {
        BUILTIN_TYPES.contains(&name) || self.structs.contains(name)
    }

    fn skip_precision(&mut self) {
        while self.peek_ident().is_some_and(|w| PRECISIONS.contains(&w)) {
            self.pos += 1;
        }
    }

    /// A type name with an optional `[n]` suffix.
    fn ty(&mut self) -> Result<Type, ShaderProblem> {
        self.skip_precision();
        let name = self.name()?;
        if !self.is_type(&name) {
            return self.fail_at_prev(format!("`{name}` is not a type"));
        }
        let mut ty = Type::named(name);
        if self.peek_is("[") {
            ty.array = Some(self.array_size()?);
        }
        Ok(ty)
    }

    fn fail_at_prev<T>(&self, message: String) -> Result<T, ShaderProblem> {
        let at = self.tokens.get(self.pos.saturating_sub(1)).map(|t| t.at);
        Err(ShaderProblem::new(at.unwrap_or_default(), message))
    }

    /// `[n]` or `[]`.
    fn array_size(&mut self) -> Result<Option<Box<Expr>>, ShaderProblem> {
        self.expect("[")?;
        if self.eat("]") {
            return Ok(None);
        }
        let n = self.expr()?;
        self.expect("]")?;
        Ok(Some(Box::new(n)))
    }

    fn top_level(&mut self, shader: &mut Shader) -> Result<(), ShaderProblem> {
        let at = self.at();
        if self.eat(";") {
            return Ok(());
        }
        let word = self.peek_ident().unwrap_or_default().to_owned();
        match word.as_str() {
            "shader_type" => {
                self.pos += 1;
                shader.shader_type = Some((self.name()?, at));
                self.expect(";")
            }
            "render_mode" => {
                self.pos += 1;
                loop {
                    let mode_at = self.at();
                    shader.render_modes.push((self.name()?, mode_at));
                    if !self.eat(",") {
                        break;
                    }
                }
                self.expect(";")
            }
            "stencil_mode" => {
                self.pos += 1;
                shader.other.push((word, at));
                self.skip_to(";")
            }
            "group_uniforms" => {
                self.pos += 1;
                self.skip_to(";")
            }
            "uniform" | "instance" | "global" => {
                let u = self.uniform()?;
                shader.uniforms.push(u);
                Ok(())
            }
            "varying" => {
                let v = self.varying()?;
                shader.varyings.push(v);
                Ok(())
            }
            "const" => {
                self.pos += 1;
                let decls = self.declaration(true)?;
                shader.consts.extend(decls);
                self.expect(";")
            }
            "struct" => {
                let s = self.structure()?;
                self.structs.insert(s.name.clone());
                shader.structs.push(s);
                Ok(())
            }
            _ => {
                let f = self.function()?;
                shader.functions.push(f);
                Ok(())
            }
        }
    }

    fn skip_to(&mut self, p: &str) -> Result<(), ShaderProblem> {
        while let Some(t) = self.peek() {
            let found = t.is(p);
            self.pos += 1;
            if found {
                return Ok(());
            }
        }
        self.fail(format!("expected `{p}`"))
    }

    fn uniform(&mut self) -> Result<Uniform, ShaderProblem> {
        let at = self.at();
        let scope = match self.name()?.as_str() {
            "instance" => UniformScope::Instance,
            "global" => UniformScope::Global,
            _ => UniformScope::Material,
        };
        if scope != UniformScope::Material && !self.eat_word("uniform") {
            return self.fail("expected `uniform`");
        }
        let mut ty = self.ty()?;
        let name = self.name()?;
        if self.peek_is("[") {
            ty.array = Some(self.array_size()?);
        }
        let mut hints = Vec::new();
        if self.eat(":") {
            loop {
                let hint = self.name()?;
                let args = match self.peek_is("(") {
                    true => self.hint_args()?,
                    false => Vec::new(),
                };
                hints.push(Hint { name: hint, args });
                if !self.eat(",") {
                    break;
                }
            }
        }
        let default = match self.eat("=") {
            true => Some(self.ternary()?),
            false => None,
        };
        self.expect(";")?;
        Ok(Uniform {
            name,
            ty,
            scope,
            hints,
            default,
            at,
        })
    }

    fn varying(&mut self) -> Result<Varying, ShaderProblem> {
        let at = self.at();
        self.pos += 1;
        while self
            .peek_ident()
            .is_some_and(|w| matches!(w, "flat" | "smooth"))
        {
            self.pos += 1;
        }
        let mut ty = self.ty()?;
        let name = self.name()?;
        if self.peek_is("[") {
            ty.array = Some(self.array_size()?);
        }
        self.expect(";")?;
        Ok(Varying { name, ty, at })
    }

    fn structure(&mut self) -> Result<StructDef, ShaderProblem> {
        let at = self.at();
        self.pos += 1;
        let name = self.name()?;
        self.expect("{")?;
        let mut fields = Vec::new();
        while !self.eat("}") {
            let ty = self.ty()?;
            loop {
                let mut field_ty = ty.clone();
                let field = self.name()?;
                if self.peek_is("[") {
                    field_ty.array = Some(self.array_size()?);
                }
                fields.push((field_ty, field));
                if !self.eat(",") {
                    break;
                }
            }
            self.expect(";")?;
        }
        self.expect(";")?;
        Ok(StructDef { name, fields, at })
    }

    fn function(&mut self) -> Result<Function, ShaderProblem> {
        let at = self.at();
        let ret = self.ty()?;
        let name = self.name()?;
        self.expect("(")?;
        let mut params = Vec::new();
        if !self.eat(")") {
            loop {
                params.push(self.param()?);
                if !self.eat(",") {
                    break;
                }
            }
            self.expect(")")?;
        }
        let body = self.block()?;
        Ok(Function {
            name,
            ret,
            params,
            body,
            at,
        })
    }

    fn param(&mut self) -> Result<Param, ShaderProblem> {
        self.eat_word("const");
        let dir = match self.peek_ident() {
            Some("in") => ParamDir::In,
            Some("out") => ParamDir::Out,
            Some("inout") => ParamDir::InOut,
            _ => {
                return self.param_rest(ParamDir::In);
            }
        };
        self.pos += 1;
        self.param_rest(dir)
    }

    fn param_rest(&mut self, dir: ParamDir) -> Result<Param, ShaderProblem> {
        let mut ty = self.ty()?;
        let name = self.name()?;
        if self.peek_is("[") {
            ty.array = Some(self.array_size()?);
        }
        Ok(Param { name, ty, dir })
    }

    fn block(&mut self) -> Result<Vec<Stmt>, ShaderProblem> {
        self.expect("{")?;
        let mut out = Vec::new();
        while !self.eat("}") {
            if self.peek().is_none() {
                return self.fail("expected `}`");
            }
            out.push(self.stmt()?);
        }
        Ok(out)
    }

    fn stmt(&mut self) -> Result<Stmt, ShaderProblem> {
        self.enter()?;
        let s = self.stmt_inner();
        self.depth -= 1;
        s
    }

    fn stmt_inner(&mut self) -> Result<Stmt, ShaderProblem> {
        let at = self.at();
        let stmt = |kind| Ok(Stmt { kind, at });
        if self.peek_is("{") {
            return stmt(StmtKind::Block(self.block()?));
        }
        if self.eat(";") {
            return stmt(StmtKind::Empty);
        }
        let word = self.peek_ident().unwrap_or_default().to_owned();
        match word.as_str() {
            "if" => {
                self.pos += 1;
                let cond = self.paren()?;
                let then = Box::new(self.stmt()?);
                let other = match self.eat_word("else") {
                    true => Some(Box::new(self.stmt()?)),
                    false => None,
                };
                stmt(StmtKind::If(cond, then, other))
            }
            "for" => self.for_loop(at),
            "while" => {
                self.pos += 1;
                let cond = self.paren()?;
                stmt(StmtKind::While(cond, Box::new(self.stmt()?)))
            }
            "do" => {
                self.pos += 1;
                let body = Box::new(self.stmt()?);
                if !self.eat_word("while") {
                    return self.fail("expected `while`");
                }
                let cond = self.paren()?;
                self.expect(";")?;
                stmt(StmtKind::DoWhile(body, cond))
            }
            "switch" => self.switch(at),
            "break" | "continue" | "discard" => {
                self.pos += 1;
                self.expect(";")?;
                stmt(match word.as_str() {
                    "break" => StmtKind::Break,
                    "continue" => StmtKind::Continue,
                    _ => StmtKind::Discard,
                })
            }
            "return" => {
                self.pos += 1;
                let value = match self.peek_is(";") {
                    true => None,
                    false => Some(self.expr()?),
                };
                self.expect(";")?;
                stmt(StmtKind::Return(value))
            }
            _ => {
                let s = self.simple()?;
                self.expect(";")?;
                Ok(s)
            }
        }
    }

    /// A declaration or an expression (no `;`).
    fn simple(&mut self) -> Result<Stmt, ShaderProblem> {
        let at = self.at();
        if self.eat_word("const") {
            let decls = self.declaration(true)?;
            return Ok(Stmt {
                kind: StmtKind::Decl(decls),
                at,
            });
        }
        if self.starts_declaration() {
            let decls = self.declaration(false)?;
            return Ok(Stmt {
                kind: StmtKind::Decl(decls),
                at,
            });
        }
        Ok(Stmt {
            kind: StmtKind::Expr(self.expr()?),
            at,
        })
    }

    /// Whether a declaration starts here: `[precision] Type name` or `Type[n] name`.
    fn starts_declaration(&self) -> bool {
        let mut k = 0;
        while self
            .peek_at(k)
            .and_then(Token::ident)
            .is_some_and(|w| PRECISIONS.contains(&w))
        {
            k += 1;
        }
        let Some(name) = self.peek_at(k).and_then(Token::ident) else {
            return false;
        };
        if !self.is_type(name) {
            return false;
        }
        match self.peek_at(k + 1) {
            Some(t) if t.ident().is_some() => true,
            Some(t) if t.is("[") => {
                let mut j = k + 2;
                let mut depth = 1;
                while let Some(t) = self.peek_at(j) {
                    if t.is("[") {
                        depth += 1;
                    } else if t.is("]") {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    j += 1;
                }
                self.peek_at(j + 1).and_then(Token::ident).is_some()
            }
            _ => false,
        }
    }

    /// `Type a [= x], b[n] [= y]` (no `;`).
    fn declaration(&mut self, constant: bool) -> Result<Vec<VarDecl>, ShaderProblem> {
        let ty = self.ty()?;
        let mut out = Vec::new();
        loop {
            let at = self.at();
            let name = self.name()?;
            let mut var_ty = ty.clone();
            if self.peek_is("[") {
                var_ty.array = Some(self.array_size()?);
            }
            let init = match self.eat("=") {
                true => Some(self.initializer()?),
                false => None,
            };
            out.push(VarDecl {
                name,
                ty: var_ty,
                init,
                constant,
                at,
            });
            if !self.eat(",") {
                return Ok(out);
            }
        }
    }

    /// An initializer: an expression or `{a, b}`.
    fn initializer(&mut self) -> Result<Expr, ShaderProblem> {
        let at = self.at();
        if !self.eat("{") {
            return self.ternary();
        }
        let mut items = Vec::new();
        while !self.eat("}") {
            items.push(self.initializer()?);
            if !self.eat(",") {
                self.expect("}")?;
                break;
            }
        }
        Ok(Expr {
            kind: ExprKind::List(items),
            at,
        })
    }

    fn paren(&mut self) -> Result<Expr, ShaderProblem> {
        self.expect("(")?;
        let e = self.expr()?;
        self.expect(")")?;
        Ok(e)
    }

    fn for_loop(&mut self, at: At) -> Result<Stmt, ShaderProblem> {
        self.pos += 1;
        self.expect("(")?;
        let init = match self.eat(";") {
            true => None,
            false => {
                let s = self.simple()?;
                self.expect(";")?;
                Some(Box::new(s))
            }
        };
        let cond = match self.peek_is(";") {
            true => None,
            false => Some(self.expr()?),
        };
        self.expect(";")?;
        let step = match self.peek_is(")") {
            true => None,
            false => Some(self.expr()?),
        };
        self.expect(")")?;
        let body = Box::new(self.stmt()?);
        Ok(Stmt {
            kind: StmtKind::For {
                init,
                cond,
                step,
                body,
            },
            at,
        })
    }

    fn switch(&mut self, at: At) -> Result<Stmt, ShaderProblem> {
        self.pos += 1;
        let subject = self.paren()?;
        self.expect("{")?;
        let mut cases: Vec<Case> = Vec::new();
        while !self.eat("}") {
            if self.eat_word("case") {
                let label = self.ternary()?;
                self.expect(":")?;
                cases.push(Case {
                    label: Some(label),
                    body: Vec::new(),
                });
            } else if self.eat_word("default") {
                self.expect(":")?;
                cases.push(Case {
                    label: None,
                    body: Vec::new(),
                });
            } else {
                let s = self.stmt()?;
                match cases.last_mut() {
                    Some(c) => c.body.push(s),
                    None => return self.fail("a statement before the first `case`"),
                }
            }
        }
        Ok(Stmt {
            kind: StmtKind::Switch(subject, cases),
            at,
        })
    }

    /// An expression, the comma operator excluded.
    fn expr(&mut self) -> Result<Expr, ShaderProblem> {
        self.enter()?;
        let e = self.assignment();
        self.depth -= 1;
        e
    }

    fn assignment(&mut self) -> Result<Expr, ShaderProblem> {
        let left = self.ternary()?;
        let op = ASSIGN.into_iter().find(|op| self.peek_is(op));
        let Some(op) = op else { return Ok(left) };
        self.pos += 1;
        let right = self.expr()?;
        let at = left.at;
        Ok(Expr {
            kind: ExprKind::Assign(op, Box::new(left), Box::new(right)),
            at,
        })
    }

    fn ternary(&mut self) -> Result<Expr, ShaderProblem> {
        let cond = self.binary(0)?;
        if !self.eat("?") {
            return Ok(cond);
        }
        self.enter()?;
        let a = self.assignment()?;
        self.expect(":")?;
        let b = self.assignment()?;
        self.depth -= 1;
        let at = cond.at;
        Ok(Expr {
            kind: ExprKind::Ternary(Box::new(cond), Box::new(a), Box::new(b)),
            at,
        })
    }

    /// Binary operators from precedence `level` (beyond the table: `*`, `/`, `%`).
    fn binary(&mut self, level: usize) -> Result<Expr, ShaderProblem> {
        let ops: &[&'static str] = LEVELS.get(level).copied().unwrap_or(&["*", "/", "%"]);
        let next = |p: &mut Self| match level < LEVELS.len() {
            true => p.binary(level + 1),
            false => p.unary(),
        };
        let mut left = next(self)?;
        // Each chained operator nests the tree one level deeper, so it counts against the depth
        // (a long `a + b + ...` would otherwise overflow whatever walks the tree).
        let depth = self.depth;
        let result = loop {
            let Some(op) = ops.iter().copied().find(|op| self.peek_is(op)) else {
                break Ok(left);
            };
            self.pos += 1;
            if let Err(e) = self.enter() {
                break Err(e);
            }
            let right = match next(self) {
                Ok(r) => r,
                Err(e) => break Err(e),
            };
            let at = left.at;
            left = Expr {
                kind: ExprKind::Binary(op, Box::new(left), Box::new(right)),
                at,
            };
        };
        self.depth = depth;
        result
    }

    fn unary(&mut self) -> Result<Expr, ShaderProblem> {
        let at = self.at();
        let op = ["++", "--", "+", "-", "!", "~"]
            .into_iter()
            .find(|op| self.peek_is(op));
        let Some(op) = op else {
            return self.postfix();
        };
        self.pos += 1;
        self.enter()?;
        let e = self.unary()?;
        self.depth -= 1;
        if op == "+" {
            return Ok(e);
        }
        Ok(Expr {
            kind: ExprKind::Unary(op, Box::new(e)),
            at,
        })
    }

    fn postfix(&mut self) -> Result<Expr, ShaderProblem> {
        let mut e = self.primary()?;
        loop {
            let at = e.at;
            if self.eat("[") {
                let i = self.expr()?;
                self.expect("]")?;
                e = Expr {
                    kind: ExprKind::Index(Box::new(e), Box::new(i)),
                    at,
                };
            } else if self.eat(".") {
                let mut field = self.name()?;
                if field == "length" && self.peek_is("(") {
                    self.expect("(")?;
                    self.expect(")")?;
                    field = "length()".to_owned();
                }
                e = Expr {
                    kind: ExprKind::Field(Box::new(e), field),
                    at,
                };
            } else if let Some(op) = ["++", "--"].into_iter().find(|op| self.peek_is(op)) {
                self.pos += 1;
                e = Expr {
                    kind: ExprKind::Postfix(op, Box::new(e)),
                    at,
                };
            } else {
                return Ok(e);
            }
        }
    }

    /// A hint's arguments; strings (`hint_enum`'s names) are skipped.
    fn hint_args(&mut self) -> Result<Vec<Expr>, ShaderProblem> {
        self.expect("(")?;
        let mut args = Vec::new();
        while !self.eat(")") {
            match self.peek().map(|t| &t.tok) {
                Some(Tok::Str(_)) => self.pos += 1,
                _ => args.push(self.expr()?),
            }
            if !self.eat(",") {
                self.expect(")")?;
                break;
            }
        }
        Ok(args)
    }

    fn call_args(&mut self) -> Result<Vec<Expr>, ShaderProblem> {
        self.expect("(")?;
        let mut args = Vec::new();
        if self.eat(")") {
            return Ok(args);
        }
        loop {
            args.push(self.expr()?);
            if !self.eat(",") {
                break;
            }
        }
        self.expect(")")?;
        Ok(args)
    }

    fn primary(&mut self) -> Result<Expr, ShaderProblem> {
        let at = self.at();
        let Some(t) = self.peek().cloned() else {
            return self.fail("expected an expression, found the end of the shader");
        };
        let lit = |l| {
            Ok(Expr {
                kind: ExprKind::Lit(l),
                at,
            })
        };
        match t.tok {
            Tok::Float(f) => {
                self.pos += 1;
                lit(Lit::Float(f))
            }
            Tok::Int { value, unsigned } => {
                self.pos += 1;
                lit(Lit::Int(value, unsigned))
            }
            Tok::Punct("(") => {
                self.pos += 1;
                let e = self.expr()?;
                self.expect(")")?;
                Ok(e)
            }
            Tok::Ident(name) => self.named(name, at),
            _ => self.fail(format!("expected an expression, found {}", self.describe())),
        }
    }

    /// A name: `true`/`false`, a call or constructor, an array constructor, or a variable.
    fn named(&mut self, name: String, at: At) -> Result<Expr, ShaderProblem> {
        self.pos += 1;
        let kind = match name.as_str() {
            "true" => ExprKind::Lit(Lit::Bool(true)),
            "false" => ExprKind::Lit(Lit::Bool(false)),
            _ if self.peek_is("[") && self.is_type(&name) => {
                let size = self.array_size()?;
                let ty = Type {
                    name,
                    array: Some(size),
                };
                ExprKind::ArrayCtor(ty, self.call_args()?)
            }
            _ if self.peek_is("(") => ExprKind::Call(name, self.call_args()?),
            _ => ExprKind::Ident(name),
        };
        Ok(Expr { kind, at })
    }
}
