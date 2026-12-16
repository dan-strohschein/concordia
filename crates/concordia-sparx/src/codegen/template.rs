//! The kernel template (version [`TEMPLATE_VERSION`]), filled by plain string substitution.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

use crate::contract::{ALIVE, COLLIDED, TICK_FLAGS};
use crate::format::{AttrType, Emitter, ModuleUse, ParamValue, SimSpace, Value};
use crate::interface::{
    CurveInterface, EmitterResources, SLOT_DEFINE, TextureInterface, TransformInterface,
};
use crate::layout::{AttributeLayout, Builtin, slang_type};
use crate::module::{ModuleDescriptor, Stage, pascal_case};
use crate::module_import::is_identifier;
use crate::validate::VfxDiagnostic;

use super::{
    EmitterSource, GeneratedKernel, KernelInputs, KernelModule, ModuleCode, resolve, stack,
};

/// The template's version: part of every kernel key, bumped whenever the generated text changes.
pub const TEMPLATE_VERSION: u32 = 9;

/// The first random stream of `Random` module arguments (`SPARX_ARGUMENT_STREAM` in Slang):
/// argument `k` (in the descriptor's parameter order), component `c` draws stream
/// `ARGUMENT_STREAM + 4k + c` with the module's index and tick 0 (a particle keeps its draw),
/// apart from the modules' own streams.
pub const ARGUMENT_STREAM: u32 = 0x8000_0000;

const PRELUDE: &str = include_str!("prelude.slang");

/// Stands for the glue's file name while the key is hashed (so it leaves the key out).
const GLUE: &str = "@SPARX_GLUE_FILE@";

/// The Slang every kernel starts with: `SparxCtx`, `sparx_random` and the pool's word access.
pub fn prelude() -> &'static str {
    PRELUDE
}

/// A module's generated `<Name>Reads`, `<Name>Writes` and `<Name>Params` structs.
pub fn module_structs(name: &str, descriptor: &ModuleDescriptor) -> String {
    let n = pascal_case(name);
    let params: BTreeMap<String, AttrType> = descriptor
        .params
        .iter()
        .map(|(k, p)| (k.clone(), p.ty))
        .collect();
    [
        ("Reads", &descriptor.reads),
        ("Writes", &descriptor.writes),
        ("Params", &params),
    ]
    .map(|(suffix, fields)| slang_struct(&format!("{n}{suffix}"), fields))
    .concat()
}

/// A struct of `fields` (a struct needs a member, so an empty one gets `sparx_pad`).
fn slang_struct(name: &str, fields: &BTreeMap<String, AttrType>) -> String {
    let mut text = format!("struct {name}\n{{\n");
    if fields.is_empty() {
        text += "    uint sparx_pad;\n";
    }
    for (field, ty) in fields {
        let _ = writeln!(text, "    {} {field};", slang_type(*ty));
    }
    text + "};\n"
}

/// The template's data interface section: `SPARX_INTERFACE_COUNT`, `sparx_interface(ctx, slot)`
/// (the record of `slot` for `ctx.instance` in the dispatch's interface buffer, whose header holds
/// `instances × SPARX_INTERFACE_COUNT` word offsets), then each API in name order between
/// `#define SPARX_INTERFACE_SLOT <k>u` and its `#undef`.
pub fn interface_declarations(interfaces: &BTreeMap<&str, &super::InterfaceCode>) -> String {
    let mut text = format!(
        "\n// Data interfaces (slots in name order). The dispatch's interface buffer starts with a \
         header of\n// `instances × SPARX_INTERFACE_COUNT` word offsets of the records.\n\
         static const uint SPARX_INTERFACE_COUNT = {}u;\n\n\
         uint* sparx_interface(SparxCtx ctx, uint slot)\n{{\n    \
         uint* b = g_buffers.ptr[ctx.interfaces];\n    \
         return b + b[ctx.instance * SPARX_INTERFACE_COUNT + slot];\n}}\n",
        interfaces.len()
    );
    for (slot, (name, code)) in interfaces.iter().enumerate() {
        let _ = writeln!(
            text,
            "\n// `{name}` v{}\n#define {SLOT_DEFINE} {slot}u",
            code.version
        );
        text.push_str(&ensure_newline(&code.slang));
        let _ = writeln!(text, "#undef {SLOT_DEFINE}");
    }
    text
}

/// One module call: its stack position, use and code.
struct Call<'a> {
    index: usize,
    module: &'a ModuleUse,
    code: &'a ModuleCode,
}

