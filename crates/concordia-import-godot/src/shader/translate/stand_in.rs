//! The CPU stand-in graph of a translated shader: `fragment()`'s straight-line assignments
//! followed symbolically into material-graph nodes (uniforms as `param.*` nodes named like their
//! parameters, `texture()` as `texture.sample`, arithmetic and common functions as math nodes).
//! It `Matches` the Slang when every drive is followed; anything else (control flow, calls,
//! built-ins the graph lacks, the vertex offset) falls back to a constant, and the stand-in is
//! `Approximate` with the reason.

use std::collections::BTreeMap;

use concordia_graph::{Input, Literal, Node};
use concordia_material_graph::{
    INSTANCE_CUSTOM_OP, LIGHT_DIFFUSE, LIGHT_SPECULAR, PIXEL_DEPTH_OFFSET, PIXEL_FOG, ShaderGraph,
    StandIn, WORLD_POSITION_OFFSET,
};

use super::domains::{self, ShaderKind};
use super::lower::Env;

use super::params::{InstanceParam, Read, SceneTex, UniformKind};
use super::types::swizzle_xyzw;
use crate::shader::ast::{Expr, ExprKind, Function, Lit, ParamDir, Shader, Stmt, StmtKind};

/// The per-channel tolerance a followed stand-in is checked to.
pub const TOLERANCE: f32 = 0.02;

/// The stand-in's constants where the code isn't followed (Godot's defaults, or what the
/// importer guesses from the uniforms' names).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Nearest {
    /// Linear base colour and alpha.
    pub base_color: [f32; 4],
    /// Metalness.
    pub metallic: f32,
    /// Roughness.
    pub roughness: f32,
    /// Emission.
    pub emissive: [f32; 3],
}

impl Default for Nearest {
    fn default() -> Self {
        Self {
            base_color: [1.0; 4],
            metallic: 0.0,
            roughness: 1.0,
            emissive: [0.0; 3],
        }
    }
}

/// A followed value: a graph input and its width.
#[derive(Debug, Clone, PartialEq)]
struct Val {
    input: Input,
    width: u8,
}

/// The stand-in graph driving exactly `drives`, and how it compares with the Slang.
pub fn build(
    shader: &Shader,
    kind: ShaderKind,
    env: &Env,
    drives: &[String],
    nearest: &Nearest,
) -> (ShaderGraph, StandIn) {
    let mut b = Builder {
        env,
        shader,
        kind,
        depth: 0,
        graph: ShaderGraph::default(),
        next: 0,
        vars: BTreeMap::new(),
        why: Vec::new(),
    };
    if let Some(f) = shader.function(kind.entry()) {
        b.body(&f.body);
    }
    for target in drives {
        let input = b.drive(target, nearest);
        b.graph.drives.insert(target.clone(), input);
    }
    let stand_in = match b.why.is_empty() {
        true => StandIn::Matches {
            tolerance: TOLERANCE,
        },
        false => {
            b.why.sort();
            b.why.dedup();
            StandIn::Approximate {
                reason: b.why.join("; "),
            }
        }
    };
    (b.graph, stand_in)
}

/// A stand-in of constants only (when the followed one doesn't check).
pub fn constants(drives: &[String], nearest: &Nearest, why: &str) -> (ShaderGraph, StandIn) {
    let mut graph = ShaderGraph::default();
    for target in drives {
        graph
            .drives
            .insert(target.clone(), fallback(target, nearest));
    }
    let reason = format!("constant stand-in ({why})");
    (graph, StandIn::Approximate { reason })
}

