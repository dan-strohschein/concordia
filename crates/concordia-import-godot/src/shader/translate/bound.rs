//! How far `vertex()` can move a vertex (M21 21.76; Unreal's Max World Position Offset
//! Displacement): the summed length of everything added to `VERTEX`, from literals, constants,
//! the uniforms' `hint_range`s and the built-ins whose results are bounded (`sin`, `clamp`,
//! `normalize`...), through the shader's own functions. `None` when any part is unbounded.
//! A part that follows the mesh's own size (`VERTEX` itself, M21 21.84) is kept apart, per unit
//! of the mesh's radius, so the renderer sizes it per instance.

use std::collections::{BTreeMap, BTreeSet};

use super::consts::ConstEnv;
use super::params::range;
use crate::shader::ast::{
    Expr, ExprKind, Function, Lit, ParamDir, Shader, Stmt, StmtKind, UniformScope,
};

/// The deepest chain of the shader's own functions followed.
const MAX_DEPTH: usize = 16;
/// The widest vector (or matrix column count) a scalar can be broadcast to.
const WIDEST: f64 = 4.0;

/// A bound on a value: its length (a matrix's Frobenius norm) plus `rel` per unit of the mesh's
/// radius (a vector only, M21 21.84) and, for a scalar, its range.
#[derive(Debug, Clone, Copy, PartialEq)]
struct B {
    len: f64,
    rel: f64,
    range: Option<(f64, f64)>,
}

/// The longest offset `vertex()` adds to `VERTEX` (M21 21.84): `len` model units plus
/// `per_radius` per unit of the mesh's radius.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Offset {
    pub(crate) len: f64,
    pub(crate) per_radius: f64,
}

impl Offset {
    /// No offset at all.
    pub(crate) const NONE: Self = Self {
        len: 0.0,
        per_radius: 0.0,
    };
}

impl B {
    /// A scalar of any value (a `float` parameter, `TIME`): `sin` of it is still bounded. Every
    /// constructor refuses its infinite range, so arithmetic on it stays unbounded.
    const ANY_SCALAR: Self = Self {
        len: f64::INFINITY,
        rel: 0.0,
        range: Some((f64::NEG_INFINITY, f64::INFINITY)),
    };

    fn scalar(lo: f64, hi: f64) -> Option<Self> {
        (lo.is_finite() && hi.is_finite() && lo <= hi).then_some(Self {
            len: lo.abs().max(hi.abs()),
            rel: 0.0,
            range: Some((lo, hi)),
        })
    }

    fn vector(len: f64) -> Option<Self> {
        Self::relative(len, 0.0)
    }

    /// A vector `len` long plus `rel` per unit of the mesh's radius.
    fn relative(len: f64, rel: f64) -> Option<Self> {
        (len.is_finite() && len >= 0.0 && rel.is_finite() && rel >= 0.0).then_some(Self {
            len,
            rel,
            range: None,
        })
    }

    /// As a vector broadcast to the widest (a scalar) or kept (a vector).
    fn as_vector(self) -> Self {
        Self {
            len: self.wide(),
            rel: self.rel,
            range: None,
        }
    }

    /// Whether part of it follows the mesh's size.
    fn sized(self) -> bool {
        self.rel > 0.0
    }

    /// Exactly `v`'s components: a scalar's value, a vector's length.
    fn exactly(v: &[f64]) -> Option<Self> {
        match v {
            [x] => Self::scalar(*x, *x),
            all => Self::vector(all.iter().map(|x| x * x).sum::<f64>().sqrt()),
        }
    }

    /// Either of `self` and `o`.
    fn union(self, o: Self) -> Self {
        Self {
            len: self.len.max(o.len),
            rel: self.rel.max(o.rel),
            range: self
                .range
                .zip(o.range)
                .map(|(a, b)| (a.0.min(b.0), a.1.max(b.1))),
        }
    }

    /// The length once broadcast to the widest vector.
    fn wide(self) -> f64 {
        match self.range {
            Some(_) => self.len * WIDEST.sqrt(),
            None => self.len,
        }
    }

    fn neg(self) -> Self {
        Self {
            len: self.len,
            rel: self.rel,
            range: self.range.map(|(lo, hi)| (-hi, -lo)),
        }
    }

    fn add(self, o: Self) -> Option<Self> {
        match (self.range, o.range) {
            (Some(a), Some(b)) => Self::scalar(a.0 + b.0, a.1 + b.1),
            _ => Self::relative(self.wide() + o.wide(), self.rel + o.rel),
        }
    }

    fn mul(self, o: Self) -> Option<Self> {
        match (self.range, o.range) {
            (Some(a), Some(b)) => {
                let p = [a.0 * b.0, a.0 * b.1, a.1 * b.0, a.1 * b.1];
                Self::scalar(
                    p.into_iter().fold(f64::MAX, f64::min),
                    p.into_iter().fold(f64::MIN, f64::max),
                )
            }
            _ => self.product(o),
        }
    }