/// One stage's kernel, or every problem found generating it.
pub(super) fn kernel(
    source: &EmitterSource,
    emitter: &Emitter,
    layout: &AttributeLayout,
    inputs: &KernelInputs,
    stage: Stage,
) -> Result<GeneratedKernel, Vec<VfxDiagnostic>> {
    let mut errors = Vec::new();
    let calls: Vec<Call> = stack(emitter, stage)
        .iter()
        .enumerate()
        .filter_map(|(index, module)| {
            resolve(source, inputs, stage, index, &module.module, &mut errors).map(|code| Call {
                index,
                module,
                code,
            })
        })
        .collect();
    let checker = Checker {
        source,
        layout,
        stage,
        resources: EmitterResources::of(emitter),
    };
    let mut bodies = Vec::new();
    for call in &calls {
        checker.module(call, &mut errors);
        match checker.params(call, &mut errors) {
            Some(params) => bodies.push(params),
            None => bodies.push(Vec::new()),
        }
    }
    let functions = distinct_functions(&checker, &calls, &mut errors);
    let placed = places_spawns(emitter, stage);
    let sourced = stage == Stage::Spawn && emitter.source().is_some();
    let collisions = stage == Stage::Update && source.effect.collision_source(source.emitter);
    let mut interfaces = interfaces(&checker, &calls, inputs, &mut errors);
    if placed {
        match inputs.interfaces.get_key_value(TransformInterface::NAME) {
            Some((k, code)) => {
                interfaces.insert(k.as_str(), code);
            }
            // A module naming `transform` has reported the missing API already.
            None if calls.iter().any(|c| {
                c.code
                    .descriptor
                    .interfaces
                    .iter()
                    .any(|i| i == TransformInterface::NAME)
            }) => {}
            None => errors.push(source.error(
                None,
                stage,
                "/sim_space",
                "a `World` emitter spawns through the `transform` data interface, which has no \
                 Slang API here"
                    .to_owned(),
            )),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let base = match stage {
        Stage::Spawn => 0,
        Stage::Update => emitter.spawn_stack.len(),
    };
    let mut text = Text::default();
    text.header(stage);
    text.push(&layout.slang_declarations());
    text.interfaces(&interfaces);
    text.push(&effect_params(source));
    for (name, call) in &functions {
        text.module(name, call);
    }
    let curves = calls.iter().any(|c| {
        c.module
            .args
            .values()
            .any(|a| matches!(a, ParamValue::Curve(_)))
    });
    text.glue(
        layout,
        stage,
        &calls,
        &bodies,
        base,
        Needs {
            curves,
            placed,
            sourced,
        },
    );
    text.entry(stage, sourced, collisions);
    let normalized = text.0;
    let key = key(stage, &normalized, &interfaces, &inputs.defines);
    let glue = source.glue_file().replace('\\', "/");
    Ok(GeneratedKernel {
        stage,
        entry: entry_name(stage),
        key,
        source: normalized.replace(GLUE, &glue),
        interfaces: interfaces.keys().map(|k| (*k).to_owned()).collect(),
        modules: calls
            .iter()
            .map(|c| KernelModule {
                reference: c.module.module.clone(),
                file: c.code.file.replace('\\', "/"),
                index: c.index,
            })
            .collect(),
    })
}

/// Whether `stage`'s glue places spawned particles in the world: a `World` emitter's Spawn stack
/// writes emitter-relative positions and velocities, which the glue then transforms by the
/// instance's world transform (`transform`'s `sparx_transform_point` and `_vector`), so modules
/// never add the emitter's origin themselves (ADR-0240 item 8).
fn places_spawns(emitter: &Emitter, stage: Stage) -> bool {
    stage == Stage::Spawn && emitter.sim_space == SimSpace::World
}

/// The entry point of `stage`'s kernel.
fn entry_name(stage: Stage) -> &'static str {
    match stage {
        Stage::Spawn => "sparx_spawn",
        Stage::Update => "sparx_update",
    }
}

fn key(
    stage: Stage,
    normalized: &str,
    interfaces: &BTreeMap<&str, &super::InterfaceCode>,
    defines: &BTreeMap<String, String>,
) -> String {
    let mut hasher = blake3::Hasher::new();
    let mut part = |bytes: &[u8]| {
        hasher.update(&(bytes.len() as u64).to_le_bytes());
        hasher.update(bytes);
    };
    part(b"concordia-sparx-kernel");
    part(&TEMPLATE_VERSION.to_le_bytes());
    part(entry_name(stage).as_bytes());
    for (name, code) in interfaces {
        part(name.as_bytes());
        part(&code.version.to_le_bytes());
    }
    for (name, value) in defines {
        part(name.as_bytes());
        part(value.as_bytes());
    }
    part(normalized.as_bytes());
    hasher.finalize().to_hex().to_string()
}

/// Checks one stage's modules against the layout and the effect.
struct Checker<'a> {
    source: &'a EmitterSource<'a>,
    layout: &'a AttributeLayout,
    stage: Stage,
    resources: EmitterResources,
}

