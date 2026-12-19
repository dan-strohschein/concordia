//! A shader graph compiled for one material: its steps in data order, the literal values as
//! numbered slots (data, so editing a value never changes the code), the textures it reads, and
//! what each drive takes. [`ShaderProgram::shape`] hashes everything but the values.

use std::collections::BTreeMap;
use std::sync::Arc;

use concordia_graph::{Input, Literal};

use crate::ShaderError;
use crate::format::ShaderGraph;
use crate::instance::{INSTANCE_FAMILY, InstanceParam, MAX_INSTANCE_PARAMS};
use crate::ops;
use crate::slang::SlangPart;
use crate::spec::{Fallback, OpSpec, PinTy, Res, Sel};
use crate::stage::Stage;

/// Where an argument comes from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ArgKind {
    /// An earlier step's output.
    Step {
        /// The step.
        step: usize,
        /// Which part of its result.
        sel: Sel,
    },
    /// A literal value: slot `n` of the program's values.
    Slot(usize),
    /// A fallback constant (part of the code).
    Const([f32; 4]),
    /// A fallback read from the surface point.
    Input(Fallback),
    /// Texture `n` of the program.
    Texture(usize),
    /// Row `n` of the drawn instance's block (M21 21.10; [`crate::INSTANCE_ROWS`]).
    Instance(usize),
}

/// An argument and its width.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Arg {
    /// Where it comes from.
    pub kind: ArgKind,
    /// Its width (1–4; 0 for a texture).
    pub width: u8,
}

/// One op applied.
#[derive(Debug, Clone)]
pub struct Step {
    /// The node it comes from.
    pub node: String,
    /// The op.
    pub op: &'static OpSpec,
    /// One argument per input of the op, in its order.
    pub args: Vec<Arg>,
    /// The generic width.
    pub generic: u8,
    /// The result's width.
    pub width: u8,
}

impl PartialEq for Step {
    fn eq(&self, other: &Self) -> bool {
        self.node == other.node
            && self.op.op == other.op.op
            && self.args == other.args
            && (self.generic, self.width) == (other.generic, other.width)
    }
}

/// A driven material input and what it takes.
#[derive(Debug, Clone, PartialEq)]
pub struct Drive {
    /// `<node>.<field>`.
    pub target: String,
    /// The value.
    pub arg: Arg,
    /// The target's width.
    pub width: u8,
}

/// What a program reads of the scene behind the pixel (M21 21.15, ADR-0441).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct SceneReads {
    /// SceneColor: the lit opaque scene's colour.
    pub color: bool,
    /// SceneDepth: the opaque scene's depth.
    pub depth: bool,
}

impl SceneReads {
    /// Reads nothing.
    pub const NONE: Self = Self {
        color: false,
        depth: false,
    };

    /// Whether it reads anything (only translucent materials may).
    pub fn any(self) -> bool {
        self.color || self.depth
    }

    /// The reads, as Unreal names them (`SceneColor`, `SceneDepth`), for messages.
    pub fn names(self) -> Vec<&'static str> {
        [(self.color, "SceneColor"), (self.depth, "SceneDepth")]
            .into_iter()
            .filter_map(|(on, name)| on.then_some(name))
            .collect()
    }
}

impl std::ops::BitOr for SceneReads {
    type Output = Self;

    /// What either reads.
    fn bitor(self, other: Self) -> Self {
        Self {
            color: self.color || other.color,
            depth: self.depth || other.depth,
        }
    }
}

/// Shader inputs that change between frames on a still surface, as op templates read them.
/// (`cx.i.view` covers `view_matrix` and `viewport`.)
pub(crate) const PER_FRAME_INPUTS: [&str; 6] = [
    "cx.i.time",
    "cx.i.camera",
    "cx.i.view",
    "cx.i.inv_view_matrix",
    "cx.i.projection",
    "cx.i.inv_projection",
];

/// A compiled shader graph; for a Slang material (M21 21.14a), the graph is its CPU stand-in and
/// the GPU runs the material's own Slang ([`ShaderProgram::slang`]).
#[derive(Debug, Clone, PartialEq)]
pub struct ShaderProgram {
    pub(crate) steps: Vec<Step>,
    pub(crate) slots: Vec<[f32; 4]>,
    pub(crate) textures: Vec<String>,
    pub(crate) drives: Vec<Drive>,
    pub(crate) slang: Option<Arc<SlangPart>>,
    pub(crate) instance: Vec<InstanceParam>,
}