    /// The longest product of two lengths (`(a + bR)(c + dR)`, refused when both follow the
    /// mesh's size).
    fn product(self, o: Self) -> Option<Self> {
        match self.sized() && o.sized() {
            true => None,
            false => Self::relative(self.len * o.len, self.rel * o.len + self.len * o.rel),
        }
    }

    fn div(self, o: Self) -> Option<Self> {
        let (lo, hi) = o.range?;
        if lo <= 0.0 && hi >= 0.0 {
            return None;
        }
        self.mul(Self::scalar(1.0 / hi, 1.0 / lo)?)
    }

    /// Within `[0, 1]`.
    fn unit(self) -> bool {
        self.range.is_some_and(|(lo, hi)| lo >= 0.0 && hi <= 1.0)
    }
}

/// The local variables (and parameters) known so far; `None`: unbounded.
type Env = BTreeMap<String, Option<B>>;

/// What running a block found: the returned values and the offset added to `VERTEX`.
#[derive(Debug, Clone, Copy)]
struct Out {
    /// `None`: no `return` yet; `Some(None)`: an unbounded one.
    ret: Option<Option<B>>,
    /// The offset's length so far, a vector (`None`: unbounded).
    offset: Option<B>,
}

impl Out {
    /// Nothing returned or moved yet.
    const START: Self = Self {
        ret: None,
        offset: Some(B {
            len: 0.0,
            rel: 0.0,
            range: None,
        }),
    };
}

/// What `vertex()` of `shader` starts from (M21 21.84): `VERTEX` as long as the mesh's radius
/// (a world position under `world_vertex_coords`: unbounded), and the unit `NORMAL`, `TANGENT`
/// and `BINORMAL` (Godot's mesh format stores them octahedrally, unit length).
fn stage_inputs(shader: &Shader) -> Env {
    let world = shader
        .render_modes
        .iter()
        .any(|(m, _)| m == "world_vertex_coords");
    let unit = B::vector(1.0);
    [
        ("VERTEX", B::relative(0.0, 1.0).filter(|_| !world)),
        ("NORMAL", unit),
        ("TANGENT", unit),
        ("BINORMAL", unit),
    ]
    .into_iter()
    .map(|(n, b)| (n.to_owned(), b))
    .collect()
}

/// The shader's material uniforms the project never sets (M21 21.82): those not in `set` (the
/// names a material, scene or script of the project sets); none when `set` isn't known.
pub(super) fn fixed_uniforms(shader: &Shader, set: Option<&BTreeSet<String>>) -> BTreeSet<String> {
    let Some(set) = set else {
        return BTreeSet::new();
    };
    shader
        .uniforms
        .iter()
        .filter(|u| u.scope == UniformScope::Material && u.default.is_some())
        .filter(|u| !set.contains(&u.name))
        .map(|u| u.name.clone())
        .collect()
}

/// The longest offset `vertex()` adds to `VERTEX` (model units), if it can be bounded. A branch
/// whose condition the `fixed` uniforms' defaults keep false adds nothing (M21 21.82; Unreal's
/// static switch, compiled out).
pub(super) fn vertex_offset(shader: &Shader, fixed: &BTreeSet<String>) -> Option<Offset> {
    vertex_offset_in(shader, None, fixed)
}

/// [`vertex_offset`] for one material (M21 21.81): a uniform it sets is exactly its value (by
/// Godot name, as components), one it leaves is its `hint_range`, else its declared default
/// when the project never sets it (M21 21.84: one a script sets has no bound).
pub(crate) fn vertex_offset_with(
    shader: &Shader,
    values: &BTreeMap<String, Vec<f64>>,
    fixed: &BTreeSet<String>,
) -> Option<Offset> {
    vertex_offset_in(shader, Some(values), fixed)
}

fn vertex_offset_in(
    shader: &Shader,
    values: Option<&BTreeMap<String, Vec<f64>>>,
    fixed: &BTreeSet<String>,
) -> Option<Offset> {
    let vertex = shader.function("vertex")?;
    // Only the stage function may move VERTEX; a helper doing so isn't followed.
    let helpers_write = shader
        .functions
        .iter()
        .filter(|f| f.name != "vertex")
        .any(|f| assigned(&f.body).contains("VERTEX"));
    if helpers_write {
        return None;
    }
    let consts = ConstEnv::new(&shader.consts);
    let switches = match fixed.is_empty() {
        true => Switches::Off,
        false => Switches::Use(dead_branches(shader, &consts, fixed)),
    };
    let a = Analysis {
        shader,
        consts: &consts,
        uniforms: uniform_bounds(shader, &consts, values, fixed),
        switches,
    };
    let mut out = Out::START;
    a.block(&vertex.body, &mut stage_inputs(shader), &mut out, true, 0);
    out.offset
        .filter(|o| o.len.is_finite() && o.rel.is_finite())
        .map(|o| Offset {
            len: o.len,
            per_radius: o.rel,
        })
}