impl Checker<'_> {
    fn error(&self, call: &Call, path: &str, message: String) -> VfxDiagnostic {
        let at = format!("/{}/{}{path}", self.stage.stack(), call.index);
        self.source
            .error(Some(&call.module.module), self.stage, &at, message)
    }

    /// The module's name and attributes: identifiers, in the layout, of the layout's types.
    fn module(&self, call: &Call, errors: &mut Vec<VfxDiagnostic>) {
        let (name, d) = (&call.code.name, &call.code.descriptor);
        if !is_identifier(name) {
            errors.push(self.error(
                call,
                "/module",
                format!("module name `{name}` is not a Slang identifier"),
            ));
        }
        for (attr, ty) in d.reads.iter().chain(&d.writes) {
            if !is_identifier(attr) {
                errors.push(self.error(
                    call,
                    "/module",
                    format!("`{name}`'s attribute `{attr}` is not a Slang identifier"),
                ));
                continue;
            }
            if TICK_FLAGS.contains(&attr.as_str()) {
                if *ty != AttrType::U32 {
                    errors.push(self.error(
                        call,
                        "/module",
                        format!("`{name}` declares `{attr}` as {ty:?}, not U32"),
                    ));
                }
                continue;
            }
            match self.layout.region(attr) {
                None => errors.push(self.error(
                    call,
                    "/module",
                    format!("`{name}` uses `{attr}`, which the emitter's layout lacks"),
                )),
                Some(region) if region.ty != *ty => errors.push(self.error(
                    call,
                    "/module",
                    format!(
                        "`{name}` declares `{attr}` as {ty:?}, the layout has {:?}",
                        region.ty
                    ),
                )),
                Some(_) => {}
            }
        }
    }

    /// `p.<param> = <expression>;` for every parameter, or `None` after reporting a problem.
    fn params(&self, call: &Call, errors: &mut Vec<VfxDiagnostic>) -> Option<Vec<String>> {
        let before = errors.len();
        let d = &call.code.descriptor;
        for arg in call.module.args.keys() {
            if !d.params.contains_key(arg) {
                errors.push(self.error(
                    call,
                    &format!("/args/{arg}"),
                    format!("`{}` has no parameter `{arg}`", call.code.name),
                ));
            }
        }
        let mut lines = Vec::new();
        for (ordinal, (name, param)) in d.params.iter().enumerate() {
            if !is_identifier(name) {
                errors.push(self.error(
                    call,
                    "/module",
                    format!(
                        "`{}`'s parameter `{name}` is not a Slang identifier",
                        call.code.name
                    ),
                ));
                continue;
            }
            let expr = match call.module.args.get(name) {
                None => Ok(literal(&param.default)),
                Some(value) => self.argument(value, param.ty, ordinal),
            };
            match expr {
                Ok(expr) => lines.push(format!("p.{name} = {expr};")),
                Err(message) => {
                    errors.push(self.error(call, &format!("/args/{name}"), message));
                }
            }
        }
        (errors.len() == before).then_some(lines)
    }

    /// The Slang expression of an argument of type `ty`, the parameter's `ordinal`-th.
    fn argument(&self, value: &ParamValue, ty: AttrType, ordinal: usize) -> Result<String, String> {
        let typed = |v: &Value| match v.ty() == ty {
            true => Ok(()),
            false => Err(format!("{:?} where the parameter is {ty:?}", v.ty())),
        };
        match value {
            ParamValue::Lit(v) => typed(v).map(|()| literal(v)),
            ParamValue::Param { name, scale } => {
                let effect = &self.source.effect.params;
                let index = effect.keys().position(|k| k == name);
                match (index, effect.get(name)) {
                    (Some(i), Some(v)) if v.ty() == ty => {
                        Ok(scaled(&format!("e.{}", param_field(name, i)), ty, *scale))
                    }
                    (Some(_), Some(v)) => Err(format!(
                        "effect parameter `{name}` is {:?}, the module parameter is {ty:?}",
                        v.ty()
                    )),
                    _ => Err(format!("the effect has no parameter `{name}`")),
                }
            }
            ParamValue::Random { min, max } => {
                typed(min)?;
                typed(max)?;
                Ok(random(min, max, ordinal))
            }
            ParamValue::Curve(c) => {
                let slot = self.resources.curve_slot(c).unwrap_or_default();
                let sample = format!("sparx_curve_at_age(ctx, {slot}u, a_age, a_lifetime)");
                match ty {
                    AttrType::F32 => Ok(format!("{sample}.x")),
                    AttrType::Float2 => Ok(format!("{sample}.xy")),
                    AttrType::Float3 => Ok(format!("{sample}.xyz")),
                    AttrType::Float4 => Ok(sample),
                    AttrType::U32 | AttrType::I32 => {
                        Err(format!("a curve gives floats, the parameter is {ty:?}"))
                    }
                }
            }
            ParamValue::Texture(t) => match ty {
                AttrType::U32 => Ok(format!(
                    "{}u",
                    self.resources.texture_slot(t).unwrap_or_default()
                )),
                _ => Err(format!(
                    "a texture fills a `U32` parameter (its slot), the parameter is {ty:?}"
                )),
            },
            ParamValue::Bind(_) | ParamValue::Entity(_) => Err(
                "`Bind(..)` and `Entity(..)` belong in `VfxEffect.params`, not module arguments"
                    .to_owned(),
            ),
        }
    }
}