/// A node's checked type.
#[derive(Debug, Clone, Copy)]
struct Typed {
    generic: u8,
    width: u8,
}

/// The arrival at an input: its width, or a texture.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Arrival {
    Width(u8),
    Texture,
}

impl ShaderProgram {
    /// Checks `graph` and compiles what its drives reach. `targets` lists the drivable inputs of
    /// the material and their widths.
    pub fn compile(
        graph: &ShaderGraph,
        targets: &BTreeMap<String, u8>,
    ) -> Result<Self, Vec<ShaderError>> {
        let mut c = Compiler::new(graph);
        c.structure();
        for (target, input) in &graph.drives {
            c.drive(target, input, targets);
        }
        match c.errors.is_empty() {
            true => Ok(c.program),
            false => Err(c.errors),
        }
    }

    /// The steps, in data order.
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    /// Literal values, by slot.
    pub fn slots(&self) -> &[[f32; 4]] {
        &self.slots
    }

    /// Texture references (`asset:<id>` or a path), by index.
    pub fn textures(&self) -> &[String] {
        &self.textures
    }

    /// The per-instance parameters, in block order (M21 21.10).
    pub fn instance_params(&self) -> &[InstanceParam] {
        &self.instance
    }

    /// The drives, by target.
    pub fn drives(&self) -> &[Drive] {
        &self.drives
    }

    /// Whether `target` is driven.
    pub fn drives_target(&self, target: &str) -> bool {
        self.drives.iter().any(|d| d.target == target)
    }

    /// Whether drive `drive` can change between frames on a still surface: what it reaches reads
    /// the time, the camera or the view direction (false for no such drive). A Slang material's
    /// drives follow its source.
    pub fn per_frame(&self, drive: usize) -> bool {
        let Some(d) = self.drives.get(drive) else {
            return false;
        };
        if let Some(part) = &self.slang {
            return part.per_frame;
        }
        let reads_time = |a: &Arg| matches!(a.kind, ArgKind::Input(Fallback::Time));
        let reached = self.reached([d.arg]);
        reads_time(&d.arg)
            || self.steps.iter().zip(&reached).any(|(s, r)| {
                *r && (s.args.iter().any(reads_time)
                    || PER_FRAME_INPUTS.iter().any(|i| s.op.slang.contains(i)))
            })
    }

    /// Per step, whether `roots` reach it (through the steps' arguments).
    pub fn reached(&self, roots: impl IntoIterator<Item = Arg>) -> Vec<bool> {
        reach(&self.steps, roots)
    }

    /// The drive running in the vertex stage (World Position Offset), if any (M21 21.13).
    pub fn vertex_drive(&self) -> Option<usize> {
        self.drives
            .iter()
            .position(|d| Stage::of(&d.target) == Stage::Vertex)
    }

    /// The Pixel Depth Offset drive, if any (M21 21.71).
    pub fn depth_drive(&self) -> Option<usize> {
        self.drives
            .iter()
            .position(|d| d.target == crate::stage::PIXEL_DEPTH_OFFSET)
    }

    /// The material's own fog drive, if any (M21 21.78).
    pub fn fog_drive(&self) -> Option<usize> {
        self.drives
            .iter()
            .position(|d| d.target == crate::stage::PIXEL_FOG)
    }

    /// The light function's drives (M21 21.16): `light.diffuse`'s and `light.specular`'s indices.
    pub fn light_drives(&self) -> [Option<usize>; 2] {
        [crate::stage::LIGHT_DIFFUSE, crate::stage::LIGHT_SPECULAR]
            .map(|t| self.drives.iter().position(|d| d.target == t))
    }

    /// Whether it has a light function (either light drive).
    pub fn lights(&self) -> bool {
        self.light_drives().iter().any(Option::is_some)
    }