/// The uniforms' bounds: a material's set value exactly, else the `hint_range`, else (in a
/// material only) the declared default of one the project never sets (`fixed`).
fn uniform_bounds<'a>(
    shader: &'a Shader,
    consts: &ConstEnv,
    values: Option<&BTreeMap<String, Vec<f64>>>,
    fixed: &BTreeSet<String>,
) -> BTreeMap<&'a str, B> {
    shader
        .uniforms
        .iter()
        .filter_map(|u| {
            let set = values.and_then(|v| v.get(&u.name));
            let b = match (set, range(u, consts)) {
                (Some(v), _) => B::exactly(v),
                (None, (Some(lo), Some(hi))) => B::scalar(f64::from(lo), f64::from(hi)),
                // An unset uniform is its default in a material (never in the shader's bound),
                // unless a script may set it.
                (None, _) => values
                    .filter(|_| fixed.contains(&u.name))
                    .and(u.default.as_ref())
                    .and_then(|d| consts.eval(d))
                    .and_then(|v| B::exactly(&v.flatten())),
            };
            Some((u.name.as_str(), b?))
        })
        .collect()
}

/// The branches whose condition is false whatever runs (M21 21.82), by condition address: read
/// with the `fixed` uniforms at their defaults and every other one within its `hint_range` (or
/// unknown), as no material's or script's value can change them. A branch false in one call of
/// a helper and not in another stays.
fn dead_branches(shader: &Shader, consts: &ConstEnv, fixed: &BTreeSet<String>) -> BTreeSet<usize> {
    let Some(vertex) = shader.function("vertex") else {
        return BTreeSet::new();
    };
    let mut uniforms = uniform_bounds(shader, consts, None, fixed);
    for u in shader.uniforms.iter().filter(|u| fixed.contains(&u.name)) {
        let default = u.default.as_ref().and_then(|d| consts.eval(d));
        match default.and_then(|v| B::exactly(&v.flatten())) {
            Some(b) => uniforms.insert(u.name.as_str(), b),
            None => uniforms.remove(u.name.as_str()),
        };
    }
    let a = Analysis {
        shader,
        consts,
        uniforms,
        switches: Switches::Record(Default::default()),
    };
    let mut out = Out::START;
    a.block(&vertex.body, &mut stage_inputs(shader), &mut out, true, 0);
    let Switches::Record(seen) = a.switches else {
        return BTreeSet::new();
    };
    let (dead, live) = seen.into_inner();
    dead.difference(&live).copied().collect()
}

/// How branches are switched off (M21 21.82).
enum Switches {
    /// Every branch may run.
    Off,
    /// Finding them: the conditions seen false, and those seen otherwise.
    Record(std::cell::RefCell<(BTreeSet<usize>, BTreeSet<usize>)>),
    /// These (by condition address) never run.
    Use(BTreeSet<usize>),
}

struct Analysis<'a> {
    shader: &'a Shader,
    consts: &'a ConstEnv,
    uniforms: BTreeMap<&'a str, B>,
    switches: Switches,
}

