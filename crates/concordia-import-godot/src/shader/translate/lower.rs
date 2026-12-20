//! Mechanical lowering of expressions to Slang. Matrices are stored a Godot column per Slang row,
//! so constructors and indexing carry over and products swap into `mul`. Built-ins and uniforms
//! resolve through their tables; every substitution reports a note.

use std::collections::{BTreeMap, BTreeSet};

use super::builtins::{self, Access, Stage};
use super::consts::ConstEnv;
use super::functions;
use super::names::slang_name;
use super::notes::{Note, NoteKind, Unsupported};
use super::params::{Params, Read, SceneTex, UniformInfo, UniformKind};
use super::types::{SamplerKind, Scalar, Ty, arithmetic, swizzle, swizzle_xyzw};
use crate::shader::ast::{Expr, ExprKind, Lit};
use crate::shader::error::At;

/// Lowered code and its type.
#[derive(Debug, Clone, PartialEq)]
pub struct Code {
    /// Slang.
    pub text: String,
    /// The shading-language type.
    pub ty: Ty,
}

impl Code {
    fn new(text: impl Into<String>, ty: Ty) -> Self {
        Self {
            text: text.into(),
            ty,
        }
    }
}

/// A user function's signature.
#[derive(Debug, Clone, PartialEq)]
pub struct Sig {
    /// Its Slang name.
    pub slang: String,
    /// The parameter types.
    pub params: Vec<Ty>,
    /// The return type.
    pub ret: Ty,
}

/// What every function's lowering consults.
#[derive(Debug, Clone, Default)]
pub struct Env {
    /// The uniforms.
    pub params: Params,
    /// Global constants: Slang name and type.
    pub consts: BTreeMap<String, (String, Ty)>,
    /// Constant values (array sizes).
    pub values: ConstEnv,
    /// Structs: their fields' Slang names and types.
    pub structs: BTreeMap<String, Vec<(String, String, Ty)>>,
    /// User functions by name (overloads in order).
    pub functions: BTreeMap<String, Vec<Sig>>,
    /// Varyings: Slang name and type.
    pub varyings: BTreeMap<String, (String, Ty)>,
    /// A canvas item's (M21 21.59): a UI material has no scene behind it to read.
    pub ui: bool,
    /// The shader has a `light()` (M21 21.66): its functions' texture samples read the full-size
    /// level while it runs (`gd_light_pass`), as the light stage has no derivatives.
    pub light: bool,
}

/// What a texture sample is, as `Used::pixel_only` names it.
const SAMPLES_TEXTURE: &str = "samples a texture";

/// The flag `material_light` sets while `light()` runs (M21 21.66).
pub const LIGHT_PASS: &str = "gd_light_pass";

/// What lowering a function found that the module needs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Used {
    /// Vertex-state fields read or written.
    pub vertex: BTreeSet<String>,
    /// Fragment-state fields read or written.
    pub fragment: BTreeSet<String>,
    /// Built-ins written.
    pub written: BTreeSet<String>,
    /// Array uniforms read by index (each gets a reader).
    pub arrays: BTreeSet<String>,
    /// Helpers called.
    pub helpers: BTreeSet<&'static str>,
    /// User functions called.
    pub calls: BTreeSet<String>,
    /// Reads `TIME`.
    pub time: bool,
    /// Per-instance parameters read, by Godot name (M21 21.10).
    pub instance: BTreeSet<String>,
    /// Reads `INSTANCE_CUSTOM`.
    pub instance_custom: bool,
    /// Uses `discard`.
    pub discard: bool,
    /// The first texture sample or derivative (pixel-stage only code), and what it is.
    pub pixel_only: Option<(At, &'static str)>,
    /// Reads the scene colour or depth (M21 21.15; Godot then draws the surface transparent).
    pub scene: bool,
    /// The first use `light()` can't make per light: a derivative or a scene read (M21 21.66).
    pub light_blocked: Option<(At, &'static str)>,
    /// The varyings `light()` samples textures at (M21 21.85): the pixel entry leaves their
    /// screen derivatives (`gd_light_dx`, `gd_light_dy`) for those samples' levels.
    pub light_grads: BTreeSet<String>,
}

/// The varying field `text` reads when it is exactly `gd_vy.<field>` (a swizzle allowed).
fn varying_read(text: &str) -> Option<&str> {
    let path = text.strip_prefix("gd_vy.")?;
    let (field, swizzle) = path.split_once('.').unwrap_or((path, "x"));
    let ident = !field.is_empty()
        && field
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_');
    let swizzle = !swizzle.is_empty() && swizzle.bytes().all(|b| b"xyzwrgba".contains(&b));
    (ident && swizzle).then_some(field)
}

/// Lowers one function's code.
pub struct Lower<'e> {
    pub(super) env: &'e Env,
    pub(super) stage: Stage,
    scopes: Vec<BTreeMap<String, (String, Ty)>>,
    /// What it uses.
    pub used: Used,
    /// What it reports.
    pub notes: Vec<Note>,
    /// The function's return type.
    pub(super) ret: Ty,
}