    /// What the program reads of the scene behind the pixel (M21 21.15): its steps' scene ops,
    /// and for a Slang material its code's `scene_color(` / `scene_depth(` calls too.
    pub fn scene_reads(&self) -> SceneReads {
        let own = self.slang.as_ref().map_or(SceneReads::NONE, |part| {
            crate::stage::scene_reads_in(&part.code)
        });
        self.steps.iter().fold(own, |reads, step| {
            let (color, depth) = ops::scene::reads_of(step.op.op);
            reads | SceneReads { color, depth }
        })
    }

    /// The Slang material part, when the GPU runs hand-written Slang (M21 21.14a).
    pub fn slang(&self) -> Option<&SlangPart> {
        self.slang.as_deref()
    }

    /// A hash of the code: ops, wiring, widths and fallbacks, but not slot values or textures.
    pub fn shape(&self) -> [u8; 32] {
        let mut h = blake3::Hasher::new();
        if let Some(part) = &self.slang {
            h.update(&part.shape());
        }
        for s in &self.steps {
            h.update(format!("{}:{}:{}|", s.op.op, s.generic, s.width).as_bytes());
            for a in &s.args {
                h.update(format!("{:?}/{};", shape_of(&a.kind), a.width).as_bytes());
            }
        }
        for d in &self.drives {
            h.update(
                format!(
                    "{}={:?}/{}/{};",
                    d.target,
                    shape_of(&d.arg.kind),
                    d.arg.width,
                    d.width
                )
                .as_bytes(),
            );
        }
        *h.finalize().as_bytes()
    }
}

/// An argument's kind with slot and texture numbers kept but no values.
fn shape_of(kind: &ArgKind) -> String {
    match kind {
        ArgKind::Const(c) => format!("const{:?}", c.map(f32::to_bits)),
        other => format!("{other:?}"),
    }
}

struct Compiler<'g> {
    graph: &'g ShaderGraph,
    program: ShaderProgram,
    errors: Vec<ShaderError>,
    /// Checked nodes and their step (None for textures).
    done: BTreeMap<&'g str, (Typed, Option<usize>)>,
    visiting: Vec<&'g str>,
}

impl<'g> Compiler<'g> {
    fn new(graph: &'g ShaderGraph) -> Self {
        Self {
            graph,
            program: ShaderProgram {
                steps: Vec::new(),
                slots: Vec::new(),
                textures: Vec::new(),
                drives: Vec::new(),
                slang: None,
                instance: Vec::new(),
            },
            errors: Vec::new(),
            done: BTreeMap::new(),
            visiting: Vec::new(),
        }
    }

    /// Every node: a known op, known pins, links to existing outputs.
    fn structure(&mut self) {
        let graph = self.graph;
        for (name, node) in &graph.nodes {
            if !is_node_name(name) {
                self.errors.push(ShaderError::at(
                    name,
                    None,
                    "node names use only letters, digits, '_' and '-'",
                ));
                continue;
            }
            let Some(op) = ops::find(&node.op) else {
                self.errors.push(ShaderError::at(
                    name,
                    None,
                    format!("`{}` is not a material node", node.op),
                ));
                continue;
            };
            for (pin, input) in &node.inputs {
                if op.input(pin).is_none() {
                    self.errors.push(ShaderError::at(
                        name,
                        Some(pin),
                        format!("`{}` has no input `{pin}`", op.op),
                    ));
                } else if let Input::Link(src, out) = input {
                    self.check_link(name, pin, src, out);
                }
            }
        }
    }

    fn check_link(&mut self, name: &str, pin: &str, src: &str, out: &str) {
        let found = self.graph.nodes.get(src).and_then(|n| ops::find(&n.op));
        let message = match found {
            None if !self.graph.nodes.contains_key(src) => {
                format!("links to `{src}`, which doesn't exist")
            }
            None => return,
            Some(op) if op.output(out).is_none() => {
                format!("`{src}` (`{}`) has no output `{out}`", op.op)
            }
            Some(_) => return,
        };
        self.errors.push(ShaderError::at(name, Some(pin), message));
    }