/// Each module function once (a module may run several times in a stack), in first-use order;
/// two modules with one function name are an error.
fn distinct_functions<'a>(
    checker: &Checker,
    calls: &'a [Call<'a>],
    errors: &mut Vec<VfxDiagnostic>,
) -> Vec<(String, &'a Call<'a>)> {
    let mut seen: Vec<(String, &Call)> = Vec::new();
    for call in calls {
        match seen.iter().find(|(name, _)| *name == call.code.name) {
            Some((_, first)) if first.code != call.code => errors.push(checker.error(
                call,
                "/module",
                format!(
                    "`{}` and `{}` both define the function `{}`",
                    first.module.module, call.module.module, call.code.name
                ),
            )),
            Some(_) => {}
            None => seen.push((call.code.name.clone(), call)),
        }
    }
    seen
}

/// The interfaces this stage's modules name, each with its Slang API.
fn interfaces<'a>(
    checker: &Checker,
    calls: &[Call],
    inputs: &'a KernelInputs,
    errors: &mut Vec<VfxDiagnostic>,
) -> BTreeMap<&'a str, &'a super::InterfaceCode> {
    let mut out = BTreeMap::new();
    for call in calls {
        let implied = call.module.args.values().filter_map(|a| match a {
            ParamValue::Curve(_) => Some(CurveInterface::NAME),
            ParamValue::Texture(_) => Some(TextureInterface::NAME),
            _ => None,
        });
        let named = call.code.descriptor.interfaces.iter().map(String::as_str);
        for name in named.chain(implied) {
            match inputs.interfaces.get_key_value(name) {
                Some((k, code)) => {
                    out.insert(k.as_str(), code);
                }
                None => errors.push(checker.error(
                    call,
                    "/module",
                    format!("the `{name}` data interface has no Slang API here"),
                )),
            }
        }
    }
    out
}

/// The effect's parameters as the struct each instance's values are read from.
fn effect_params(source: &EmitterSource) -> String {
    let fields: BTreeMap<String, AttrType> = source
        .effect
        .params
        .iter()
        .enumerate()
        .map(|(i, (name, v))| (param_field(name, i), v.ty()))
        .collect();
    let mut text = format!(
        "\n// The effect's parameters, one per instance.\n{}",
        slang_struct("SparxEffectParams", &fields)
    );
    text += "\n// An instance's parameters: 4 words per parameter, in name order (`param_words`).\n\
             SparxEffectParams sparx_load_params(uint* p, uint base)\n{\n    SparxEffectParams e = {};\n";
    for (i, (name, v)) in source.effect.params.iter().enumerate() {
        let _ = writeln!(
            text,
            "    e.{} = sparx_get_{}(p, (base + {}u) * 4u);",
            param_field(name, i),
            type_suffix(v.ty()),
            PARAM_WORDS * i as u32
        );
    }
    text + "    return e;\n}\n"
}

/// Words each effect parameter takes in an instance's parameter block.
pub const PARAM_WORDS: u32 = 4;

/// Words of one instance's parameter block for `effect` (at least one parameter's worth).
pub fn param_stride(effect: &crate::format::Effect) -> u32 {
    PARAM_WORDS * (effect.params.len().max(1) as u32)
}

/// An instance's parameter block: each of `effect`'s parameters (in name order) as
/// [`PARAM_WORDS`] little-endian words, from `values` where given, else the effect's default.
pub fn param_words(effect: &crate::format::Effect, values: &BTreeMap<String, Value>) -> Vec<u32> {
    let mut words = vec![0u32; param_stride(effect) as usize];
    for (i, (name, default)) in effect.params.iter().enumerate() {
        let v = values
            .get(name)
            .filter(|v| v.ty() == default.ty())
            .unwrap_or(default);
        let at = PARAM_WORDS as usize * i;
        let parts: Vec<u32> = match *v {
            Value::F32(x) => vec![x.to_bits()],
            Value::Float2(x) => x.iter().map(|c| c.to_bits()).collect(),
            Value::Float3(x) => x.iter().map(|c| c.to_bits()).collect(),
            Value::Float4(x) => x.iter().map(|c| c.to_bits()).collect(),
            Value::U32(x) => vec![x],
            Value::I32(x) => vec![x as u32],
        };
        words[at..at + parts.len()].copy_from_slice(&parts);
    }
    words
}

/// The `SparxEffectParams` field of effect parameter `name` (the `index`-th by name).
fn param_field(name: &str, index: usize) -> String {
    match is_identifier(name) && !name.starts_with("sparx_") {
        true => name.to_owned(),
        false => format!("sparx_param_{index}"),
    }
}

fn float(v: f32) -> String {
    match v.is_finite() {
        true => format!("{v:?}"),
        false => format!("asfloat({:#010x}u)", v.to_bits()),
    }
}