/// A drive's constant.
fn fallback(target: &str, nearest: &Nearest) -> Input {
    let field = target.rsplit('.').next().unwrap_or(target);
    let lit = match field {
        "base_color" => Literal::Vec4(nearest.base_color),
        "metallic" => Literal::Float(f64::from(nearest.metallic)),
        "roughness" => Literal::Float(f64::from(nearest.roughness)),
        "specular" => Literal::Float(0.5),
        "occlusion" => Literal::Float(1.0),
        "normal" => Literal::Vec3([0.0, 0.0, 1.0]),
        "emissive" => Literal::Vec3(nearest.emissive),
        "density" => Literal::Float(1.0),
        "depth_offset" => Literal::Float(0.0),
        "fog" => Literal::Vec4([0.0; 4]),
        _ => Literal::Vec3([0.0; 3]),
    };
    Input::Value(lit)
}

/// How deep calls are followed.
const MAX_INLINE: usize = 8;

struct Builder<'e> {
    env: &'e Env,
    shader: &'e Shader,
    /// The kind of material (its stage function, outputs and built-ins).
    kind: ShaderKind,
    /// Calls being followed.
    depth: usize,
    graph: ShaderGraph,
    next: usize,
    /// Followed locals and outputs by name (absent: not followed).
    vars: BTreeMap<String, Option<Val>>,
    /// Why it isn't followed exactly.
    why: Vec<String>,
}