    /// Checks and compiles one drive.
    fn drive(&mut self, target: &str, input: &'g Input, targets: &BTreeMap<String, u8>) {
        let Some(&width) = targets.get(target) else {
            let known = targets.keys().cloned().collect::<Vec<_>>().join(", ");
            self.errors.push(ShaderError::drive(
                target,
                format!("the material has no drivable input `{target}`; it has: {known}"),
            ));
            return;
        };
        let Some(arg) = self.arg_of(input) else {
            return;
        };
        let fits = arg.width == width || arg.width == 1 || (width == 4 && arg.width == 3);
        if arg.width == 0 || !fits {
            let got = if arg.width == 0 {
                "a texture".to_owned()
            } else {
                format!("{} numbers", arg.width)
            };
            self.errors.push(ShaderError::drive(
                target,
                format!("`{target}` takes {width} numbers, not {got}"),
            ));
            return;
        }
        self.check_stage(target, arg);
        self.program.drives.push(Drive {
            target: target.to_owned(),
            arg,
            width,
        });
    }

    /// Refuses ops a drive reaches that its stage lacks: pixel-only ops in the vertex and light
    /// stages (M21 21.13, 21.16), light inputs outside the light stage.
    fn check_stage(&mut self, target: &str, arg: Arg) {
        let stage = Stage::of(target);
        let reached = reach(&self.program.steps, [arg]);
        let refused: Vec<ShaderError> = self
            .program
            .steps
            .iter()
            .zip(reached)
            .filter(|(_, r)| *r)
            .filter_map(|(s, _)| {
                let why = match stage {
                    Stage::Pixel => None,
                    Stage::Vertex | Stage::Light => s.op.pixel_only(),
                };
                let why = why.or_else(|| match crate::stage::home(s.op.family) {
                    Some(crate::stage::Home::Stage(home)) if home != stage => {
                        Some(crate::stage::READS_LIGHT)
                    }
                    _ => None,
                })?;
                Some(ShaderError::at(
                    &s.node,
                    None,
                    format!(
                        "`{}` {why}; `{target}` runs {}, so it can't use it",
                        s.op.op,
                        stage.name()
                    ),
                ))
            })
            .collect();
        self.errors.extend(refused);
    }

    /// An input's argument (`None`: an error was recorded).
    fn arg_of(&mut self, input: &'g Input) -> Option<Arg> {
        match input {
            Input::Value(lit) => self.literal(lit),
            Input::Link(src, out) => self.output(src, out),
        }
    }

    /// A literal as a slot (or a texture).
    fn literal(&mut self, lit: &Literal) -> Option<Arg> {
        let (c, width) = match lit {
            Literal::Bool(b) => ([f32::from(u8::from(*b)), 0.0, 0.0, 0.0], 1),
            Literal::Int(i) => ([*i as f32, 0.0, 0.0, 0.0], 1),
            Literal::Float(f) => ([*f as f32, 0.0, 0.0, 0.0], 1),
            Literal::Vec2(v) => ([v[0], v[1], 0.0, 0.0], 2),
            Literal::Vec3(v) => ([v[0], v[1], v[2], 0.0], 3),
            Literal::Vec4(v) => (*v, 4),
            Literal::Text(t) => return Some(self.texture(t)),
        };
        self.program.slots.push(c);
        Some(Arg {
            kind: ArgKind::Slot(self.program.slots.len() - 1),
            width,
        })
    }

    fn texture(&mut self, reference: &str) -> Arg {
        let list = &mut self.program.textures;
        let n = list.iter().position(|t| t == reference).unwrap_or_else(|| {
            list.push(reference.to_owned());
            list.len() - 1
        });
        Arg {
            kind: ArgKind::Texture(n),
            width: 0,
        }
    }

    /// Output `out` of node `src`, compiling the node first.
    fn output(&mut self, src: &'g str, out: &str) -> Option<Arg> {
        let node = self.graph.nodes.get(src)?;
        let op = ops::find(&node.op)?;
        let index = op.output(out)?;
        if op.result == Res::Texture {
            let input = node.inputs.get("texture")?;
            return match input {
                Input::Value(Literal::Text(t)) => Some(self.texture(t)),
                _ => self.err(src, Some("texture"), "a texture parameter needs a texture"),
            };
        }
        let (typed, step) = self.node(src)?;
        let sel = op.outputs[index].sel;
        Some(Arg {
            kind: ArgKind::Step { step: step?, sel },
            width: sel.width(typed.width),
        })
    }