fn vector(name: &str, v: &[f32]) -> String {
    let parts: Vec<_> = v.iter().map(|c| float(*c)).collect();
    format!("{name}({})", parts.join(", "))
}

/// A literal value in Slang.
fn literal(v: &Value) -> String {
    match v {
        Value::F32(x) => float(*x),
        Value::Float2(x) => vector("float2", x),
        Value::Float3(x) => vector("float3", x),
        Value::Float4(x) => vector("float4", x),
        Value::U32(x) => format!("{x}u"),
        Value::I32(i32::MIN) => "asint(0x80000000u)".to_owned(),
        Value::I32(x) => format!("int({x})"),
    }
}

/// `expr` times `scale` (left alone when it is 1).
fn scaled(expr: &str, ty: AttrType, scale: f32) -> String {
    if scale == 1.0 {
        return expr.to_owned();
    }
    let s = float(scale);
    match ty {
        AttrType::U32 => format!("uint(float({expr}) * {s})"),
        AttrType::I32 => format!("int(float({expr}) * {s})"),
        _ => format!("{expr} * {s}"),
    }
}

/// A uniform draw between `min` and `max` from the argument's own streams.
fn random(min: &Value, max: &Value, ordinal: usize) -> String {
    let stream = |c: usize| format!("{}u", 4 * ordinal + c);
    let draw = |c: usize| format!("sparx_argument_random(ctx, {})", stream(c));
    let (lo, hi) = (literal(min), literal(max));
    match min.ty() {
        AttrType::F32 => format!("lerp({lo}, {hi}, {})", draw(0)),
        AttrType::Float2 | AttrType::Float3 | AttrType::Float4 => {
            let n = width(min.ty());
            let t: Vec<_> = (0..n).map(draw).collect();
            format!("lerp({lo}, {hi}, float{n}({}))", t.join(", "))
        }
        AttrType::U32 | AttrType::I32 => {
            format!("sparx_argument_between(ctx, {}, {lo}, {hi})", stream(0))
        }
    }
}

fn width(ty: AttrType) -> usize {
    match ty {
        AttrType::Float2 => 2,
        AttrType::Float3 => 3,
        AttrType::Float4 => 4,
        _ => 1,
    }
}

fn ensure_newline(text: &str) -> String {
    match text.ends_with('\n') {
        true => text.to_owned(),
        false => format!("{text}\n"),
    }
}

/// The local holding attribute `name` in the glue.
fn local(name: &str) -> String {
    format!("a_{name}")
}

fn type_suffix(ty: AttrType) -> &'static str {
    match ty {
        AttrType::F32 => "float",
        AttrType::Float2 => "float2",
        AttrType::Float3 => "float3",
        AttrType::Float4 => "float4",
        AttrType::U32 => "uint",
        AttrType::I32 => "int",
    }
}

/// What the glue adds beyond the stack.
#[derive(Debug, Clone, Copy)]
struct Needs {
    /// A `Curve` argument samples at the particle's normalized age (Update loads `lifetime`).
    curves: bool,
    /// Spawned particles are placed in the world ([`places_spawns`]).
    placed: bool,
    /// The emitter spawns at another emitter's particles (`SpawnRule::FromParticles`).
    sourced: bool,
}

/// The Update glue's return: bit 0 the alive flag, bit 1 the collision flag (M21 21.56).
const UPDATE_RETURN: &str = "(a_alive != 0u ? 1u : 0u) | (a_collided != 0u ? 2u : 0u)";

/// The generated text, which knows its own line count (for `#line`).
#[derive(Default)]
struct Text(String);

impl Text {
    fn push(&mut self, text: &str) {
        self.0.push_str(text);
    }

    /// `#line` naming the glue at the next line's real number.
    fn glue_line(&mut self) {
        let next = self.0.matches('\n').count() + 2;
        let _ = writeln!(self.0, "#line {next} \"{GLUE}\"");
    }

    fn header(&mut self, stage: Stage) {
        self.glue_line();
        let _ = writeln!(
            self.0,
            "// Sparx kernel, template v{TEMPLATE_VERSION}: the {stage:?} stage of one emitter. \
             Generated by concordia-sparx; do not edit.\nimport bindless;\nimport sparx_sim;\n"
        );
        self.push(PRELUDE);
        self.push("\n");
    }

    fn interfaces(&mut self, interfaces: &BTreeMap<&str, &super::InterfaceCode>) {
        self.push(&interface_declarations(interfaces));
    }

    fn module(&mut self, name: &str, call: &Call) {
        let _ = writeln!(self.0, "\n// Module `{}`.", call.module.module);
        self.push(&module_structs(name, &call.code.descriptor));
        let file = call.code.file.replace('\\', "/");
        let _ = writeln!(self.0, "#line 1 \"{file}\"");
        self.push(&ensure_newline(&call.code.source));
        self.glue_line();
    }