impl Analysis<'_> {
    fn block(&self, stmts: &[Stmt], env: &mut Env, out: &mut Out, vertex: bool, depth: usize) {
        for s in stmts {
            self.stmt(s, env, out, vertex, depth);
        }
    }

    fn stmt(&self, s: &Stmt, env: &mut Env, out: &mut Out, vertex: bool, depth: usize) {
        match &s.kind {
            StmtKind::Block(body) => self.scoped(body, env, out, vertex, depth),
            StmtKind::Decl(decls) => {
                for d in decls {
                    let b = match &d.init {
                        Some(e) => typed(&d.ty.name, self.eval(e, env, depth)),
                        None => B::scalar(0.0, 0.0),
                    };
                    env.insert(d.name.clone(), b);
                }
            }
            StmtKind::Expr(e) => self.effect(e, env, out, vertex, depth),
            StmtKind::If(cond, then, other) => {
                let mut a = env.clone();
                if !self.switched_off(cond, env, depth) {
                    self.scoped(
                        std::slice::from_ref(then.as_ref()),
                        &mut a,
                        out,
                        vertex,
                        depth,
                    );
                }
                let mut b = env.clone();
                if let Some(other) = other {
                    self.scoped(
                        std::slice::from_ref(other.as_ref()),
                        &mut b,
                        out,
                        vertex,
                        depth,
                    );
                }
                for (k, v) in env.iter_mut() {
                    *v = match (a.get(k).copied().flatten(), b.get(k).copied().flatten()) {
                        (Some(x), Some(y)) => Some(x.union(y)),
                        _ => None,
                    };
                }
            }
            StmtKind::Return(e) => {
                let b = match e {
                    Some(e) => self.eval(e, env, depth),
                    None => B::scalar(0.0, 0.0),
                };
                out.ret = Some(match out.ret {
                    None => b,
                    Some(r) => r.zip(b).map(|(r, b)| r.union(b)),
                });
            }
            StmtKind::For { .. }
            | StmtKind::While(..)
            | StmtKind::DoWhile(..)
            | StmtKind::Switch(..) => {
                // Repeated or chosen bodies aren't followed: whatever they change is unbounded.
                let changed = assigned(std::slice::from_ref(s));
                for name in &changed {
                    env.insert(name.clone(), None);
                }
                if changed.contains("VERTEX") {
                    out.offset = None;
                }
                if returns(std::slice::from_ref(s)) {
                    out.ret = Some(None);
                }
            }
            StmtKind::Break | StmtKind::Continue | StmtKind::Discard | StmtKind::Empty => {}
        }
    }

    /// Whether the branch under condition `c` never runs (M21 21.82).
    fn switched_off(&self, c: &Expr, env: &Env, depth: usize) -> bool {
        let key = std::ptr::from_ref(c) as usize;
        match &self.switches {
            Switches::Off => false,
            Switches::Use(dead) => dead.contains(&key),
            Switches::Record(seen) => {
                let off = self.is_false(c, env, depth);
                let mut seen = seen.borrow_mut();
                match off {
                    true => seen.0.insert(key),
                    false => seen.1.insert(key),
                };
                off
            }
        }
    }

    /// Whether `c` is false for every value its bounds allow.
    fn is_false(&self, c: &Expr, env: &Env, depth: usize) -> bool {
        let range = |e: &Expr| self.eval(e, env, depth).and_then(|b| b.range);
        match &c.kind {
            ExprKind::Lit(Lit::Bool(b)) => !b,
            ExprKind::Binary("&&", a, b) => {
                self.is_false(a, env, depth) || self.is_false(b, env, depth)
            }
            ExprKind::Binary("||", a, b) => {
                self.is_false(a, env, depth) && self.is_false(b, env, depth)
            }
            ExprKind::Binary(op @ ("<" | ">" | "<=" | ">=" | "==" | "!="), a, b) => {
                let (Some(x), Some(y)) = (range(a), range(b)) else {
                    return false;
                };
                match *op {
                    ">" => x.1 <= y.0,
                    ">=" => x.1 < y.0,
                    "<" => x.0 >= y.1,
                    "<=" => x.0 > y.1,
                    "==" => x.1 < y.0 || x.0 > y.1,
                    _ => x.0 == x.1 && y.0 == y.1 && x.0 == y.0,
                }
            }
            _ => range(c) == Some((0.0, 0.0)),
        }
    }

    /// Runs `body` in its own scope: what it declares is forgotten, what it assigns is kept.
    fn scoped(&self, body: &[Stmt], env: &mut Env, out: &mut Out, vertex: bool, depth: usize) {
        let mut inner = env.clone();
        self.block(body, &mut inner, out, vertex, depth);
        let declared = declared(body);
        for (k, v) in env.iter_mut() {
            if !declared.contains(k.as_str()) {
                *v = inner.get(k).copied().flatten();
            }
        }
    }

    /// An expression statement: an assignment (to a local or `VERTEX`) or a call.
    fn effect(&self, e: &Expr, env: &mut Env, out: &mut Out, vertex: bool, depth: usize) {
        for name in out_args(e, self.shader) {
            env.insert(name, None);
        }
        let ExprKind::Assign(op, target, value) = &e.kind else {
            if let ExprKind::Unary(_, t) | ExprKind::Postfix(_, t) = &e.kind {
                self.forget(t, env, out);
            }
            return;
        };
        // The variable, and for a field, how many of its components change.
        let (root, field) = match &target.kind {
            ExprKind::Ident(n) => (n.as_str(), None),
            ExprKind::Field(base, swizzle) => match base.ident() {
                Some(n) => (n, Some(swizzle.chars().count())),
                None => return self.forget(target, env, out),
            },
            _ => return self.forget(target, env, out),
        };
        // A change of one component is a scalar's own length; of more, a broadcast's.
        let length = |b: B| match field {
            Some(1) => B { range: None, ..b },
            _ => b.as_vector(),
        };
        if vertex && root == "VERTEX" {
            let step = self.vertex_step(op, field.is_some(), value, env, depth);
            let step = step.map(length);
            out.offset = out.offset.zip(step).and_then(|(o, s)| o.add(s));
            let now = env.get("VERTEX").copied().flatten();
            env.insert(
                "VERTEX".to_owned(),
                now.zip(step).and_then(|(v, s)| v.add(s)),
            );
            return;
        }
        let new = self.eval(value, env, depth);
        let Some(old) = env.get(root).copied() else {
            // A varying (M21 21.84): wholly set, it holds the value, as its type.
            if let Some(v) = self.shader.varyings.iter().find(|v| v.name == root) {
                let set = (*op == "=" && field.is_none())
                    .then(|| typed(&v.ty.name, new))
                    .flatten();
                env.insert(root.to_owned(), set);
            }
            return;
        };
        let b = match (*op, field) {
            ("=", None) => new,
            ("+=", None) => old.zip(new).and_then(|(a, b)| a.add(b)),
            ("-=", None) => old.zip(new).and_then(|(a, b)| a.add(b.neg())),
            ("*=", None) => old.zip(new).and_then(|(a, b)| a.mul(b)),
            ("/=", None) => old.zip(new).and_then(|(a, b)| a.div(b)),
            // A field replaced: the old length plus at most the new value's.
            ("=" | "+=" | "-=", Some(_)) => old
                .zip(new)
                .and_then(|(a, b)| B { range: None, ..a }.add(length(b))),
            _ => None,
        };
        env.insert(root.to_owned(), b);
    }

    /// A target changed in a way not followed: unbounded from here on.
    fn forget(&self, target: &Expr, env: &mut Env, out: &mut Out) {
        if let Some(root) = root_ident(target) {
            if root == "VERTEX" {
                out.offset = None;
            }
            if env.contains_key(root) {
                env.insert(root.to_owned(), None);
            }
        }
    }

    /// How far one assignment to `VERTEX` (or its components, `field`) moves it (M21 21.84): `x`
    /// added; a value replacing it, at most its own length plus the current one's; scaled by
    /// `k`, the current length times `|k - 1|`.
    fn vertex_step(
        &self,
        op: &str,
        field: bool,
        value: &Expr,
        env: &Env,
        depth: usize,
    ) -> Option<B> {
        let now = env.get("VERTEX").copied().flatten();
        match op {
            "+=" | "-=" => self.eval(value, env, depth),
            "=" => match field {
                false => self.moved(value, env, depth),
                true => None,
            }
            .or_else(|| self.eval(value, env, depth)?.as_vector().add(now?)),
            "*=" | "/=" => {
                let k = self.eval(value, env, depth)?;
                let (lo, hi) = match op {
                    "*=" => k.range?,
                    _ => B::scalar(1.0, 1.0)?.div(k)?.range?,
                };
                let change = (lo - 1.0).abs().max((hi - 1.0).abs());
                now?.mul(B::scalar(change, change)?)
            }
            _ => None,
        }
    }

    /// `VERTEX = VERTEX ± x` (or `x + VERTEX`): the bound of `x`.
    fn moved(&self, value: &Expr, env: &Env, depth: usize) -> Option<B> {
        let ExprKind::Binary(op @ ("+" | "-"), a, b) = &value.kind else {
            return None;
        };
        match (
            a.ident() == Some("VERTEX"),
            b.ident() == Some("VERTEX"),
            *op,
        ) {
            (true, false, _) => self.eval(b, env, depth),
            (false, true, "+") => self.eval(a, env, depth),
            _ => None,
        }
    }

    fn eval(&self, e: &Expr, env: &Env, depth: usize) -> Option<B> {
        match &e.kind {
            ExprKind::Lit(Lit::Float(v)) => B::scalar(*v, *v),
            ExprKind::Lit(Lit::Int(v, _)) => B::scalar(*v as f64, *v as f64),
            ExprKind::Lit(Lit::Bool(_)) => B::scalar(0.0, 1.0),
            ExprKind::Ident(n) => self.ident(n, env),
            ExprKind::Unary("-", x) => Some(self.eval(x, env, depth)?.neg()),
            ExprKind::Unary("!", _) => B::scalar(0.0, 1.0),
            ExprKind::Binary(op, a, b) => self.binary(op, a, b, env, depth),
            ExprKind::Ternary(_, a, b) => {
                Some(self.eval(a, env, depth)?.union(self.eval(b, env, depth)?))
            }
            ExprKind::Field(base, swizzle) => match self.eval(base, env, depth) {
                Some(b) => field(b, swizzle),
                None if swizzle.chars().count() == 1 => Some(B::ANY_SCALAR),
                None => None,
            },
            ExprKind::Call(name, args) => self.call(name, args, env, depth),
            _ => None,
        }
    }

    fn ident(&self, n: &str, env: &Env) -> Option<B> {
        if let Some(b) = env.get(n) {
            return *b;
        }
        if let Some(b) = self.uniforms.get(n) {
            return Some(*b);
        }
        match n {
            "TIME" => return Some(B::ANY_SCALAR),
            "PI" => return B::scalar(std::f64::consts::PI, std::f64::consts::PI),
            "TAU" => return B::scalar(std::f64::consts::TAU, std::f64::consts::TAU),
            "E" => return B::scalar(std::f64::consts::E, std::f64::consts::E),
            _ => {}
        }
        let at = Expr {
            kind: ExprKind::Ident(n.to_owned()),
            at: Default::default(),
        };
        let v = self.consts.eval(&at)?.flatten();
        match v.as_slice() {
            [x] => B::scalar(*x, *x),
            all => B::vector(all.iter().map(|x| x * x).sum::<f64>().sqrt()),
        }
    }

    fn binary(&self, op: &str, a: &Expr, b: &Expr, env: &Env, depth: usize) -> Option<B> {
        if matches!(
            op,
            "<" | ">" | "<=" | ">=" | "==" | "!=" | "&&" | "||" | "^^"
        ) {
            return B::scalar(0.0, 1.0);
        }
        let (a, b) = (self.eval(a, env, depth)?, self.eval(b, env, depth)?);
        match op {
            "+" => a.add(b),
            "-" => a.add(b.neg()),
            "*" => a.mul(b),
            "/" => a.div(b),
            _ => None,
        }
    }

    fn call(&self, name: &str, args: &[Expr], env: &Env, depth: usize) -> Option<B> {
        if let Some(n) = width(name) {
            return construct(n, args.iter().map(|a| self.eval(a, env, depth)).collect());
        }
        if let Some(f) = self
            .shader
            .functions
            .iter()
            .find(|f| f.name == name && f.params.len() == args.len())
        {
            let args = args.iter().map(|a| self.eval(a, env, depth)).collect();
            return self.user(f, args, depth + 1);
        }
        let arg = |i: usize| args.get(i).and_then(|a| self.eval(a, env, depth));
        let scalar = |i: usize| args.get(i).is_some_and(|a| self.scalar(a, env, depth));
        // Each component within `[lo, hi]`.
        let within = |i: usize, lo: f64, hi: f64| match scalar(i) {
            true => B::scalar(lo, hi),
            false => B::vector(WIDEST.sqrt() * lo.abs().max(hi.abs())),
        };
        match (name, args.len()) {
            ("sin" | "cos" | "tanh" | "sign", 1) => within(0, -1.0, 1.0),
            ("fract", 1) => within(0, 0.0, 1.0),
            ("step", 2) => within(1, 0.0, 1.0),
            ("smoothstep", 3) => within(2, 0.0, 1.0),
            ("normalize", 1) => match scalar(0) {
                true => B::scalar(-1.0, 1.0),
                false => B::vector(1.0),
            },
            ("abs", 1) => arg(0).map(|x| match x.range {
                Some((lo, _)) if lo >= 0.0 => x,
                Some((_, hi)) if hi <= 0.0 => x.neg(),
                Some(_) => B {
                    len: x.len,
                    rel: 0.0,
                    range: Some((0.0, x.len)),
                },
                None => x,
            }),
            // A length that follows the mesh's size is a scalar of any value.
            ("length", 1) => sized_scalar(arg(0)?, |a| B::scalar(0.0, a.wide())),
            ("distance", 2) => {
                let (a, b) = (arg(0)?, arg(1)?);
                sized_scalar(a.add(b)?, |s| B::scalar(0.0, s.len))
            }
            ("dot", 2) => sized_scalar(arg(0)?.as_vector().product(arg(1)?.as_vector())?, |p| {
                B::scalar(-p.len, p.len)
            }),
            ("cross", 2) => arg(0)?.as_vector().product(arg(1)?.as_vector()),
            ("clamp", 3) => clamp(arg(0), scalar(0), arg(1)?, arg(2)?),
            ("min" | "max", 2) => extreme(name == "max", arg(0)?, arg(1)?),
            ("mix", 3) => mix(arg(0)?, arg(1)?, arg(2)?),
            ("sqrt", 1) => {
                let (_, hi) = arg(0)?.range?;
                B::scalar(0.0, hi.max(0.0).sqrt())
            }
            ("radians", 1) => arg(0)?.mul(B::scalar(1.0f64.to_radians(), 1.0f64.to_radians())?),
            ("degrees", 1) => arg(0)?.mul(B::scalar(1.0f64.to_degrees(), 1.0f64.to_degrees())?),
            _ => None,
        }
    }

    /// Whether `e` is a scalar, bounded or not.
    fn scalar(&self, e: &Expr, env: &Env, depth: usize) -> bool {
        if self.eval(e, env, depth).is_some_and(|b| b.range.is_some()) {
            return true;
        }
        match &e.kind {
            ExprKind::Lit(_) => true,
            // A scalar uniform or varying, bounded or not (M21 21.84).
            ExprKind::Ident(n) if !env.contains_key(n) => {
                let uniform = self.shader.uniforms.iter().map(|u| (&u.name, &u.ty));
                let varying = self.shader.varyings.iter().map(|v| (&v.name, &v.ty));
                uniform
                    .chain(varying)
                    .any(|(name, ty)| name == n && width(&ty.name) == Some(1))
            }
            ExprKind::Field(_, s) => s.chars().count() == 1,
            ExprKind::Unary(_, x) => self.scalar(x, env, depth),
            ExprKind::Binary(op, a, b) => {
                matches!(
                    *op,
                    "<" | ">" | "<=" | ">=" | "==" | "!=" | "&&" | "||" | "^^"
                ) || (self.scalar(a, env, depth) && self.scalar(b, env, depth))
            }
            ExprKind::Call(name, args) => {
                width(name) == Some(1)
                    || matches!(name.as_str(), "length" | "distance" | "dot")
                    // A built-in of scalars works per component: a scalar.
                    || (width(name).is_none()
                        && !args.is_empty()
                        && args.iter().all(|a| self.scalar(a, env, depth)))
                    || self.shader.functions.iter().any(|f| {
                        &f.name == name
                            && f.params.len() == args.len()
                            && width(&f.ret.name) == Some(1)
                    })
            }
            _ => false,
        }
    }

    /// What the shader's own function `f` returns for `args`.
    fn user(&self, f: &Function, args: Vec<Option<B>>, depth: usize) -> Option<B> {
        if depth > MAX_DEPTH || f.params.iter().any(|p| p.dir != ParamDir::In) {
            return None;
        }
        let mut env: Env = f
            .params
            .iter()
            .zip(args)
            .map(|(p, a)| (p.name.clone(), typed(&p.ty.name, a)))
            .collect();
        let mut out = Out::START;
        self.block(&f.body, &mut env, &mut out, false, depth);
        typed(&f.ret.name, out.ret.flatten())
    }
}