impl<'e> Lower<'e> {
    /// A lowering for code in `stage` returning `ret`.
    pub fn new(env: &'e Env, stage: Stage, ret: Ty) -> Self {
        Self {
            env,
            stage,
            scopes: vec![BTreeMap::new()],
            used: Used::default(),
            notes: Vec::new(),
            ret,
        }
    }

    /// Opens a block scope.
    pub fn push_scope(&mut self) {
        self.scopes.push(BTreeMap::new());
    }

    /// Closes a block scope.
    pub fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    /// Declares a local; its Slang name.
    pub fn declare(&mut self, name: &str, ty: Ty) -> String {
        let slang = slang_name(name);
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_owned(), (slang.clone(), ty));
        }
        slang
    }

    fn local(&self, name: &str) -> Option<&(String, Ty)> {
        self.scopes.iter().rev().find_map(|s| s.get(name))
    }

    pub(super) fn note(&mut self, note: Note) {
        if !self.notes.iter().any(|n| {
            n.feature == note.feature && n.at.line == note.at.line && n.at.file == note.at.file
        }) {
            self.notes.push(note);
        }
    }

    fn pixel_only(&mut self, at: At, what: &'static str) {
        if self.used.pixel_only.is_none() {
            self.used.pixel_only = Some((at, what));
        }
        if what != SAMPLES_TEXTURE && self.used.light_blocked.is_none() {
            self.used.light_blocked = Some((at, what));
        }
    }

    /// Lowers an expression.
    pub fn expr(&mut self, e: &Expr) -> Result<Code, Unsupported> {
        match &e.kind {
            ExprKind::Lit(l) => Ok(literal(*l)),
            ExprKind::Ident(name) => self.ident(name, e.at),
            ExprKind::Binary(op, a, b) => self.binary(op, a, b),
            ExprKind::Assign(op, a, b) => self.assign(op, a, b),
            ExprKind::Unary(op, x) => self.unary(op, x),
            ExprKind::Postfix(op, x) => {
                let target = self.lvalue(x)?;
                Ok(Code::new(format!("{}{op}", target.text), target.ty))
            }
            ExprKind::Ternary(c, a, b) => {
                let (c, a, b) = (self.expr(c)?, self.expr(a)?, self.expr(b)?);
                Ok(Code::new(
                    format!("({} ? {} : {})", c.text, a.text, b.text),
                    a.ty,
                ))
            }
            ExprKind::Call(name, args) => self.call(name, args, e.at),
            ExprKind::Index(base, index) => self.index(base, index),
            ExprKind::Field(base, field) => self.field(base, field, e.at),
            ExprKind::ArrayCtor(..) | ExprKind::List(_) => Err(Unsupported::new(
                e.at,
                "array_value",
                "an array value outside a declaration; declare it as a local first",
            )),
        }
    }

    fn ident(&mut self, name: &str, at: At) -> Result<Code, Unsupported> {
        if let Some((slang, ty)) = self.local(name) {
            return Ok(Code::new(slang.clone(), ty.clone()));
        }
        if let Some((slang, ty)) = self.env.varyings.get(name) {
            return Ok(Code::new(format!("gd_vy.{slang}"), ty.clone()));
        }
        if let Some((slang, ty)) = self.env.consts.get(name) {
            return Ok(Code::new(slang.clone(), ty.clone()));
        }
        if let Some(info) = self.env.params.uniforms.get(name) {
            return self.uniform(info, None, at);
        }
        if let Some(b) = builtins::lookup(self.stage, name) {
            return Ok(self.builtin(name, b, at, false));
        }
        Err(Unsupported::new(
            at,
            name,
            format!("`{name}` isn't a variable, uniform or built-in of this stage"),
        ))
    }

    /// A built-in's code, recording its use (and write).
    fn builtin(&mut self, name: &str, b: builtins::Builtin, at: At, write: bool) -> Code {
        if let Some(r) = b.on_use {
            self.note(r.note(at, name));
        }
        if write && let Some(r) = b.on_write {
            self.note(r.note(at, name));
        }
        match name {
            "TIME" => self.used.time = true,
            "INSTANCE_CUSTOM" => self.used.instance_custom = true,
            _ => {}
        }
        let text = match b.access {
            Access::Vertex => {
                self.used.vertex.insert(name.to_owned());
                format!("gd_v.{name}")
            }
            Access::Fragment => {
                self.used.fragment.insert(name.to_owned());
                format!("gd_f.{name}")
            }
            Access::Light => {
                if !write {
                    self.light_read(name, at);
                }
                format!("gd_l.{name}")
            }
            Access::Value(v) => {
                if name == "UV" || name == "UV2" || name == "COLOR" {
                    self.used.vertex.insert(name.to_owned());
                }
                self.used.helpers.extend(functions::helpers_of(v));
                v.to_owned()
            }
        };
        if write {
            self.used.written.insert(name.to_owned());
        }
        Code::new(text, b.ty())
    }

    /// A uniform's value (`index`: an element of an array uniform).
    fn uniform(
        &mut self,
        info: &UniformInfo,
        index: Option<Code>,
        at: At,
    ) -> Result<Code, Unsupported> {
        match &info.kind {
            UniformKind::Value {
                params,
                read,
                count,
            } => match (count, index) {
                (None, None) => Ok(read_element(&params[0], read, &info.ty)),
                (None, Some(i)) => {
                    let whole = read_element(&params[0], read, &info.ty);
                    Ok(Code::new(
                        format!("({})[{}]", whole.text, i.text),
                        whole.ty.element(),
                    ))
                }
                (Some(_), Some(i)) => {
                    self.used.arrays.insert(info.name.clone());
                    let ty = info.ty.element();
                    Ok(Code::new(
                        format!("{}(gd_p, int({}))", array_reader(&info.name), i.text),
                        ty,
                    ))
                }
                (Some(_), None) => Err(Unsupported::new(
                    at,
                    "uniform_array",
                    format!("array uniform `{}` used whole; index it", info.name),
                )),
            },
            UniformKind::Instance(p) => {
                self.used.instance.insert(info.name.clone());
                Ok(Code::new(
                    format!("gd_cx.d.instance({}){}", instance_row(&info.name), p.read),
                    info.ty.clone(),
                ))
            }
            UniformKind::Texture { param, layout, .. } => Ok(Code::new(
                format!("gd_p.{param}"),
                Ty::Sampler(match (layout, &info.ty) {
                    (Some(_), Ty::Sampler(SamplerKind::Volume3D)) => SamplerKind::Volume3D,
                    (Some(_), _) => SamplerKind::Array2D,
                    (None, _) => SamplerKind::Tex2D,
                }),
            )),
            UniformKind::Scene(_) | UniformKind::Unsampled => Err(Unsupported::new(
                at,
                "sampler",
                format!("sampler `{}` used outside texture()", info.name),
            )),
        }
    }

    fn binary(&mut self, op: &'static str, a: &Expr, b: &Expr) -> Result<Code, Unsupported> {
        let (a, b) = (self.expr(a)?, self.expr(b)?);
        let matrix = matches!(a.ty, Ty::Matrix(_)) || matches!(b.ty, Ty::Matrix(_));
        let vector = |t: &Ty| matches!(t, Ty::Vector(..) | Ty::Matrix(_));
        Ok(match op {
            "*" if matrix && (vector(&a.ty) && vector(&b.ty)) => Code::new(
                format!("mul({}, {})", b.text, a.text),
                arithmetic(&a.ty, &b.ty),
            ),
            "==" | "!=" if vector(&a.ty) || vector(&b.ty) => {
                let all = if op == "==" { "all" } else { "any" };
                Code::new(format!("{all}({} {op} {})", a.text, b.text), Ty::BOOL)
            }
            "^^" => Code::new(format!("({} != {})", a.text, b.text), Ty::BOOL),
            "==" | "!=" | "<" | ">" | "<=" | ">=" | "&&" | "||" => {
                Code::new(format!("({} {op} {})", a.text, b.text), Ty::BOOL)
            }
            "+" | "-" | "*" | "/" | "%" => Code::new(
                format!("({} {op} {})", a.text, b.text),
                arithmetic(&a.ty, &b.ty),
            ),
            _ => Code::new(format!("({} {op} {})", a.text, b.text), a.ty),
        })
    }

    fn assign(&mut self, op: &'static str, a: &Expr, b: &Expr) -> Result<Code, Unsupported> {
        if op == "=" {
            self.light_overwrite(a);
        }
        let target = self.lvalue(a)?;
        let value = self.expr(b)?;
        let matrix = matches!(value.ty, Ty::Matrix(_))
            && matches!(target.ty, Ty::Matrix(_) | Ty::Vector(..));
        let text = match op {
            "*=" if matrix => format!("{t} = mul({}, {t})", value.text, t = target.text),
            _ => format!("{} {op} {}", target.text, value.text),
        };
        Ok(Code::new(text, target.ty))
    }

    fn unary(&mut self, op: &'static str, x: &Expr) -> Result<Code, Unsupported> {
        let x = match op {
            "++" | "--" => self.lvalue(x)?,
            _ => self.expr(x)?,
        };
        Ok(Code::new(format!("({op}{})", x.text), x.ty))
    }

    /// An assignable expression, recording which built-in it writes.
    pub(super) fn lvalue(&mut self, e: &Expr) -> Result<Code, Unsupported> {
        match &e.kind {
            ExprKind::Ident(name) if self.local(name).is_none() => {
                if let Some((slang, ty)) = self.env.varyings.get(name) {
                    return Ok(Code::new(format!("gd_vy.{slang}"), ty.clone()));
                }
                match builtins::lookup(self.stage, name) {
                    Some(b)
                        if matches!(
                            b.access,
                            Access::Vertex | Access::Fragment | Access::Light
                        ) =>
                    {
                        Ok(self.builtin(name, b, e.at, true))
                    }
                    Some(_) => Err(Unsupported::new(
                        e.at,
                        name,
                        format!("built-in `{name}` is read-only here"),
                    )),
                    None => self.expr(e),
                }
            }
            ExprKind::Field(base, field) => {
                let base = self.lvalue(base)?;
                self.member(base, field, e.at)
            }
            ExprKind::Index(base, index) => {
                let base = self.lvalue(base)?;
                let i = self.expr(index)?;
                Ok(Code::new(
                    format!("{}[{}]", base.text, i.text),
                    base.ty.element(),
                ))
            }
            _ => self.expr(e),
        }
    }

    fn index(&mut self, base: &Expr, index: &Expr) -> Result<Code, Unsupported> {
        let i = self.expr(index)?;
        if let Some(info) = base
            .ident()
            .filter(|n| self.local(n).is_none())
            .and_then(|n| self.env.params.uniforms.get(n))
        {
            return self.uniform(info, Some(i), base.at);
        }
        let b = self.expr(base)?;
        Ok(Code::new(format!("{}[{}]", b.text, i.text), b.ty.element()))
    }

    fn field(&mut self, base: &Expr, field: &str, at: At) -> Result<Code, Unsupported> {
        if field == "length()" {
            let b = self.expr(base)?;
            return match b.ty {
                Ty::Array(_, Some(n)) => Ok(Code::new(n.to_string(), Ty::INT)),
                _ => Err(Unsupported::new(
                    at,
                    "length",
                    "length() of an unsized array",
                )),
            };
        }
        let b = self.expr(base)?;
        self.member(b, field, at)
    }

    /// `base.field`: a swizzle or a struct field.
    fn member(&mut self, base: Code, field: &str, at: At) -> Result<Code, Unsupported> {
        if let Some(ty) = swizzle(&base.ty, field) {
            return Ok(Code::new(
                format!("{}.{}", base.text, swizzle_xyzw(field)),
                ty,
            ));
        }
        if let Ty::Struct(s) = &base.ty
            && let Some((_, slang, ty)) = self
                .env
                .structs
                .get(s)
                .and_then(|f| f.iter().find(|(n, ..)| n == field))
        {
            return Ok(Code::new(format!("{}.{slang}", base.text), ty.clone()));
        }
        match base.ty {
            Ty::Unknown => Ok(Code::new(
                format!("{}.{}", base.text, swizzle_xyzw(field)),
                Ty::Unknown,
            )),
            _ => Err(Unsupported::new(
                at,
                "field",
                format!("`.{field}` isn't a field or swizzle of {}", base.ty.slang()),
            )),
        }
    }

    fn call(&mut self, name: &str, args: &[Expr], at: At) -> Result<Code, Unsupported> {
        if let Some(code) = self.texture_call(name, args, at)? {
            return Ok(code);
        }
        let lowered = args
            .iter()
            .map(|a| self.expr(a))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(sigs) = self.env.functions.get(name) {
            let sig = sigs
                .iter()
                .find(|s| s.params.len() == lowered.len())
                .unwrap_or(&sigs[0]);
            self.used.calls.insert(name.to_owned());
            let mut list = vec!["gd_cx".to_owned(), "gd_p".to_owned(), "gd_vy".to_owned()];
            list.extend(lowered.iter().map(|c| c.text.clone()));
            return Ok(Code::new(
                format!("{}({})", sig.slang, list.join(", ")),
                sig.ret.clone(),
            ));
        }
        if let Some(code) = self.constructor(name, &lowered, at)? {
            return Ok(code);
        }
        if functions::is_derivative(name) {
            self.pixel_only(at, "takes a screen-space derivative");
        }
        let pairs: Vec<(String, Ty)> = lowered.into_iter().map(|c| (c.text, c.ty)).collect();
        match functions::call(name, &pairs) {
            Some((text, ty)) => {
                self.used.helpers.extend(functions::helpers_of(&text));
                Ok(Code::new(text, ty))
            }
            None => Err(Unsupported::new(
                at,
                name,
                format!(
                    "`{name}` with {} arguments has no Slang translation",
                    pairs.len()
                ),
            )),
        }
    }

    /// A type constructor: vectors, scalars, matrices (diagonal, columns, resized) and structs.
    fn constructor(
        &mut self,
        name: &str,
        args: &[Code],
        at: At,
    ) -> Result<Option<Code>, Unsupported> {
        let ty = Ty::named(name);
        let list = args
            .iter()
            .map(|a| a.text.as_str())
            .collect::<Vec<_>>()
            .join(", ");
        let code = match &ty {
            Ty::Struct(s) if self.env.structs.contains_key(s) => {
                Code::new(format!("{}({list})", slang_name(s)), ty.clone())
            }
            Ty::Struct(_) | Ty::Void | Ty::Unknown | Ty::Sampler(_) | Ty::Array(..) => {
                return Ok(None);
            }
            Ty::Matrix(n) => self.matrix(*n, args, at)?,
            _ => Code::new(format!("{}({list})", ty.slang()), ty.clone()),
        };
        Ok(Some(code))
    }

    fn matrix(&mut self, n: u8, args: &[Code], at: At) -> Result<Code, Unsupported> {
        let ty = Ty::Matrix(n);
        let text = match args {
            [one] if one.ty.width() == Some(1) => {
                let helper = match n {
                    2 => "gd_diag2",
                    3 => "gd_diag3",
                    _ => "gd_diag4",
                };
                self.used.helpers.insert(helper);
                format!("{helper}({})", one.text)
            }
            [one] => match one.ty {
                Ty::Matrix(m) => resize(&one.text, m, n),
                _ => {
                    return Err(Unsupported::new(
                        at,
                        "matrix",
                        "a matrix from one non-scalar",
                    ));
                }
            },
            _ => {
                let list = args
                    .iter()
                    .map(|a| a.text.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                format!("{}({list})", ty.slang())
            }
        };
        Ok(Code::new(text, ty))
    }

    /// `texture()` and its relatives over a sampler (`None`: not a texture function).
    fn texture_call(
        &mut self,
        name: &str,
        args: &[Expr],
        at: At,
    ) -> Result<Option<Code>, Unsupported> {
        let kind = match name {
            "texture" | "textureLod" | "textureGrad" | "textureProj" | "textureProjLod" => name,
            "texelFetch" | "textureSize" | "textureQueryLod" | "textureQueryLevels"
            | "textureGather" => name,
            _ => return Ok(None),
        };
        let Some(sampler) = args.first() else {
            return Err(Unsupported::new(
                at,
                name,
                format!("{name}() without a sampler"),
            ));
        };
        if let Some(scene) = self.scene_sampler(sampler, at) {
            // A canvas item reads the screen's colour as a post-process material (M21 21.61).
            if self.env.ui && scene != SceneTex::Color {
                return Ok(Some(self.ui_scene_read(scene, kind, at)));
            }
            let rest = args[1..]
                .iter()
                .map(|a| self.expr(a))
                .collect::<Result<Vec<_>, _>>()?;
            return Ok(Some(self.scene_sample(scene, kind, &rest, at)));
        }
        if let Some(code) = self.unsampled(kind, sampler, at) {
            return Ok(Some(code));
        }
        let s = self.expr(sampler)?;
        let clamp = sampler
            .ident()
            .and_then(|n| self.env.params.uniforms.get(n))
            .is_some_and(|u| matches!(u.kind, UniformKind::Texture { clamp: true, .. }));
        let rest = args[1..]
            .iter()
            .map(|a| self.expr(a))
            .collect::<Result<Vec<_>, _>>()?;
        if !explicit_level(kind) && self.stage != Stage::Light {
            self.pixel_only(at, SAMPLES_TEXTURE);
        }
        if let Some(layout) = self.array_layout(sampler) {
            if s.ty == Ty::Sampler(SamplerKind::Volume3D) {
                return Ok(Some(
                    self.volume_sample(kind, &s, &layout, &rest, clamp, at),
                ));
            }
            return Ok(Some(self.layer_sample(kind, &s, &layout, &rest, clamp, at)));
        }
        let uv = |c: &Code| match clamp {
            true => format!("saturate({})", c.text),
            false => c.text.clone(),
        };
        let read = |method: &str, uv: String, extra: &str| {
            Code::new(
                format!("gd_cx.d.{method}({}, {uv}{extra})", s.text),
                Ty::vec(4),
            )
        };
        let projected = |c: &Code| {
            let w = match c.ty.width() {
                Some(3) => "z",
                _ => "w",
            };
            Code::new(format!("({}.xy / {}.{w})", c.text, c.text), Ty::vec(2))
        };
        // An implicit-level sample; `light()` has no derivatives, so it reads the full-size level
        // (M21 21.66; as the engine's own ramp textures are read per light).
        let implicit = |l: &mut Self, uv: String| match l.stage {
            Stage::Light => {
                l.note(Note::new(
                    at,
                    NoteKind::Approximated,
                    kind,
                    "light() reads the texture's full-size level (no derivatives per light)",
                ));
                read("sample_level", uv, ", 0.0")
            }
            Stage::Function if l.env.light => {
                l.used.helpers.insert(LIGHT_PASS);
                let level = read("sample_level", uv.clone(), ", 0.0");
                let sample = read("sample", uv, "");
                Code::new(
                    format!("({LIGHT_PASS} ? {} : {})", level.text, sample.text),
                    Ty::vec(4),
                )
            }
            _ => read("sample", uv, ""),
        };
        match (kind, rest.as_slice()) {
            ("texture", [c, ..]) if self.stage == Stage::Light => {
                match varying_read(&c.text).filter(|_| c.ty == Ty::vec(2)) {
                    // A varying UV (M21 21.85): sampled at the level the pixel's footprint picks,
                    // from the derivatives the pixel entry left (Godot runs light() per pixel).
                    Some(field) => {
                        self.used.light_grads.insert(field.to_owned());
                        let path = &c.text["gd_vy.".len()..];
                        Ok(Some(read(
                            "sample_grad",
                            uv(c),
                            &format!(", gd_light_dx.{path}, gd_light_dy.{path}"),
                        )))
                    }
                    None => Ok(Some(implicit(self, uv(c)))),
                }
            }
            ("texture", [c, ..]) => Ok(Some(implicit(self, uv(c)))),
            // Unreal's Texture Sample MipValueMode MipLevel and Derivative (M21 21.52).
            ("textureLod", [c, lod, ..]) => Ok(Some(read(
                "sample_level",
                uv(c),
                &format!(", float({})", lod.text),
            ))),
            ("textureGrad", [c, dx, dy, ..]) => Ok(Some(read(
                "sample_grad",
                uv(c),
                &format!(", {}, {}", dx.text, dy.text),
            ))),
            ("textureProj", [c, ..]) => Ok(Some(implicit(self, uv(&projected(c))))),
            ("textureProjLod", [c, lod, ..]) => Ok(Some(read(
                "sample_level",
                uv(&projected(c)),
                &format!(", float({})", lod.text),
            ))),
            // HLSL `GetDimensions` and `Load`, as Unreal's custom nodes call them (M21 21.64).
            ("textureSize", [lod, ..]) => Ok(Some(Code::new(
                format!("int2(gd_cx.d.texture_size({}, uint({})))", s.text, lod.text),
                Ty::Vector(Scalar::Int, 2),
            ))),
            ("texelFetch", [texel, lod, ..]) => Ok(Some(Code::new(
                format!(
                    "gd_cx.d.load({}, int2({}), uint({}))",
                    s.text, texel.text, lod.text
                ),
                Ty::vec(4),
            ))),
            _ => {
                self.pixel_only(at, SAMPLES_TEXTURE);
                self.note(Note::new(
                    at,
                    NoteKind::NeedsAgent,
                    kind,
                    format!("{kind}() has no engine equivalent; a neutral value stands in"),
                ));
                Ok(Some(match kind {
                    "textureSize" => Code::new("int2(1)", Ty::Vector(Scalar::Int, 2)),
                    "textureQueryLevels" => Code::new("1", Ty::INT),
                    "textureQueryLod" => Code::new("float2(0.0)", Ty::vec(2)),
                    _ => Code::new("float4(0.0)", Ty::vec(4)),
                }))
            }
        }
    }

    /// The scene read `sampler` names (M21 21.15): a `hint_screen_texture` or
    /// `hint_depth_texture` uniform, or Godot 3's `SCREEN_TEXTURE` and `DEPTH_TEXTURE` (noted).
    fn scene_sampler(&mut self, sampler: &Expr, at: At) -> Option<SceneTex> {
        let name = sampler.ident().filter(|n| self.local(n).is_none())?;
        if let Some(info) = self.env.params.uniforms.get(name) {
            return match info.kind {
                UniformKind::Scene(s) if s != SceneTex::NormalRoughness => Some(s),
                _ => None,
            };
        }
        let scene = SceneTex::builtin(name)?;
        let message = match scene {
            SceneTex::Depth => format!(
                "{name} is Godot 3's: it reads the engine's reverse-Z depth, which Godot 4's \
                 hint_depth_texture idiom linearises but Godot 3's (forward Z, ndc = depth * 2 - 1) \
                 doesn't; rewrite the linearisation for Godot 4"
            ),
            _ => format!("{name} is Godot 3's; it reads the scene colour as hint_screen_texture"),
        };
        let kind = match scene {
            SceneTex::Depth => NoteKind::NeedsAgent,
            _ => NoteKind::Approximated,
        };
        self.note(Note::new(at, kind, name, message));
        Some(scene)
    }

    /// `kind` (`texture()` and its relatives) over scene read `scene` with arguments `rest`
    /// after the sampler.
    fn scene_sample(&mut self, scene: SceneTex, kind: &str, rest: &[Code], at: At) -> Code {
        self.pixel_only(at, "reads the scene");
        self.used.scene = true;
        let uv = match (kind, rest) {
            ("textureSize", _) => {
                return Code::new("int2(gd_cx.i.viewport)", Ty::Vector(Scalar::Int, 2));
            }
            ("texture" | "textureLod" | "textureGrad", [c, ..]) => c.text.clone(),
            ("textureProj" | "textureProjLod", [c, ..]) => {
                let w = if c.ty.width() == Some(3) { "z" } else { "w" };
                format!("({}.xy / {}.{w})", c.text, c.text)
            }
            ("texelFetch", [c, ..]) => {
                format!("((float2({}) + 0.5) / gd_cx.i.viewport)", c.text)
            }
            _ => {
                self.note(Note::new(
                    at,
                    NoteKind::NeedsAgent,
                    kind,
                    format!("{kind}() of the scene has no engine equivalent; zero stands in"),
                ));
                return Code::new("float4(0.0)", Ty::vec(4));
            }
        };
        if scene == SceneTex::Color && lod_above_zero(kind, rest) {
            self.note(Note::new(
                at,
                NoteKind::Approximated,
                kind,
                format!(
                    "{kind}: the scene colour copy has no mip levels; its full resolution is read"
                ),
            ));
        }
        let read = scene.read(&uv);
        debug_assert!(read.is_some(), "scene_sampler gives only colour and depth");
        Code::new(read.unwrap_or_else(|| "float4(0.0)".to_owned()), Ty::vec(4))
    }

    /// A scene read in a canvas item (M21 21.59): a UI material draws over the finished frame or
    /// into a render target, with no copy of the scene behind it; the scene's stand-in, noted.
    fn ui_scene_read(&mut self, scene: SceneTex, kind: &str, at: At) -> Code {
        let value = scene.stand_in();
        self.note(Note::new(
            at,
            NoteKind::NeedsAgent,
            kind,
            format!(
                "{kind}() of the screen: a UI material has no scene behind it (Unreal: a \
                 post-process material, or a scene capture into a render target the material \
                 samples); {value} stands in"
            ),
        ));
        match kind {
            "textureSize" => Code::new("int2(gd_cx.i.viewport)", Ty::Vector(Scalar::Int, 2)),
            _ => Code::new(value, Ty::vec(4)),
        }
    }

    /// The layout parameter of the texture array `sampler` names (M21 21.40).
    fn array_layout(&self, sampler: &Expr) -> Option<String> {
        let info = sampler
            .ident()
            .filter(|n| self.local(n).is_none())
            .and_then(|n| self.env.params.uniforms.get(n))?;
        match &info.kind {
            UniformKind::Texture { layout, .. } => layout.clone(),
            _ => None,
        }
    }

    /// `kind` over texture array `s` (layout parameter `layout`) with arguments `rest`: layer
    /// `uv.z` read through the packed array's `sample_layer`.
    fn layer_sample(
        &mut self,
        kind: &str,
        s: &Code,
        layout: &str,
        rest: &[Code],
        clamp: bool,
        at: At,
    ) -> Code {
        let read = |helper: &str, c: &Code, extra: &str| {
            let uv = match clamp {
                true => format!("saturate(({}).xy)", c.text),
                false => format!("({}).xy", c.text),
            };
            Code::new(
                format!(
                    "{helper}(gd_cx.d, {}, gd_p.{layout}, {uv}, ({}).z{extra})",
                    s.text, c.text
                ),
                Ty::vec(4),
            )
        };
        match (kind, rest) {
            ("texture", [c, ..]) => read("sample_layer", c, ""),
            ("textureLod", [c, lod, ..]) => {
                read("sample_layer_level", c, &format!(", float({})", lod.text))
            }
            ("textureGrad", [c, dx, dy, ..]) => read(
                "sample_layer_grad",
                c,
                &format!(", ({}).xy, ({}).xy", dx.text, dy.text),
            ),
            ("textureSize", _) => Code::new(
                format!("int3(1, 1, int(gd_p.{layout}.x))"),
                Ty::Vector(Scalar::Int, 3),
            ),
            _ => {
                self.note(Note::new(
                    at,
                    NoteKind::NeedsAgent,
                    kind,
                    format!("{kind}() of a texture array has no engine equivalent; zero stands in"),
                ));
                Code::new("float4(0.0)", Ty::vec(4))
            }
        }
    }

    /// `kind` over volume `s` (layout parameter `layout`, M21 21.59) with arguments `rest`:
    /// `uvw` read through the packed slices' `sample_volume` (trilinear across slices, wrapping
    /// in depth unless clamped).
    fn volume_sample(
        &mut self,
        kind: &str,
        s: &Code,
        layout: &str,
        rest: &[Code],
        clamp: bool,
        at: At,
    ) -> Code {
        let uvw = |c: &Code| match clamp {
            true => format!("saturate(({}).xyz)", c.text),
            false => format!("({}).xyz", c.text),
        };
        let read = |helper: &str, c: &Code, extra: &str| {
            Code::new(
                format!(
                    "{helper}(gd_cx.d, {}, gd_p.{layout}, {}{extra})",
                    s.text,
                    uvw(c)
                ),
                Ty::vec(4),
            )
        };
        match (kind, rest) {
            ("texture", [c, ..]) => read("sample_volume", c, ""),
            ("textureLod", [c, lod, ..]) => {
                read("sample_volume_level", c, &format!(", float({})", lod.text))
            }
            ("textureSize", _) => Code::new(
                format!("int3(int(gd_p.{layout}.y), int(gd_p.{layout}.y), int(gd_p.{layout}.x))"),
                Ty::Vector(Scalar::Int, 3),
            ),
            _ => {
                self.note(Note::new(
                    at,
                    NoteKind::NeedsAgent,
                    kind,
                    format!("{kind}() of a volume has no engine equivalent; zero stands in"),
                ));
                Code::new("float4(0.0)", Ty::vec(4))
            }
        }
    }

    fn unsampled(&mut self, kind: &str, sampler: &Expr, at: At) -> Option<Code> {
        let info = sampler
            .ident()
            .filter(|n| self.local(n).is_none())
            .and_then(|n| self.env.params.uniforms.get(n))?;
        let value = match &info.kind {
            UniformKind::Scene(scene) => scene.stand_in(),
            UniformKind::Unsampled => "float4(0.0)",
            _ => return None,
        };
        self.note(Note::new(
            at,
            NoteKind::NeedsAgent,
            info.name.clone(),
            format!("{kind}({}): {value} stands in", info.name),
        ));
        Some(match kind {
            "textureSize" => Code::new("int2(1)", Ty::Vector(Scalar::Int, 2)),
            _ => Code::new(value, Ty::vec(4)),
        })
    }
}