    /// `sparx_<stage>_particle`: load, the stack, (`placed`: into the world), store; returns
    /// the alive flag (Update: and the collision flag, [`UPDATE_RETURN`]).
    fn glue(
        &mut self,
        layout: &AttributeLayout,
        stage: Stage,
        calls: &[Call],
        params: &[Vec<String>],
        base: usize,
        needs: Needs,
    ) {
        let name = match stage {
            Stage::Spawn => "sparx_spawn_particle",
            Stage::Update => "sparx_update_particle",
        };
        let place = match (stage, needs.sourced) {
            (Stage::Spawn, false) => ", float sparx_place",
            (Stage::Spawn, true) => {
                ", float sparx_place, uint sparx_sourced, float3 sparx_source_position, \
                 uint sparx_source_id"
            }
            (Stage::Update, _) => "",
        };
        let _ = writeln!(
            self.0,
            "\n// The {stage:?} stack.\nuint {name}(uint* pool, uint instance, uint slot, \
             SparxEffectParams e, SparxCtx ctx{place})\n{{\n    uint a_{ALIVE} = 1u;"
        );
        if stage == Stage::Update {
            let _ = writeln!(self.0, "    uint a_{COLLIDED} = 0u;");
        }
        let simulated: BTreeSet<&str> = [Builtin::Age, Builtin::Position, Builtin::Velocity]
            .map(Builtin::name)
            .into();
        let touched: BTreeSet<&str> = calls
            .iter()
            .flat_map(|c| {
                c.code
                    .descriptor
                    .reads
                    .keys()
                    .chain(c.code.descriptor.writes.keys())
            })
            .map(String::as_str)
            .chain([Builtin::Id.name()])
            .chain(needs.curves.then_some(Builtin::Lifetime.name()))
            .chain(simulated.iter().copied())
            .collect();
        let written: BTreeSet<&str> = calls
            .iter()
            .flat_map(|c| c.code.descriptor.writes.keys())
            .map(String::as_str)
            .chain([Builtin::Age.name(), Builtin::Position.name()])
            .collect();
        for r in layout.regions() {
            let (ty, a) = (slang_type(r.ty), local(&r.name));
            match stage {
                Stage::Spawn
                    if matches!(r.builtin, Some(Builtin::Id) | Some(Builtin::SpawnIndex)) =>
                {
                    let _ = writeln!(self.0, "    uint {a} = ctx.id;");
                }
                Stage::Spawn if needs.sourced && r.builtin == Some(Builtin::RibbonId) => {
                    let _ = writeln!(
                        self.0,
                        "    uint {a} = sparx_sourced != 0u ? sparx_source_id : 0u;"
                    );
                }
                Stage::Spawn => {
                    let _ = writeln!(self.0, "    {ty} {a} = {ty}(0);");
                }
                Stage::Update if touched.contains(r.name.as_str()) => {
                    let _ = writeln!(
                        self.0,
                        "    {ty} {a} = sparx_get_{}(pool, sparx_{}_address(instance, slot));",
                        type_suffix(r.ty),
                        r.name
                    );
                }
                Stage::Update => {}
            }
        }
        if stage == Stage::Update {
            let _ = writeln!(self.0, "    ctx.id = a_id;\n    a_age = a_age + ctx.dt;");
        }
        for (call, lines) in calls.iter().zip(params) {
            self.call(call, lines, base);
        }
        if stage == Stage::Update {
            self.push("    a_position = a_position + a_velocity * ctx.dt;\n");
        }
        if needs.sourced {
            self.push(
                "    // At a source particle: the stack's position offset from it (`FromParticles`).\n    \
                 if (sparx_sourced != 0u)\n    {\n",
            );
            match needs.placed {
                true => self.push(
                    "        a_position = sparx_source_position + sparx_transform_vector(ctx, \
                     a_position);\n        a_velocity = sparx_transform_vector(ctx, a_velocity);\n",
                ),
                false => self.push("        a_position = sparx_source_position + a_position;\n"),
            }
            self.push("    }\n");
        }
        if needs.placed && needs.sourced {
            self.push("    else\n    {\n");
        }
        if needs.placed {
            self.push(
                "    // World space: the stack's emitter-relative spawn, placed by the instance at \
                 `sparx_place` of\n    // its way from last tick's transform to this tick's.\n    \
                 a_position = lerp(sparx_transform_previous_point(ctx, a_position), \
                 sparx_transform_point(ctx, a_position), sparx_place);\n    \
                 a_velocity = sparx_transform_vector(ctx, a_velocity);\n",
            );
        }
        if needs.placed && needs.sourced {
            self.push("    }\n");
        }
        for r in layout.regions() {
            if stage == Stage::Spawn || written.contains(r.name.as_str()) {
                let _ = writeln!(
                    self.0,
                    "    sparx_set_{}(pool, sparx_{}_address(instance, slot), {});",
                    type_suffix(r.ty),
                    r.name,
                    local(&r.name)
                );
            }
        }
        match stage {
            Stage::Spawn => {
                let _ = writeln!(self.0, "    return a_{ALIVE};\n}}");
            }
            Stage::Update => {
                let _ = writeln!(self.0, "    return {UPDATE_RETURN};\n}}");
            }
        }
    }