/// A scalar read from `b` by `f`, or one of any value when `b` follows the mesh's size.
fn sized_scalar(b: B, f: impl Fn(B) -> Option<B>) -> Option<B> {
    match b.sized() {
        true => Some(B::ANY_SCALAR),
        false => f(b),
    }
}

/// `b` as a value of type `ty`: a scalar type keeps it a scalar, bounded or not.
fn typed(ty: &str, b: Option<B>) -> Option<B> {
    match (width(ty), b) {
        (Some(1), None) => Some(B::ANY_SCALAR),
        (Some(1), Some(b)) if b.sized() => Some(B::ANY_SCALAR),
        (Some(1), Some(b)) if b.range.is_none() => B::scalar(-b.len, b.len),
        (_, b) => b,
    }
}

/// The components a constructor builds (`vec3` → 3, `mat4` → 16, `float` → 1).
fn width(name: &str) -> Option<usize> {
    let name = name
        .strip_prefix(['i', 'u', 'b'])
        .filter(|rest| rest.starts_with("vec"))
        .unwrap_or(name);
    match name {
        "float" | "int" | "uint" | "bool" => Some(1),
        "vec2" => Some(2),
        "vec3" => Some(3),
        "vec4" | "mat2" => Some(4),
        "mat3" => Some(9),
        "mat4" => Some(16),
        _ => None,
    }
}