    fn err<T>(&mut self, node: &str, pin: Option<&str>, message: impl Into<String>) -> Option<T> {
        self.errors.push(ShaderError::at(node, pin, message));
        None
    }

    /// Checks and compiles node `name` (once).
    fn node(&mut self, name: &'g str) -> Option<(Typed, Option<usize>)> {
        if let Some(done) = self.done.get(name) {
            return Some(*done);
        }
        if self.visiting.contains(&name) {
            let mut path: Vec<&str> = self
                .visiting
                .iter()
                .skip_while(|n| **n != name)
                .copied()
                .collect();
            path.push(name);
            return self.err(
                name,
                None,
                format!("nodes form a loop: {}", path.join(" → ")),
            );
        }
        self.visiting.push(name);
        let compiled = self.compile_node(name);
        self.visiting.pop();
        let done = compiled?;
        self.done.insert(name, done);
        Some(done)
    }

    fn compile_node(&mut self, name: &'g str) -> Option<(Typed, Option<usize>)> {
        let node = &self.graph.nodes[name];
        let op = ops::find(&node.op)?;
        if op.family == INSTANCE_FAMILY {
            return self.instance_param(name, op);
        }
        let mut args = Vec::with_capacity(op.inputs.len());
        for spec in &op.inputs {
            let arg = match node.inputs.get(spec.name) {
                Some(input) => self.arg_of(input)?,
                None => fallback(spec.ty, spec.fallback).or_else(|| {
                    self.err(
                        name,
                        Some(spec.name),
                        format!("`{}` needs `{}` connected", op.op, spec.name),
                    )
                })?,
            };
            args.push(arg);
        }
        let typed = self.type_check(name, op, &args)?;
        self.program.steps.push(Step {
            node: name.to_owned(),
            op,
            args,
            generic: typed.generic,
            width: typed.width,
        });
        Some((typed, Some(self.program.steps.len() - 1)))
    }

    /// A per-instance parameter (M21 21.10): its `value` is the default (a literal, not a link),
    /// and the step reads the instance's block row instead.
    fn instance_param(
        &mut self,
        name: &'g str,
        op: &'static OpSpec,
    ) -> Option<(Typed, Option<usize>)> {
        let spec = op.inputs.first()?;
        let width = spec.ty.width().unwrap_or(1);
        let default = match self.graph.nodes[name].inputs.get(spec.name) {
            None => match spec.fallback {
                Fallback::Const(c) => c,
                _ => [0.0; 4],
            },
            Some(Input::Value(lit)) => self.default_of(name, spec.name, lit, width)?,
            Some(Input::Link(..)) => {
                return self.err(
                    name,
                    Some(spec.name),
                    "a per-instance parameter's default is a value, not a link",
                );
            }
        };
        if self.program.instance.len() >= MAX_INSTANCE_PARAMS {
            return self.err(
                name,
                None,
                format!(
                    "a material declares at most {MAX_INSTANCE_PARAMS} per-instance parameters"
                ),
            );
        }
        let row = 1 + self.program.instance.len();
        self.program.instance.push(InstanceParam {
            name: name.to_owned(),
            width,
            default,
            row,
        });
        self.program.steps.push(Step {
            node: name.to_owned(),
            op,
            args: vec![Arg {
                kind: ArgKind::Instance(row),
                width,
            }],
            generic: width,
            width,
        });
        let typed = Typed {
            generic: width,
            width,
        };
        Some((typed, Some(self.program.steps.len() - 1)))
    }

    /// A per-instance parameter's default from its literal: a single number splats; otherwise
    /// the width must match (a colour may leave out alpha, which is then 1).
    fn default_of(&mut self, name: &str, pin: &str, lit: &Literal, width: u8) -> Option<[f32; 4]> {
        let (c, got) = match lit {
            Literal::Bool(b) => ([f32::from(u8::from(*b)); 4], 1),
            Literal::Int(i) => ([*i as f32; 4], 1),
            Literal::Float(f) => ([*f as f32; 4], 1),
            Literal::Vec2(v) => ([v[0], v[1], 0.0, 0.0], 2),
            Literal::Vec3(v) => ([v[0], v[1], v[2], 1.0], 3),
            Literal::Vec4(v) => (*v, 4),
            Literal::Text(_) => return self.err(name, Some(pin), "takes numbers, not a texture"),
        };
        let fits = got == 1 || got == width || (width == 4 && got == 3);
        if !fits || c.iter().any(|x| !x.is_finite()) {
            return self.err(
                name,
                Some(pin),
                format!("takes {width} finite numbers, not {got}"),
            );
        }
        let mut c = c;
        c.iter_mut().skip(usize::from(width)).for_each(|x| *x = 0.0);
        Some(c)
    }