impl Builder<'_> {
    fn node(&mut self, op: &str, inputs: Vec<(&str, Input)>) -> String {
        let name = format!("gd_n{}", self.next);
        self.next += 1;
        let inputs = inputs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
        self.graph.nodes.insert(
            name.clone(),
            Node {
                op: op.to_owned(),
                inputs,
            },
        );
        name
    }

    fn body(&mut self, stmts: &[Stmt]) {
        for s in stmts {
            if !self.stmt(s) {
                let mut assigned = Vec::new();
                assigned_in(s, &mut assigned);
                for name in assigned {
                    self.vars.insert(name, None);
                }
                self.why
                    .push("fragment() has control flow the stand-in doesn't follow".into());
            }
        }
    }

    /// Follows a straight-line statement; `false` when it can't.
    fn stmt(&mut self, s: &Stmt) -> bool {
        match &s.kind {
            StmtKind::Decl(decls) => {
                for d in decls {
                    let v = d.init.as_ref().and_then(|e| self.eval(e));
                    self.vars.insert(d.name.clone(), v);
                }
                true
            }
            StmtKind::Expr(e) => match &e.kind {
                ExprKind::Assign(op, target, value) => match target.ident() {
                    Some(name) => {
                        let v = self.assigned(name, op, value);
                        self.vars.insert(name.to_owned(), v);
                        true
                    }
                    None => false,
                },
                _ => {
                    let mut written = Vec::new();
                    assigned_expr(e, &mut written);
                    written.is_empty()
                }
            },
            StmtKind::Empty => true,
            _ => false,
        }
    }

    fn assigned(&mut self, name: &str, op: &str, value: &Expr) -> Option<Val> {
        let v = self.eval(value)?;
        let math = match op {
            "=" => return Some(v),
            "+=" => "math.add",
            "-=" => "math.sub",
            "*=" => "math.mul",
            "/=" => "math.div",
            _ => return None,
        };
        let old = self.ident(name)?;
        Some(self.binary(math, old, v))
    }

    fn binary(&mut self, op: &str, a: Val, b: Val) -> Val {
        let width = a.width.max(b.width);
        let n = self.node(op, vec![("a", a.input), ("b", b.input)]);
        link(n, "out", width)
    }

    fn eval(&mut self, e: &Expr) -> Option<Val> {
        match &e.kind {
            ExprKind::Lit(Lit::Float(f)) => Some(lit(Literal::Float(*f), 1)),
            ExprKind::Lit(Lit::Int(i, _)) => Some(lit(Literal::Float(*i as f64), 1)),
            ExprKind::Ident(name) => self.ident(name),
            ExprKind::Unary("-", x) => {
                let x = self.eval(x)?;
                let n = self.node("math.neg", vec![("x", x.input)]);
                Some(link(n, "out", x.width))
            }
            ExprKind::Binary(op, a, b) => {
                let math = match *op {
                    "+" => "math.add",
                    "-" => "math.sub",
                    "*" => "math.mul",
                    "/" => "math.div",
                    _ => return None,
                };
                let (a, b) = (self.eval(a)?, self.eval(b)?);
                Some(self.binary(math, a, b))
            }
            ExprKind::Field(base, field) => {
                let base = self.eval(base)?;
                self.swizzle(base, field)
            }
            ExprKind::Call(name, args) => self.call(name, args),
            _ => None,
        }
    }

    fn ident(&mut self, name: &str) -> Option<Val> {
        if let Some(v) = self.vars.get(name) {
            return v.clone();
        }
        if let Some(v) = self.env.values.eval(&Expr {
            kind: ExprKind::Ident(name.to_owned()),
            at: Default::default(),
        }) {
            return constant(&v.flatten());
        }
        if let Some(info) = self.env.params.uniforms.get(name) {
            return self.uniform(info);
        }
        if name == "COLOR" && vertex_writes(self.shader, name) {
            self.why
                .push("vertex() writes COLOR, which isn't followed on the CPU".into());
            return None;
        }
        if let Some((op, width)) = domains::stand_in_op(self.kind, name) {
            let n = self.node(op, Vec::new());
            return Some(link(n, "out", width));
        }
        let op = match name {
            "UV" => Some("input.uv0"),
            "UV2" => Some("input.uv1"),
            "TIME" => Some("input.time"),
            "VIEW" => Some("input.view"),
            "VIEWPORT_SIZE" => Some("input.view_size"),
            "SCREEN_UV" => Some("scene.screen_uv"),
            "COLOR" => Some("input.vertex_color"),
            "INSTANCE_CUSTOM" => Some(INSTANCE_CUSTOM_OP),
            _ => None,
        };
        if let Some(op) = op {
            let width = match name {
                "UV" | "UV2" | "VIEWPORT_SIZE" | "SCREEN_UV" => 2,
                "TIME" => 1,
                "INSTANCE_CUSTOM" | "COLOR" => 4,
                _ => 3,
            };
            let n = self.node(op, Vec::new());
            if name == "VIEW" {
                // Godot's VIEW is in view space.
                let turned = self.node(
                    "transform.world_to_view_vector",
                    vec![("value", link(n, "out", 3).input)],
                );
                return Some(link(turned, "out", 3));
            }
            return Some(link(n, "out", width));
        }
        output_default(name)
    }

    /// A uniform as a `param.*` node named like its parameter (so overrides reach it), or a
    /// per-instance one as its `instance.*` node.
    fn uniform(&mut self, info: &super::params::UniformInfo) -> Option<Val> {
        if let UniformKind::Instance(p) = &info.kind {
            let v = instance_node(&mut self.graph, &info.name, p);
            return match p.read {
                ".xyz" => self.swizzle(v, "xyz"),
                _ => Some(v),
            };
        }
        let UniformKind::Value {
            params,
            read,
            count: None,
        } = &info.kind
        else {
            return None;
        };
        let param = params.first()?.first()?.clone();
        let value = self.env.params.header.get(&param)?.default.clone();
        let (op, width) = match (&value, read) {
            (concordia_material_graph::ParamValue::Float(_), Read::Plain) => ("param.float", 1),
            (
                concordia_material_graph::ParamValue::Color(_)
                | concordia_material_graph::ParamValue::Vec4(_),
                Read::Plain,
            ) => ("param.color", 4),
            (concordia_material_graph::ParamValue::Color(_), Read::Narrow(_)) => ("param.color", 4),
            _ => return None,
        };
        if !self.graph.nodes.contains_key(&param) {
            self.graph.nodes.insert(
                param.clone(),
                Node {
                    op: op.to_owned(),
                    inputs: BTreeMap::new(),
                },
            );
        }
        let v = link(param, "out", width);
        match read {
            Read::Narrow(sw) => self.swizzle(v, sw.trim_start_matches('.')),
            _ => Some(v),
        }
    }

    fn swizzle(&mut self, base: Val, field: &str) -> Option<Val> {
        let field = swizzle_xyzw(field);
        let comps: Vec<usize> = field
            .chars()
            .map(|c| "xyzw".find(c))
            .collect::<Option<_>>()?;
        if comps.iter().any(|&c| c >= usize::from(base.width))
            || comps.is_empty()
            || comps.len() > 4
        {
            return None;
        }
        let split = self.node("vector.split", vec![("v", base.input)]);
        let out = |c: usize| &"xyzw"[c..=c];
        if comps.len() == 1 {
            return Some(link(split, out(comps[0]), 1));
        }
        let pins = ["x", "y", "z", "w"];
        let inputs = comps
            .iter()
            .enumerate()
            .map(|(i, &c)| (pins[i], Input::Link(split.clone(), out(c).to_owned())))
            .collect();
        let combine = self.node("vector.combine", inputs);
        let output = &"xyzw"[..comps.len()];
        let width = u8::try_from(comps.len()).ok()?;
        Some(link(
            combine,
            if width == 4 { "xyzw" } else { output },
            width,
        ))
    }

    fn call(&mut self, name: &str, args: &[Expr]) -> Option<Val> {
        if name == "texture" {
            return self.texture(args);
        }
        let vals = args
            .iter()
            .map(|a| self.eval(a))
            .collect::<Option<Vec<_>>>()?;
        if let Some(f) = self.shader.function(name) {
            return self.inline(f, vals);
        }
        if let Some(n) = name.strip_prefix("vec").and_then(|n| n.parse::<u8>().ok()) {
            return self.vector(n, vals);
        }
        if name == "float" && vals.len() == 1 {
            return vals.into_iter().next();
        }
        let (op, pins): (&str, &[&str]) = match name {
            "sin" => ("math.sin", &["x"]),
            "cos" => ("math.cos", &["x"]),
            "abs" => ("math.abs", &["x"]),
            "floor" => ("math.floor", &["x"]),
            "fract" => ("math.frac", &["x"]),
            "sqrt" => ("math.sqrt", &["x"]),
            "min" => ("math.min", &["a", "b"]),
            "max" => ("math.max", &["a", "b"]),
            "pow" => ("math.pow", &["x", "e"]),
            "mix" => ("math.lerp", &["a", "b", "t"]),
            "clamp" => ("math.clamp", &["x", "lo", "hi"]),
            "step" => ("math.step", &["edge", "x"]),
            "smoothstep" => ("math.smoothstep", &["lo", "hi", "x"]),
            _ => return None,
        };
        if pins.len() != vals.len() {
            return None;
        }
        let width = vals.iter().map(|v| v.width).max().unwrap_or(1);
        let inputs = pins
            .iter()
            .copied()
            .zip(vals.into_iter().map(|v| v.input))
            .collect();
        let n = self.node(op, inputs);
        Some(link(n, "out", width))
    }

    /// A call to the shader's own function whose body is straight-line code ending in `return`,
    /// followed with its arguments bound to its parameters.
    fn inline(&mut self, f: &Function, vals: Vec<Val>) -> Option<Val> {
        let by_value = f.params.iter().all(|p| p.dir == ParamDir::In);
        let (last, rest) = f.body.split_last()?;
        let StmtKind::Return(Some(result)) = &last.kind else {
            return None;
        };
        if !by_value || f.params.len() != vals.len() || self.depth >= MAX_INLINE {
            return None;
        }
        let bound = f
            .params
            .iter()
            .map(|p| p.name.clone())
            .zip(vals.into_iter().map(Some));
        let outer = std::mem::replace(&mut self.vars, bound.collect());
        self.depth += 1;
        let value = match rest.iter().all(|s| self.stmt(s)) {
            true => self.eval(result),
            false => None,
        };
        self.depth -= 1;
        self.vars = outer;
        value
    }

    /// `vecN(...)`: a constant, or `vector.combine` of the arguments' components.
    fn vector(&mut self, n: u8, vals: Vec<Val>) -> Option<Val> {
        let literals: Option<Vec<f32>> = vals
            .iter()
            .map(literal_parts)
            .collect::<Option<Vec<_>>>()
            .map(|v| v.concat());
        if let Some(parts) = literals {
            let parts = match parts.len() {
                1 => vec![parts[0]; usize::from(n)],
                _ => parts,
            };
            return constant(&parts.iter().map(|x| f64::from(*x)).collect::<Vec<_>>())
                .filter(|v| v.width == n);
        }
        let mut comps: Vec<Input> = Vec::new();
        for v in vals {
            match v.width {
                1 => comps.push(v.input),
                w => {
                    let split = self.node("vector.split", vec![("v", v.input)]);
                    for c in 0..usize::from(w) {
                        comps.push(Input::Link(split.clone(), "xyzw"[c..=c].to_owned()));
                    }
                }
            }
        }
        if comps.len() == 1 {
            comps = vec![comps[0].clone(); usize::from(n)];
        }
        if comps.len() != usize::from(n) {
            return None;
        }
        let pins = ["x", "y", "z", "w"];
        let inputs = pins.iter().copied().zip(comps).collect();
        let combine = self.node("vector.combine", inputs);
        let output = match n {
            2 => "xy",
            3 => "xyz",
            _ => "xyzw",
        };
        Some(link(combine, output, n))
    }

    /// `texture(sampler, uv)` over a texture parameter or the screen texture.
    fn texture(&mut self, args: &[Expr]) -> Option<Val> {
        let [sampler, uv] = args else { return None };
        if self.reads_screen(sampler) {
            let uv = self.eval(uv)?;
            let color = self.node("scene.color", vec![("uv", uv.input)]);
            return self.vector(4, vec![link(color, "out", 3), lit(Literal::Float(1.0), 1)]);
        }
        let info = self.env.params.uniforms.get(sampler.ident()?)?;
        let UniformKind::Texture {
            param,
            clamp: false,
            layout: None,
            ..
        } = &info.kind
        else {
            return None;
        };
        let uv = self.eval(uv)?;
        if !self.graph.nodes.contains_key(param) {
            let default = match &self.env.params.header.get(param)?.default {
                concordia_material_graph::ParamValue::Texture(t) => t.clone(),
                _ => return None,
            };
            let inputs =
                BTreeMap::from([("texture".to_owned(), Input::Value(Literal::Text(default)))]);
            self.graph.nodes.insert(
                param.clone(),
                Node {
                    op: "param.texture".to_owned(),
                    inputs,
                },
            );
        }
        let n = self.node(
            "texture.sample",
            vec![
                ("texture", Input::Link(param.clone(), "out".into())),
                ("uv", uv.input),
            ],
        );
        Some(link(n, "rgba", 4))
    }

    /// Whether `sampler` is the scene colour (a `hint_screen_texture` uniform or Godot 3's
    /// `SCREEN_TEXTURE`).
    fn reads_screen(&self, sampler: &Expr) -> bool {
        let Some(name) = sampler.ident() else {
            return false;
        };
        match self.env.params.uniforms.get(name) {
            Some(info) => matches!(info.kind, UniformKind::Scene(SceneTex::Color)),
            None => SceneTex::builtin(name) == Some(SceneTex::Color),
        }
    }

    /// A drive's followed value, or its constant (noting why).
    fn drive(&mut self, target: &str, nearest: &Nearest) -> Input {
        if target == WORLD_POSITION_OFFSET {
            self.why
                .push("the vertex offset isn't followed on the CPU".into());
            return fallback(target, nearest);
        }
        if target == PIXEL_DEPTH_OFFSET {
            self.why
                .push("the depth offset isn't followed on the CPU".into());
            return fallback(target, nearest);
        }
        if target == PIXEL_FOG {
            // The material's own fog (M21 21.81): `FOG` as written, as the Slang drives it.
            if let Some(Some(v)) = self.vars.get("FOG")
                && v.width == 4
            {
                return v.input.clone();
            }
            self.why
                .push("the material's fog isn't followed on the CPU".into());
            return fallback(target, nearest);
        }
        if target == LIGHT_DIFFUSE || target == LIGHT_SPECULAR {
            self.why.push(
                "light() isn't followed on the CPU: Lambert diffuse and no specular stand in"
                    .into(),
            );
            return match target == LIGHT_DIFFUSE {
                true => self.lambert(),
                false => fallback(target, nearest),
            };
        }
        let Some(d) = domains::drive_of(self.kind, target) else {
            return fallback(target, nearest);
        };
        let followed = match d.output {
            "ALBEDO" => self.base_color(),
            "NORMAL_MAP" => None,
            o => self.vars.get(o).cloned().flatten(),
        };
        match followed {
            Some(v) => v.input,
            None => {
                self.why.push(format!("{} isn't followed", d.output));
                fallback(target, nearest)
            }
        }
    }

    /// Lambert's diffuse light: max(N·L, 0) × attenuation × colour / π (M21 21.16).
    fn lambert(&mut self) -> Input {
        let light = |b: &mut Self, op: &str| Input::Link(b.node(op, Vec::new()), "out".into());
        let (n, l) = (light(self, "light.normal"), light(self, "light.direction"));
        let nl = self.node("vector.dot", vec![("a", n), ("b", l)]);
        let lit = self.node(
            "math.max",
            vec![
                ("a", Input::Link(nl, "out".into())),
                ("b", Input::Value(Literal::Float(0.0))),
            ],
        );
        let atten = light(self, "light.attenuation");
        let scaled = self.node(
            "math.mul",
            vec![("a", Input::Link(lit, "out".into())), ("b", atten)],
        );
        let color = light(self, "light.color");
        let radiance = self.node(
            "math.mul",
            vec![("a", color), ("b", Input::Link(scaled, "out".into()))],
        );
        let out = self.node(
            "math.mul",
            vec![
                ("a", Input::Link(radiance, "out".into())),
                (
                    "b",
                    Input::Value(Literal::Float(std::f64::consts::FRAC_1_PI)),
                ),
            ],
        );
        Input::Link(out, "out".into())
    }

    /// `ALBEDO` with `ALPHA` (when written) as the base colour.
    fn base_color(&mut self) -> Option<Val> {
        let albedo = match self.vars.get("ALBEDO") {
            Some(v) => v.clone()?,
            None => output_default("ALBEDO")?,
        };
        if self.vars.contains_key("ALPHA_SCISSOR_THRESHOLD") {
            self.why.push("the alpha scissor isn't followed".into());
        }
        let Some(alpha) = self.vars.get("ALPHA").cloned() else {
            return Some(albedo);
        };
        let alpha = alpha?;
        let rgb = self.swizzle(albedo, "xyz")?;
        let split = self.node("vector.split", vec![("v", rgb.input)]);
        let c = |k: &str| Input::Link(split.clone(), k.to_owned());
        let combine = self.node(
            "vector.combine",
            vec![
                ("x", c("x")),
                ("y", c("y")),
                ("z", c("z")),
                ("w", alpha.input),
            ],
        );
        Some(link(combine, "xyzw", 4))
    }
}