/// Whether sampling function `kind` names its level itself (an explicit level or gradients), so
/// needs no pixel-stage derivatives (M21 21.52).
fn explicit_level(kind: &str) -> bool {
    matches!(
        kind,
        "textureLod" | "textureGrad" | "textureProjLod" | "textureSize" | "texelFetch"
    )
}

/// Whether a scene colour read `kind` with arguments `rest` asks for a coarser level than the
/// full image (a level-of-detail other than a literal 0, or explicit gradients).
fn lod_above_zero(kind: &str, rest: &[Code]) -> bool {
    match kind {
        "textureLod" | "textureProjLod" => {
            !matches!(rest.get(1).map(|c| c.text.as_str()), Some("0.0" | "0"))
        }
        "textureGrad" => true,
        _ => false,
    }
}

/// A literal in Slang.
fn literal(l: Lit) -> Code {
    match l {
        Lit::Float(f) => Code::new(float(f), Ty::FLOAT),
        Lit::Int(i, false) => Code::new(i.to_string(), Ty::INT),
        Lit::Int(i, true) => Code::new(format!("{i}u"), Ty::Scalar(Scalar::Uint)),
        Lit::Bool(b) => Code::new(b.to_string(), Ty::BOOL),
    }
}

/// A float literal that always reads as a float.
pub fn float(f: f64) -> String {
    match f.is_finite() {
        false => "0.0".to_owned(),
        true if f.fract() == 0.0 && f.abs() < 1e15 => format!("{f:.1}"),
        true => format!("{f:?}"),
    }
}