/// A constructor of `n` components: one scalar fills them all (a matrix's diagonal: fewer).
fn construct(n: usize, args: Vec<Option<B>>) -> Option<B> {
    let args: Vec<B> = args.into_iter().collect::<Option<_>>()?;
    match (n, args.as_slice()) {
        (1, [x]) if x.sized() => Some(B::ANY_SCALAR),
        (_, [x]) if x.sized() => Some(*x),
        _ if args.iter().any(|a| a.sized()) => {
            let rel = args.iter().map(|a| a.rel).sum();
            B::relative(args.iter().map(|a| a.len).sum(), rel)
        }
        (1, [x]) => x
            .range
            .map_or(B::scalar(-x.len, x.len), |(lo, hi)| B::scalar(lo, hi)),
        (_, [x]) if x.range.is_some() => B::vector(x.len * (n as f64).sqrt()),
        _ => B::vector(args.iter().map(|a| a.len * a.len).sum::<f64>().sqrt()),
    }
}

/// A swizzle or field of a value bounded by `b`.
fn field(b: B, swizzle: &str) -> Option<B> {
    if !swizzle.chars().all(|c| "xyzwrgbastpq".contains(c)) {
        return None;
    }
    let n = swizzle.chars().count();
    if b.sized() {
        // A part of the mesh's own size: a component is any scalar, a swizzle no longer.
        let repeats = swizzle.chars().collect::<BTreeSet<_>>().len() < n;
        return match (n, repeats) {
            (1, _) => Some(B::ANY_SCALAR),
            (_, false) => Some(b),
            _ => B::relative(b.len * (n as f64).sqrt(), b.rel * (n as f64).sqrt()),
        };
    }
    if n == 1 {
        return b
            .range
            .map_or(B::scalar(-b.len, b.len), |(lo, hi)| B::scalar(lo, hi));
    }
    let repeats = swizzle.chars().collect::<BTreeSet<_>>().len() < n;
    B::vector(match (b.range.is_some(), repeats) {
        (false, false) => b.len,
        _ => b.len * (n as f64).sqrt(),
    })
}