/// Per-instance parameter `name`'s `instance.*` node (added once), read whole.
fn instance_node(graph: &mut ShaderGraph, name: &str, p: &InstanceParam) -> Val {
    graph.nodes.entry(name.to_owned()).or_insert_with(|| Node {
        op: p.op.to_owned(),
        inputs: BTreeMap::from([("value".to_owned(), Input::Value(p.literal()))]),
    });
    let width = match p.op {
        "instance.float" => 1,
        "instance.vec2" => 2,
        "instance.vec3" => 3,
        _ => 4,
    };
    link(name.to_owned(), "out", width)
}

/// Makes every per-instance input the code reads (`names`; `custom`: `INSTANCE_CUSTOM`) reached
/// by a drive, so the program declares it: each unreached one is added to the first drive times
/// zero (the value is unchanged).
pub fn anchor(graph: &mut ShaderGraph, params: &[(String, InstanceParam)], custom: bool) {
    let Some(target) = graph
        .drives
        .keys()
        .find(|t| *t != WORLD_POSITION_OFFSET)
        .or_else(|| graph.drives.keys().next())
        .cloned()
    else {
        return;
    };
    let reached = reached(graph);
    let mut sources: Vec<String> = Vec::new();
    for (name, p) in params {
        if !reached.contains(name) {
            instance_node(graph, name, p);
            sources.push(name.clone());
        }
    }
    let has_custom = graph
        .nodes
        .iter()
        .any(|(n, node)| node.op == INSTANCE_CUSTOM_OP && reached.contains(n));
    if custom && !has_custom {
        let name = fresh(graph, "gd_instance_custom");
        graph.nodes.insert(
            name.clone(),
            Node {
                op: INSTANCE_CUSTOM_OP.to_owned(),
                inputs: BTreeMap::new(),
            },
        );
        sources.push(name);
    }
    for source in sources {
        let split = fresh(graph, &format!("{source}_anchor_x"));
        let zero = fresh(graph, &format!("{source}_anchor_zero"));
        let sum = fresh(graph, &format!("{source}_anchor"));
        let node = |op: &str, inputs: Vec<(&str, Input)>| Node {
            op: op.to_owned(),
            inputs: inputs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect(),
        };
        let link = |n: &str, o: &str| Input::Link(n.to_owned(), o.to_owned());
        graph.nodes.insert(
            split.clone(),
            node("vector.split", vec![("v", link(&source, "out"))]),
        );
        graph.nodes.insert(
            zero.clone(),
            node(
                "math.mul",
                vec![
                    ("a", link(&split, "x")),
                    ("b", Input::Value(Literal::Float(0.0))),
                ],
            ),
        );
        let previous = graph.drives[&target].clone();
        graph.nodes.insert(
            sum.clone(),
            node("math.add", vec![("a", previous), ("b", link(&zero, "out"))]),
        );
        graph.drives.insert(target.clone(), link(&sum, "out"));
    }
}