/// An element of a value uniform read from its parameters.
fn read_element(columns: &[String], read: &Read, ty: &Ty) -> Code {
    let p = |c: &String| format!("gd_p.{c}");
    let ty = match ty {
        Ty::Array(inner, _) => (**inner).clone(),
        t => t.clone(),
    };
    let text = match read {
        Read::Plain => p(&columns[0]),
        Read::Narrow(sw) => format!("{}{sw}", p(&columns[0])),
        Read::Convert(t) if t.scalar() == Some(Scalar::Bool) => match t.width() {
            Some(1) => format!("({} != 0.0)", p(&columns[0])),
            _ => format!(
                "({} != {}(0.0))",
                p(&columns[0]),
                Ty::vec(t.width().unwrap_or(1)).slang()
            ),
        },
        Read::Convert(t) => format!("{}({})", t.slang(), p(&columns[0])),
        Read::Matrix(n) => format!(
            "float{n}x{n}({})",
            columns.iter().map(p).collect::<Vec<_>>().join(", ")
        ),
    };
    Code::new(text, ty)
}

/// The reader function of array uniform `name`.
pub fn array_reader(name: &str) -> String {
    format!("gd_u_{name}")
}

/// A matrix resized from `m` to `n` (Godot keeps the upper-left; new diagonal entries are 1).
fn resize(text: &str, m: u8, n: u8) -> String {
    let column = |i: u8| -> String {
        let src = format!("{text}[{i}]");
        match (i < m, n.cmp(&m)) {
            (true, std::cmp::Ordering::Less) => format!("{src}.{}", &"xyzw"[..usize::from(n)]),
            (true, std::cmp::Ordering::Equal) => src,
            (true, std::cmp::Ordering::Greater) => {
                let pad = (m..n).map(|_| "0.0").collect::<Vec<_>>().join(", ");
                format!("float{n}({src}, {pad})")
            }
            (false, _) => {
                let unit = (0..n)
                    .map(|k| if k == i { "1.0" } else { "0.0" })
                    .collect::<Vec<_>>();
                format!("float{n}({})", unit.join(", "))
            }
        }
    };
    let cols = (0..n).map(column).collect::<Vec<_>>().join(", ");
    format!("float{n}x{n}({cols})")
}