/// `clamp(x, lo, hi)`: within the limits (a scalar's own range kept when it lies inside them),
/// and no longer than `x`.
fn clamp(x: Option<B>, scalar: bool, lo: B, hi: B) -> Option<B> {
    let (Some(l), Some(h), true) = (lo.range, hi.range, scalar) else {
        // Per component: at most the larger limit's.
        let limits = B::vector(lo.wide().hypot(hi.wide()))?;
        return Some(match x {
            Some(x) if !x.sized() && x.wide() < limits.len => B::vector(x.wide())?,
            _ => limits,
        });
    };
    let (lo, hi) = (l.0.min(h.0), l.1.max(h.1));
    match x.and_then(|x| x.range) {
        Some((a, b)) if a >= lo && b <= hi => B::scalar(a, b),
        _ => B::scalar(lo, hi),
    }
}

/// `max(a, b)` (or `min`).
fn extreme(max: bool, a: B, b: B) -> Option<B> {
    match (a.range, b.range) {
        (Some(x), Some(y)) if max => B::scalar(x.0.max(y.0), x.1.max(y.1)),
        (Some(x), Some(y)) => B::scalar(x.0.min(y.0), x.1.min(y.1)),
        _ => B::relative(a.wide().hypot(b.wide()), a.rel.hypot(b.rel)),
    }
}