    /// The generic and result widths, after checking every argument fits its pin.
    fn type_check(&mut self, name: &str, op: &OpSpec, args: &[Arg]) -> Option<Typed> {
        let arrivals = || {
            op.inputs.iter().zip(args).map(|(s, a)| {
                (
                    s,
                    if a.width == 0 {
                        Arrival::Texture
                    } else {
                        Arrival::Width(a.width)
                    },
                )
            })
        };
        let generic = arrivals()
            .filter(|(s, _)| s.ty == PinTy::Num)
            .filter_map(|(_, a)| match a {
                Arrival::Width(w) => Some(w),
                Arrival::Texture => None,
            })
            .max()
            .unwrap_or(1);
        let mut ok = true;
        for (spec, arrival) in arrivals() {
            if let Some(message) = mismatch(spec.ty, arrival, generic) {
                self.errors.push(ShaderError::at(
                    name,
                    Some(spec.name),
                    format!("`{}`'s `{}` {message}", op.op, spec.name),
                ));
                ok = false;
            }
        }
        let width = match op.result {
            Res::Generic => generic,
            Res::Fixed(w) => w,
            Res::Texture => 0,
        };
        ok.then_some(Typed { generic, width })
    }
}

/// The material rule for node names (they appear in generated code's comments): letters, digits,
/// `_` and `-`.
pub fn is_node_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Why an arrival doesn't fit a pin (`None`: it fits).
fn mismatch(ty: PinTy, arrival: Arrival, generic: u8) -> Option<String> {
    match (ty, arrival) {
        (PinTy::Texture, Arrival::Texture) => None,
        (PinTy::Texture, Arrival::Width(_)) => Some("takes a texture".into()),
        (_, Arrival::Texture) => Some("takes numbers, not a texture".into()),
        (PinTy::Point, _) => None,
        (PinTy::Num, Arrival::Width(w)) if w == 1 || w == generic => None,
        (PinTy::Num, Arrival::Width(w)) => Some(format!(
            "gets {w} numbers where another input has {generic}: widths must match, or one be a single number"
        )),
        (fixed, Arrival::Width(w)) => {
            let want = fixed.width().unwrap_or(1);
            (w != want && w != 1).then(|| {
                format!("takes {want} numbers, not {w} (split or combine to change the width)")
            })
        }
    }
}

/// An unconnected input's argument (`None`: it must be connected).
fn fallback(ty: PinTy, fallback: Fallback) -> Option<Arg> {
    let width = match (fallback, ty.width()) {
        (Fallback::Required, _) => return None,
        (Fallback::Const(_), Some(w)) => w,
        (Fallback::Const(_), None) => 1,
        (Fallback::Uv0 | Fallback::ScreenUv, _) => 2,
        (Fallback::World | Fallback::Normal, _) => 3,
        (Fallback::Time, _) => 1,
    };
    let kind = match fallback {
        Fallback::Const(c) => ArgKind::Const(c),
        other => ArgKind::Input(other),
    };
    Some(Arg { kind, width })
}

/// Per step of `steps`, whether `roots` reach it through the steps' arguments.
fn reach(steps: &[Step], roots: impl IntoIterator<Item = Arg>) -> Vec<bool> {
    let mut seen = vec![false; steps.len()];
    let mut todo: Vec<Arg> = roots.into_iter().collect();
    while let Some(arg) = todo.pop() {
        if let ArgKind::Step { step, .. } = arg.kind
            && seen.get(step) == Some(&false)
        {
            seen[step] = true;
            todo.extend(steps[step].args.iter().copied());
        }
    }
    seen
}