/// The constant holding per-instance parameter `name`'s block row (written once the stand-in
/// fixes the rows).
pub fn instance_row(name: &str) -> String {
    format!("gd_row_{name}")
}

/// `light()`'s outputs (M21 21.16): it runs once per light from zero and the lights are summed,
/// so code that reads or overwrites the sum so far is approximated.
impl Lower<'_> {
    /// A read of a light output: this light's part only.
    fn light_read(&mut self, name: &str, at: At) {
        if builtins::LIGHT_OUTPUTS.iter().any(|(o, _)| *o == name) {
            self.note(Note::new(
                at,
                NoteKind::Approximated,
                name,
                format!(
                    "{name} is read: each light's light() starts it at zero and the lights are \
                     summed, so it holds this light's part, not the lights' sum so far"
                ),
            ));
        }
    }

    /// `OUTPUT = ...` (not `+=`): Godot keeps only the last light's; every light's is summed.
    fn light_overwrite(&mut self, target: &Expr) {
        let Some(name) = target.ident() else {
            return;
        };
        let output = builtins::LIGHT_OUTPUTS.iter().any(|(o, _)| *o == name);
        if self.stage == Stage::Light && output && self.local(name).is_none() {
            self.note(Note::new(
                target.at,
                NoteKind::Approximated,
                name,
                format!(
                    "{name} is assigned, not added to: Godot keeps the last light's value; \
                     here every light's is summed (as `+=`)"
                ),
            ));
        }
    }
}