    /// One module call: its index in `ctx`, reads, inout writes, parameters, the call, the writes back.
    fn call(&mut self, call: &Call, params: &[String], base: usize) {
        let n = pascal_case(&call.code.name);
        let d = &call.code.descriptor;
        let _ = writeln!(
            self.0,
            "    // {}: `{}`\n    {{\n        ctx.module = {}u;\n        {n}Reads r = {{}};",
            call.index,
            call.module.module,
            base + call.index
        );
        for attr in d.reads.keys() {
            let _ = writeln!(self.0, "        r.{attr} = {};", local(attr));
        }
        let _ = writeln!(self.0, "        {n}Writes w = {{}};");
        for attr in d.writes.keys() {
            let _ = writeln!(self.0, "        w.{attr} = {};", local(attr));
        }
        let _ = writeln!(self.0, "        {n}Params p = {{}};");
        for line in params {
            let _ = writeln!(self.0, "        {line}");
        }
        let _ = writeln!(self.0, "        {}(r, w, p, ctx);", call.code.name);
        for attr in d.writes.keys() {
            let _ = writeln!(self.0, "        {} = w.{attr};", local(attr));
        }
        self.push("    }\n");
    }

    /// The entry point: one particle per thread of an indirect dispatch over every instance of
    /// the definition (`sparx_sim.slang`'s ABI; the passes are `concordia-render::sparx::sim`).
    /// `collisions`: another emitter spawns at this one's collisions, so Update flags them.
    fn entry(&mut self, stage: Stage, sourced: bool, collisions: bool) {
        self.push(ENTRY_COMMON);
        match (stage, sourced) {
            (Stage::Spawn, false) => self.push(SPAWN_ENTRY),
            (Stage::Spawn, true) => self.push(SOURCED_SPAWN_ENTRY),
            (Stage::Update, _) => {
                let store = match collisions {
                    true => COLLISION_STORE,
                    false => "",
                };
                self.push(&UPDATE_ENTRY.replace(COLLISION_SLOT, store));
            }
        }
    }
}

/// What both entry points share: the ABI and the module context of a slice's record.
const ENTRY_COMMON: &str = "
// The simulation's bindings are sparx_sim.slang's (imported above).
// The module context for slice `s`'s particle `id`, at the record's emitter age `age_word`.
// Its data interfaces' records are the dispatch's interface buffer's, for instance `s`.
SparxCtx sparx_context(SparxSimPush push, uint s, uint id, uint age_word)
{
    SparxCtx ctx = {};
    ctx.dt = asfloat(sparx_record(push, s, SPARX_RECORD_DT));
    ctx.emitter_age = asfloat(sparx_record(push, s, age_word));
    ctx.seed = uint2(sparx_record(push, s, SPARX_RECORD_SEED_LO), sparx_record(push, s, SPARX_RECORD_SEED_HI));
    ctx.id = id;
    ctx.module = 0u;
    ctx.tick = sparx_record(push, s, SPARX_RECORD_TICK);
    ctx.interfaces = push.interfaces;
    ctx.instance = s;
    return ctx;
}
";