/// The nodes the drives reach.
fn reached(graph: &ShaderGraph) -> std::collections::BTreeSet<String> {
    let mut seen = std::collections::BTreeSet::new();
    let mut stack: Vec<String> = graph
        .drives
        .values()
        .filter_map(|i| match i {
            Input::Link(n, _) => Some(n.clone()),
            Input::Value(_) => None,
        })
        .collect();
    while let Some(n) = stack.pop() {
        if !seen.insert(n.clone()) {
            continue;
        }
        if let Some(node) = graph.nodes.get(&n) {
            for i in node.inputs.values() {
                if let Input::Link(m, _) = i {
                    stack.push(m.clone());
                }
            }
        }
    }
    seen
}

/// `base`, or `base` with a number, naming no node yet.
fn fresh(graph: &ShaderGraph, base: &str) -> String {
    let mut name = base.to_owned();
    let mut k = 1;
    while graph.nodes.contains_key(&name) {
        name = format!("{base}_{k}");
        k += 1;
    }
    name
}

fn link(node: String, output: &str, width: u8) -> Val {
    Val {
        input: Input::Link(node, output.to_owned()),
        width,
    }
}

fn lit(l: Literal, width: u8) -> Val {
    Val {
        input: Input::Value(l),
        width,
    }
}

/// A constant of 1–4 components.
fn constant(parts: &[f64]) -> Option<Val> {
    let f = |i: usize| parts[i] as f32;
    let l = match parts.len() {
        1 => Literal::Float(parts[0]),
        2 => Literal::Vec2([f(0), f(1)]),
        3 => Literal::Vec3([f(0), f(1), f(2)]),
        4 => Literal::Vec4([f(0), f(1), f(2), f(3)]),
        _ => return None,
    };
    Some(lit(l, u8::try_from(parts.len()).ok()?))
}