/// `mix(a, b, t)`: between `a` and `b` when `t` is within `[0, 1]`, else `a + t (b - a)`.
fn mix(a: B, b: B, t: B) -> Option<B> {
    if t.unit() {
        return match (a.range, b.range) {
            (Some(x), Some(y)) => B::scalar(x.0.min(y.0), x.1.max(y.1)),
            _ => Some(a.as_vector().union(b.as_vector())),
        };
    }
    a.add(t.mul(b.add(a.neg())?)?)
}

/// The variable an assignment target changes (`a`, `a.x`, `a[i]`).
fn root_ident(e: &Expr) -> Option<&str> {
    match &e.kind {
        ExprKind::Ident(n) => Some(n),
        ExprKind::Field(b, _) | ExprKind::Index(b, _) => root_ident(b),
        _ => None,
    }
}

/// The names `stmts` declare at their own level.
fn declared(stmts: &[Stmt]) -> BTreeSet<&str> {
    stmts
        .iter()
        .filter_map(|s| match &s.kind {
            StmtKind::Decl(d) => Some(d.iter().map(|v| v.name.as_str())),
            _ => None,
        })
        .flatten()
        .collect()
}

/// Every variable `stmts` assign anywhere (`=`, `+=`, `++`...).
fn assigned(stmts: &[Stmt]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    walk_stmts(stmts, &mut |e| match &e.kind {
        ExprKind::Assign(_, t, _) | ExprKind::Postfix(_, t) => {
            names.extend(root_ident(t).map(str::to_owned));
        }
        ExprKind::Unary("++" | "--", t) => names.extend(root_ident(t).map(str::to_owned)),
        _ => {}
    });
    names
}

/// Whether `stmts` return anywhere.
fn returns(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| match &s.kind {
        StmtKind::Return(_) => true,
        StmtKind::Block(b) => returns(b),
        StmtKind::If(_, a, b) => {
            returns(std::slice::from_ref(a))
                || b.as_deref()
                    .is_some_and(|b| returns(std::slice::from_ref(b)))
        }
        StmtKind::For { body, .. } | StmtKind::While(_, body) | StmtKind::DoWhile(body, _) => {
            returns(std::slice::from_ref(body))
        }
        StmtKind::Switch(_, cases) => cases.iter().any(|c| returns(&c.body)),
        _ => false,
    })
}

/// The variables `e` passes to an `out` or `inout` parameter of the shader's own functions.
fn out_args(e: &Expr, shader: &Shader) -> Vec<String> {
    let mut names = Vec::new();
    walk_expr(e, &mut |e| {
        let ExprKind::Call(name, args) = &e.kind else {
            return;
        };
        for f in shader.functions.iter().filter(|f| &f.name == name) {
            for (p, a) in f.params.iter().zip(args) {
                if p.dir != ParamDir::In {
                    names.extend(root_ident(a).map(str::to_owned));
                }
            }
        }
    });
    names
}

fn walk_stmts(stmts: &[Stmt], f: &mut impl FnMut(&Expr)) {
    for s in stmts {
        match &s.kind {
            StmtKind::Block(b) => walk_stmts(b, f),
            StmtKind::Decl(d) => d
                .iter()
                .filter_map(|v| v.init.as_ref())
                .for_each(|e| walk_expr(e, f)),
            StmtKind::Expr(e) | StmtKind::Return(Some(e)) => walk_expr(e, f),
            StmtKind::If(c, a, b) => {
                walk_expr(c, f);
                walk_stmts(std::slice::from_ref(a), f);
                if let Some(b) = b {
                    walk_stmts(std::slice::from_ref(b), f);
                }
            }
            StmtKind::For {
                init,
                cond,
                step,
                body,
            } => {
                if let Some(i) = init {
                    walk_stmts(std::slice::from_ref(i), f);
                }
                cond.iter().chain(step).for_each(|e| walk_expr(e, f));
                walk_stmts(std::slice::from_ref(body), f);
            }
            StmtKind::While(c, body) | StmtKind::DoWhile(body, c) => {
                walk_expr(c, f);
                walk_stmts(std::slice::from_ref(body), f);
            }
            StmtKind::Switch(x, cases) => {
                walk_expr(x, f);
                cases.iter().for_each(|c| walk_stmts(&c.body, f));
            }
            _ => {}
        }
    }
}

fn walk_expr(e: &Expr, f: &mut impl FnMut(&Expr)) {
    f(e);
    match &e.kind {
        ExprKind::Binary(_, a, b) | ExprKind::Assign(_, a, b) | ExprKind::Index(a, b) => {
            walk_expr(a, f);
            walk_expr(b, f);
        }
        ExprKind::Unary(_, x) | ExprKind::Postfix(_, x) | ExprKind::Field(x, _) => walk_expr(x, f),
        ExprKind::Ternary(c, a, b) => [c, a, b].into_iter().for_each(|x| walk_expr(x, f)),
        ExprKind::Call(_, args) | ExprKind::ArrayCtor(_, args) | ExprKind::List(args) => {
            args.iter().for_each(|x| walk_expr(x, f))
        }
        ExprKind::Lit(_) | ExprKind::Ident(_) => {}
    }
}