/// Spawn: thread `t` is the `j`th new particle of its slice; it pops the dead stack's
/// `dead - 1 - j`th slot, takes `Id` = the spawn counter + `j` and joins the alive list.
const SPAWN_ENTRY: &str = "
[shader(\"compute\")]
[numthreads(64, 1, 1)]
void sparx_spawn(uint3 tid : SV_DispatchThreadID, uniform SparxSimPush push)
{
    uint* spawn_prefix = sparx_buffer(push.spawn_prefix);
    uint t = sparx_thread(tid);
    if (t >= spawn_prefix[push.slices])
    {
        return;
    }
    uint s = sparx_slice_of(spawn_prefix, push.slices, t);
    uint j = t - spawn_prefix[s];
    uint base = s * push.capacity;
    uint dead = sparx_counter(push, s, SPARX_DEAD);
    uint slot = sparx_buffer(push.dead)[base + dead - 1u - j];
    uint id = sparx_counter(push, s, SPARX_SPAWNED) + j;
    sparx_buffer(push.alive)[base + sparx_counter(push, s, SPARX_ALIVE) + j] = slot;
    SparxEffectParams e = sparx_load_params(sparx_buffer(push.params), s * push.param_words);
    SparxCtx ctx = sparx_context(push, s, id, SPARX_RECORD_SPAWN_AGE);
    // Where along the instance's movement it spawns (`sim::SpawnPlacement`; `World` only).
    uint trail = sparx_record(push, s, SPARX_RECORD_PLACE_TRAIL);
    float sparx_place = j < trail
        ? asfloat(sparx_record(push, s, SPARX_RECORD_PLACE_FIRST)) + float(j) * asfloat(sparx_record(push, s, SPARX_RECORD_PLACE_SPACING))
        : asfloat(sparx_record(push, s, SPARX_RECORD_PLACE_REST));
    sparx_spawn_particle(sparx_buffer(push.attributes), s, slot, e, ctx, sparx_place);
}
";

/// Spawn of an emitter spawning at another's particles (`SpawnRule::FromParticles`): as
/// [`SPAWN_ENTRY`], its first `SOURCE_EACH` × the source slice's listed count new particles each
/// at the source's `j / SOURCE_EACH`th listed particle (the record's source words; M21 21.52: live
/// particles, or those killed in the source's last step).
const SOURCED_SPAWN_ENTRY: &str = "
[shader(\"compute\")]
[numthreads(64, 1, 1)]
void sparx_spawn(uint3 tid : SV_DispatchThreadID, uniform SparxSimPush push)
{
    uint* spawn_prefix = sparx_buffer(push.spawn_prefix);
    uint t = sparx_thread(tid);
    if (t >= spawn_prefix[push.slices])
    {
        return;
    }
    uint s = sparx_slice_of(spawn_prefix, push.slices, t);
    uint j = t - spawn_prefix[s];
    uint base = s * push.capacity;
    uint dead = sparx_counter(push, s, SPARX_DEAD);
    uint slot = sparx_buffer(push.dead)[base + dead - 1u - j];
    uint id = sparx_counter(push, s, SPARX_SPAWNED) + j;
    sparx_buffer(push.alive)[base + sparx_counter(push, s, SPARX_ALIVE) + j] = slot;
    SparxEffectParams e = sparx_load_params(sparx_buffer(push.params), s * push.param_words);
    SparxCtx ctx = sparx_context(push, s, id, SPARX_RECORD_SPAWN_AGE);
    uint trail = sparx_record(push, s, SPARX_RECORD_PLACE_TRAIL);
    float sparx_place = j < trail
        ? asfloat(sparx_record(push, s, SPARX_RECORD_PLACE_FIRST)) + float(j) * asfloat(sparx_record(push, s, SPARX_RECORD_PLACE_SPACING))
        : asfloat(sparx_record(push, s, SPARX_RECORD_PLACE_REST));
    // The source particle this spawn is at (the first `each` × its alive count spawns).
    uint each = sparx_record(push, s, SPARX_RECORD_SOURCE_EACH);
    uint sourced = 0u;
    float3 at = float3(0.0, 0.0, 0.0);
    uint source_id = 0u;
    if (each != 0u)
    {
        if (j < each * sparx_source_listed(push, s))
        {
            sourced = 1u;
            uint source_slot = sparx_source_slot(push, s, j / each);
            uint* source = sparx_buffer(sparx_record(push, s, SPARX_RECORD_SOURCE_ATTRIBUTES));
            at = sparx_get_float3(source, sparx_record(push, s, SPARX_RECORD_SOURCE_POSITION) + source_slot * 16u);
            source_id = sparx_get_uint(source, sparx_record(push, s, SPARX_RECORD_SOURCE_ID) + source_slot * 4u);
        }
    }
    sparx_spawn_particle(sparx_buffer(push.attributes), s, slot, e, ctx, sparx_place, sourced, at, source_id);
}
";

/// Where [`UPDATE_ENTRY`] stores the collision flag of a collision source.
const COLLISION_SLOT: &str = "    // sparx: collisions\n";

/// A collision source's Update stores each listed particle's collision flag for compaction's
/// collision list (M21 21.56: `SPARX_SOURCE_COLLISION`).
const COLLISION_STORE: &str = "    sparx_buffer(push.collide_flags)[at] = collided;\n";

/// Update: thread `t` is the `i`th listed particle of its slice; it writes its survival flag
/// (a paused slice's particles survive untouched) and, for a collision source, its collision flag.
const UPDATE_ENTRY: &str = "
[shader(\"compute\")]
[numthreads(64, 1, 1)]
void sparx_update(uint3 tid : SV_DispatchThreadID, uniform SparxSimPush push)
{
    uint* work_prefix = sparx_buffer(push.work_prefix);
    uint t = sparx_thread(tid);
    if (t >= work_prefix[push.slices])
    {
        return;
    }
    uint s = sparx_slice_of(work_prefix, push.slices, t);
    uint at = s * push.capacity + t - work_prefix[s];
    uint alive = 1u;
    uint collided = 0u;
    if ((sparx_record(push, s, SPARX_RECORD_FLAGS) & SPARX_PAUSED) == 0u)
    {
        uint slot = sparx_buffer(push.alive)[at];
        SparxEffectParams e = sparx_load_params(sparx_buffer(push.params), s * push.param_words);
        SparxCtx ctx = sparx_context(push, s, 0u, SPARX_RECORD_UPDATE_AGE);
        uint flags = sparx_update_particle(sparx_buffer(push.attributes), s, slot, e, ctx);
        alive = flags & 1u;
        collided = (flags >> 1u) & 1u;
    }
    sparx_buffer(push.flags)[at] = alive;
    // sparx: collisions
}
";