/// A literal's components.
fn literal_parts(v: &Val) -> Option<Vec<f32>> {
    match &v.input {
        Input::Value(Literal::Float(f)) => Some(vec![*f as f32]),
        Input::Value(Literal::Vec2(v)) => Some(v.to_vec()),
        Input::Value(Literal::Vec3(v)) => Some(v.to_vec()),
        Input::Value(Literal::Vec4(v)) => Some(v.to_vec()),
        _ => None,
    }
}

/// A fragment output's value before `fragment()` writes it (Godot's default).
fn output_default(name: &str) -> Option<Val> {
    match name {
        "ALBEDO" => constant(&[1.0, 1.0, 1.0]),
        "ALPHA" | "AO" | "ROUGHNESS" | "NORMAL_MAP_DEPTH" => constant(&[1.0]),
        "METALLIC" => constant(&[0.0]),
        "SPECULAR" => constant(&[0.5]),
        "EMISSION" => constant(&[0.0, 0.0, 0.0]),
        _ => None,
    }
}

/// Whether `vertex()` assigns `name` (the fragment then reads the vertex's value, not the input).
fn vertex_writes(shader: &Shader, name: &str) -> bool {
    let mut out = Vec::new();
    if let Some(f) = shader.function("vertex") {
        f.body.iter().for_each(|s| assigned_in(s, &mut out));
    }
    out.iter().any(|n| n == name)
}

/// Every name a statement assigns (by its base identifier).
fn assigned_in(s: &Stmt, out: &mut Vec<String>) {
    let expr = |e: &Expr, out: &mut Vec<String>| assigned_expr(e, out);
    match &s.kind {
        StmtKind::Block(b) => b.iter().for_each(|s| assigned_in(s, out)),
        StmtKind::Decl(d) => out.extend(d.iter().map(|d| d.name.clone())),
        StmtKind::Expr(e) => expr(e, out),
        StmtKind::If(c, a, b) => {
            expr(c, out);
            assigned_in(a, out);
            if let Some(b) = b {
                assigned_in(b, out);
            }
        }
        StmtKind::For {
            init,
            cond,
            step,
            body,
        } => {
            if let Some(i) = init {
                assigned_in(i, out);
            }
            cond.iter().chain(step.iter()).for_each(|e| expr(e, out));
            assigned_in(body, out);
        }
        StmtKind::While(c, b) | StmtKind::DoWhile(b, c) => {
            expr(c, out);
            assigned_in(b, out);
        }
        StmtKind::Switch(c, cases) => {
            expr(c, out);
            cases
                .iter()
                .flat_map(|c| &c.body)
                .for_each(|s| assigned_in(s, out));
        }
        _ => {}
    }
}

fn assigned_expr(e: &Expr, out: &mut Vec<String>) {
    let base = |mut t: &Expr| loop {
        match &t.kind {
            ExprKind::Field(b, _) | ExprKind::Index(b, _) => t = b,
            ExprKind::Ident(n) => return Some(n.clone()),
            _ => return None,
        }
    };
    match &e.kind {
        ExprKind::Assign(_, t, v) => {
            out.extend(base(t));
            assigned_expr(v, out);
        }
        ExprKind::Unary("++" | "--", t) | ExprKind::Postfix(_, t) => out.extend(base(t)),
        ExprKind::Call(_, args) => {
            // `out` arguments may be written; treat every named argument as written.
            for a in args {
                out.extend(base(a));
                assigned_expr(a, out);
            }
        }
        ExprKind::Binary(_, a, b) => {
            assigned_expr(a, out);
            assigned_expr(b, out);
        }
        ExprKind::Ternary(a, b, c) => {
            assigned_expr(a, out);
            assigned_expr(b, out);
            assigned_expr(c, out);
        }
        _ => {}
    }
}
