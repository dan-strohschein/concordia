//! Validation of effects: every error is collected, each with a JSON Pointer and a fix.
//!
//! [`validate`] checks an effect's structure alone. [`validate_with`] also checks every module
//! stack against the modules' descriptors (references, argument names, types and ranges) and runs
//! the module contract ([`check_stacks`]) over each emitter whose modules all resolve. Built-in
//! modules resolve through [`builtin_module`]; `asset:` modules through a [`ModuleResolver`].

use std::collections::{BTreeMap, BTreeSet};

use concordia_core::suggest::did_you_mean;
use concordia_reflect::{Reflect, ReflectError, validate_json_all};
use concordia_scene::SceneError;
use serde::{Deserialize, Serialize};

use crate::contract::{ALIVE, COLLIDED, StackModule, Stacks, check_stacks};
use crate::format::{
    AttrType, Blend, Effect, Emitter, Facing, ModuleUse, ParamValue, RendererDesc, RibbonFacing,
    RibbonUv, SpawnRule, Value,
};
use crate::interface::{InterfaceRegistry, Requirement, Unavailable};
use crate::layout::Builtin;
use crate::module::{
    BUILTIN_MODULES, BUILTIN_PREFIX, ModuleDescriptor, ModuleParam, Stage, builtin_module,
    read_module,
};

/// Per-particle names the simulation keeps besides [`Builtin::ALL`]: `alive`, the flag 11.6's
/// compaction scans, and `collided`, the collision events' flag (M21 21.56).
pub const INTERNAL_ATTRIBUTES: &[&str] = &[ALIVE, COLLIDED];

/// Whether an emitter may not declare `name` as a custom attribute, in any case: a built-in
/// ([`Builtin::ALL`], the layout's list) or an [`INTERNAL_ATTRIBUTES`] name.
pub fn is_reserved_attribute(name: &str) -> bool {
    Builtin::ALL
        .iter()
        .map(|b| b.name())
        .chain(INTERNAL_ATTRIBUTES.iter().copied())
        .any(|reserved| reserved.eq_ignore_ascii_case(name))
}

/// The prefix of an asset module reference.
pub const ASSET_PREFIX: &str = "asset:";

/// Maps an `asset:` module reference to its descriptor (11.3b's `VfxModuleImporter` plugs in here).
///
/// `Ok(None)`: no such module asset. `Err(reason)`: it exists but could not be loaded. Any
/// `Fn(&str) -> Result<Option<ModuleDescriptor>, String>` is a resolver.
pub trait ModuleResolver {
    /// The descriptor of the module asset `reference` (`asset:<id>`) names.
    fn resolve_asset(&self, reference: &str) -> Result<Option<ModuleDescriptor>, String>;
}

impl<F> ModuleResolver for F
where
    F: Fn(&str) -> Result<Option<ModuleDescriptor>, String>,
{
    fn resolve_asset(&self, reference: &str) -> Result<Option<ModuleDescriptor>, String> {
        self(reference)
    }
}

/// A resolver that knows no module assets: only built-in modules resolve.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NoAssetModules;

impl ModuleResolver for NoAssetModules {
    fn resolve_asset(&self, _reference: &str) -> Result<Option<ModuleDescriptor>, String> {
        Ok(None)
    }
}

/// What kind of check a diagnostic comes from (ADR-0240).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[non_exhaustive]
pub enum DiagnosticKind {
    /// The file's shape, ranges, names and references.
    Schema,
    /// The module contract: stages, reads before writes, agreeing types, pure module source.
    Contract,
    /// Generating or compiling an emitter's kernels (`codegen`).
    Compile,
}

/// Where a `Compile` diagnostic happened: the module, emitter, stage and source position.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub struct CompileSite {
    /// The module reference (`builtin:vfx-module/<name>`, `asset:<id>`); `None` in generated glue.
    pub module: Option<String>,
    /// The emitter.
    pub emitter: String,
    /// The kernel's stage.
    pub stage: Stage,
    /// The file: a module's source, or `<effect path>#<emitter>` for generated glue.
    pub file: String,
    /// 1-based line (0: unknown).
    pub line: u32,
    /// 1-based column (0: unknown).
    pub col: u32,
}

/// A position in a source file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct SourceLocation {
    /// The file, project-relative (a module's source, the effect, or `<effect>#<emitter>` for
    /// generated glue).
    pub file: String,
    /// 1-based line (0: unknown).
    pub line: u32,
    /// 1-based column (0: unknown).
    pub col: u32,
}

/// One problem in an effect: where (a JSON Pointer into the effect), what, and how to fix it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub struct VfxDiagnostic {
    /// The check that found it.
    pub kind: DiagnosticKind,
    /// RFC 6901 JSON Pointer to the offending value (`""` is the root).
    pub path: String,
    /// What is wrong.
    pub message: String,
    /// How to fix it, when there is a likely fix.
    pub suggestion: Option<String>,
    /// For `Compile` diagnostics: the module, emitter, stage, file, line and column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compile: Option<CompileSite>,
    /// Where it is in the files (set by `vfx.validate` and reloads; see [`locate`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<SourceLocation>,
}

impl VfxDiagnostic {
    pub(crate) fn schema(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            kind: DiagnosticKind::Schema,
            path: path.into(),
            message: message.into(),
            suggestion: None,
            compile: None,
            location: None,
        }
    }

    pub(crate) fn contract(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            kind: DiagnosticKind::Contract,
            ..Self::schema(path, message)
        }
    }

    pub(crate) fn compile(path: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            kind: DiagnosticKind::Compile,
            ..Self::schema(path, message)
        }
    }

    pub(crate) fn suggesting(mut self, suggestion: Option<String>) -> Self {
        self.suggestion = suggestion;
        self
    }
}

/// Reads `.vfx.ron` text into a structurally valid effect, or every problem found.
///
/// Modules are not looked at; [`read_effect_with`] checks them too.
pub fn read_effect(text: &str) -> Result<Effect, Vec<VfxDiagnostic>> {
    read_checked(text, validate)
}

/// Reads `.vfx.ron` text into an effect valid against its modules ([`validate_with`]), or every
/// problem found.
pub fn read_effect_with(
    text: &str,
    modules: &dyn ModuleResolver,
) -> Result<Effect, Vec<VfxDiagnostic>> {
    read_checked(text, |effect| validate_with(effect, modules))
}

/// Reads `.vfx.ron` text into the effect model with no checks beyond its shape (syntax, fields
/// and types), so every later check ([`validate_for`]) can report alongside the structural ones.
pub fn read_effect_shape(text: &str) -> Result<Effect, Vec<VfxDiagnostic>> {
    read_checked(text, |_| Vec::new())
}

fn read_checked(
    text: &str,
    check: impl FnOnce(&Effect) -> Vec<VfxDiagnostic>,
) -> Result<Effect, Vec<VfxDiagnostic>> {
    let json = concordia_scene::document_json::<Effect>(text).map_err(|e| vec![from_scene(&e)])?;
    let shape: Vec<_> = validate_json_all(&json, Effect::type_info())
        .iter()
        .map(from_reflect)
        .collect();
    if !shape.is_empty() {
        return Err(shape);
    }
    let effect: Effect = serde_json::from_value(json)
        .map_err(|e| vec![VfxDiagnostic::schema("", format!("Effect: {e}"))])?;
    match check(&effect) {
        problems if problems.is_empty() => Ok(effect),
        problems => Err(problems),
    }
}

/// Every problem in `effect`, sorted by path: [`validate`]'s, then each module use checked
/// against its descriptor, then the module contract over every emitter whose modules all resolve
/// (an unresolved module could write what a later one reads, so its emitter's contract is not
/// guessed at). Emitters declare no attribute defaults in the format, so the contract sees none.
///
/// Every built-in data interface counts as available (an effect file doesn't depend on the
/// device); [`validate_for`] checks against what one engine provides.
pub fn validate_with(effect: &Effect, modules: &dyn ModuleResolver) -> Vec<VfxDiagnostic> {
    validate_for(effect, modules, &InterfaceEnv::all_builtins())
}

/// The data interfaces effects may use, and the ones a missing requirement turns off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterfaceEnv {
    /// Available interfaces, by name.
    pub available: BTreeSet<String>,
    /// Interfaces off for want of a requirement, with why and what to use instead.
    pub unavailable: BTreeMap<String, Unavailable>,
}

impl InterfaceEnv {
    /// Every built-in interface, every requirement met.
    pub fn all_builtins() -> Self {
        let registry = InterfaceRegistry::builtins();
        let all = [Requirement::SdfClipmap].into_iter().collect();
        Self::of(&registry, &all)
    }

    /// `registry`'s interfaces where the engine meets `provided`.
    pub fn of(registry: &InterfaceRegistry, provided: &BTreeSet<Requirement>) -> Self {
        Self {
            available: registry.available(provided),
            unavailable: registry.unavailable(provided),
        }
    }
}

/// [`validate_with`] against the interfaces `interfaces` holds: a module naming an interface that
/// a missing requirement turns off is a `Contract` diagnostic naming the requirement and the
/// interface to use instead.
pub fn validate_for(
    effect: &Effect,
    modules: &dyn ModuleResolver,
    interfaces: &InterfaceEnv,
) -> Vec<VfxDiagnostic> {
    let mut out = validate(effect);
    for (name, emitter) in &effect.emitters {
        check_emitter_modules(
            effect,
            emitter,
            &pointer(&["emitters", name]),
            modules,
            interfaces,
            &mut out,
        );
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

/// Modules naming an interface a missing requirement turns off.
fn check_unavailable(
    stack: &[StackModule<'_>],
    at: &str,
    interfaces: &InterfaceEnv,
    out: &mut Vec<VfxDiagnostic>,
) {
    for (i, module) in stack.iter().enumerate() {
        for name in &module.descriptor.interfaces {
            let Some(off) = interfaces.unavailable.get(name) else {
                continue;
            };
            let needs: Vec<_> = off.missing.iter().map(|r| r.describe()).collect();
            let suggestion = off.fallback.as_ref().map(|f| {
                format!(
                    "use a module on the `{f}` data interface instead (it needs no {})",
                    needs.join(" or ")
                )
            });
            out.push(
                VfxDiagnostic::contract(
                    format!("{at}/{i}"),
                    format!(
                        "`{}` needs the `{name}` data interface, which is unavailable: it needs \
                         {}",
                        module.reference,
                        needs.join(" and ")
                    ),
                )
                .suggesting(suggestion),
            );
        }
    }
}

fn check_emitter_modules(
    effect: &Effect,
    emitter: &Emitter,
    at: &str,
    modules: &dyn ModuleResolver,
    interfaces: &InterfaceEnv,
    out: &mut Vec<VfxDiagnostic>,
) {
    let mut resolve_stack = |stack: &str, uses: &[ModuleUse]| -> Vec<Option<ModuleDescriptor>> {
        uses.iter()
            .enumerate()
            .map(|(i, used)| {
                let here = format!("{at}/{stack}/{i}");
                let descriptor = resolve(&used.module, modules, &here, out)?;
                check_args(effect, used, &descriptor, &here, out);
                Some(descriptor)
            })
            .collect()
    };
    let spawn = resolve_stack("spawn_stack", &emitter.spawn_stack);
    let update = resolve_stack("update_stack", &emitter.update_stack);
    let (Some(spawn), Some(update)) = (
        resolved_stack(&emitter.spawn_stack, &spawn),
        resolved_stack(&emitter.update_stack, &update),
    ) else {
        return;
    };
    let defaults = BTreeMap::new();
    check_unavailable(&spawn, &format!("{at}/spawn_stack"), interfaces, out);
    check_unavailable(&update, &format!("{at}/update_stack"), interfaces, out);
    // Unavailable interfaces are reported above with their requirement, not as unknown names.
    let known: BTreeSet<String> = interfaces
        .available
        .iter()
        .chain(interfaces.unavailable.keys())
        .cloned()
        .collect();
    out.extend(check_stacks(&Stacks {
        at,
        spawn: &spawn,
        update: &update,
        defaults: &defaults,
        interfaces: &known,
    }));
}

/// The stack for the contract, if every module in it resolved.
fn resolved_stack<'a>(
    uses: &'a [ModuleUse],
    found: &'a [Option<ModuleDescriptor>],
) -> Option<Vec<StackModule<'a>>> {
    uses.iter()
        .zip(found)
        .map(|(used, descriptor)| {
            Some(StackModule {
                reference: &used.module,
                descriptor: descriptor.as_ref()?,
            })
        })
        .collect()
}

/// The descriptor `reference` names, or a diagnostic at `{at}/module`.
fn resolve(
    reference: &str,
    modules: &dyn ModuleResolver,
    at: &str,
    out: &mut Vec<VfxDiagnostic>,
) -> Option<ModuleDescriptor> {
    let here = format!("{at}/module");
    if reference.starts_with(BUILTIN_PREFIX) {
        let Some(builtin) = builtin_module(reference) else {
            out.push(
                VfxDiagnostic::schema(&here, format!("no built-in module is `{reference}`"))
                    .suggesting(Some(builtin_suggestion(reference))),
            );
            return None;
        };
        return match read_module(builtin.descriptor) {
            Ok(descriptor) => Some(descriptor),
            Err(problems) => {
                out.push(VfxDiagnostic::schema(
                    here,
                    format!("the built-in `{reference}` has an invalid descriptor: {problems:?}"),
                ));
                None
            }
        };
    }
    if reference.starts_with(ASSET_PREFIX) {
        return match modules.resolve_asset(reference) {
            Ok(Some(descriptor)) => Some(descriptor),
            Ok(None) => {
                out.push(
                    VfxDiagnostic::schema(&here, format!("no module asset is `{reference}`"))
                        .suggesting(Some(
                            "check the id against the project's `.vfxmod.ron` assets, or use a \
                             built-in module"
                                .into(),
                        )),
                );
                None
            }
            Err(reason) => {
                out.push(VfxDiagnostic::schema(
                    &here,
                    format!("the module asset `{reference}` could not be loaded: {reason}"),
                ));
                None
            }
        };
    }
    out.push(
        VfxDiagnostic::schema(
            &here,
            format!("`{reference}` is not a module reference (`{BUILTIN_PREFIX}<name>` or `{ASSET_PREFIX}<id>`)"),
        )
        .suggesting(Some(builtin_suggestion(reference))),
    );
    None
}

/// The nearest built-in to `reference`'s name, or the list of built-ins.
fn builtin_suggestion(reference: &str) -> String {
    let name = reference.strip_prefix(BUILTIN_PREFIX).unwrap_or(reference);
    let names = BUILTIN_MODULES.iter().map(|m| m.name);
    let best = match builtin_module(&format!("{BUILTIN_PREFIX}{name}")) {
        Some(exact) => Some(exact.name),
        None => did_you_mean(name, names.clone()).first().copied(),
    };
    match best {
        Some(best) => format!("did you mean `{BUILTIN_PREFIX}{best}`?"),
        None => format!(
            "the built-in modules are {}",
            names.collect::<Vec<_>>().join(", ")
        ),
    }
}

/// Every argument names a parameter of `descriptor` and has its type and range. Missing
/// arguments take the parameter's default.
fn check_args(
    effect: &Effect,
    used: &ModuleUse,
    descriptor: &ModuleDescriptor,
    at: &str,
    out: &mut Vec<VfxDiagnostic>,
) {
    for (name, arg) in &used.args {
        let here = format!("{at}{}", pointer(&["args", name]));
        let Some(param) = descriptor.params.get(name) else {
            let known = descriptor.params.keys().map(String::as_str);
            let suggestion = match did_you_mean(name, known.clone()).first() {
                Some(best) => format!("did you mean `{best}`?"),
                None if descriptor.params.is_empty() => "it takes no arguments".to_owned(),
                None => format!("expected one of {}", known.collect::<Vec<_>>().join(", ")),
            };
            out.push(
                VfxDiagnostic::schema(here, format!("`{}` has no parameter `{name}`", used.module))
                    .suggesting(Some(suggestion)),
            );
            continue;
        };
        let arg_of = Arg {
            module: &used.module,
            name,
            param,
            samples_textures: descriptor
                .interfaces
                .iter()
                .any(|i| i == crate::interface::TextureInterface::NAME),
        };
        arg_of.check(effect, arg, &here, out);
    }
}

/// One argument and the parameter it fills.
struct Arg<'a> {
    module: &'a str,
    name: &'a str,
    param: &'a ModuleParam,
    samples_textures: bool,
}

impl Arg<'_> {
    fn check(&self, effect: &Effect, arg: &ParamValue, at: &str, out: &mut Vec<VfxDiagnostic>) {
        let ty = self.param.ty;
        match arg {
            ParamValue::Lit(value) => self.check_literal(value, &format!("{at}/Lit"), out),
            ParamValue::Param { name, .. } => match effect.params.get(name) {
                Some(value) if value.ty() != ty => out.push(
                    VfxDiagnostic::schema(
                        format!("{at}/Param/name"),
                        format!(
                            "{} is {ty:?}, but the effect parameter `{name}` is {:?}",
                            self.what(),
                            value.ty()
                        ),
                    )
                    .suggesting(Some(format!("use a {ty:?} parameter"))),
                ),
                // Unknown parameters are reported by `validate`.
                _ => {}
            },
            ParamValue::Random { min, max } => {
                if min.ty() == max.ty() && min.ty() != ty {
                    out.push(
                        VfxDiagnostic::schema(
                            format!("{at}/Random"),
                            format!("{} is {ty:?}, but the range is {:?}", self.what(), min.ty()),
                        )
                        .suggesting(Some(format!("write both ends as `{ty:?}(..)`"))),
                    );
                    return;
                }
                if min.ty() == ty {
                    self.check_literal(min, &format!("{at}/Random/min"), out);
                }
                if max.ty() == ty {
                    self.check_literal(max, &format!("{at}/Random/max"), out);
                }
            }
            ParamValue::Curve(_) => {
                if matches!(ty, AttrType::U32 | AttrType::I32) {
                    out.push(
                        VfxDiagnostic::schema(
                            format!("{at}/Curve"),
                            format!("{} is {ty:?}; a curve gives floats", self.what()),
                        )
                        .suggesting(Some("use `Lit(..)`, `Param(..)` or `Random(..)`".into())),
                    );
                }
            }
            ParamValue::Texture(_) if ty == AttrType::U32 && self.samples_textures => {}
            ParamValue::Texture(_) => out.push(
                VfxDiagnostic::schema(
                    format!("{at}/Texture"),
                    format!(
                        "{} is {ty:?}; a texture fills only a `U32` parameter of a module using \
                         the `texture` data interface",
                        self.what()
                    ),
                )
                .suggesting(Some(
                    "use `Lit(..)`, `Param(..)`, `Curve(..)` or `Random(..)`".into(),
                )),
            ),
            // Reported by `validate` (structural).
            ParamValue::Bind(_) | ParamValue::Entity(_) => {}
        }
    }

    /// The literal has the parameter's type, is finite and lies inside its range.
    fn check_literal(&self, value: &Value, at: &str, out: &mut Vec<VfxDiagnostic>) {
        let ty = self.param.ty;
        if value.ty() != ty {
            out.push(
                VfxDiagnostic::schema(
                    at,
                    format!("{} is {ty:?}, found {:?}", self.what(), value.ty()),
                )
                .suggesting(Some(format!("write it as `{ty:?}(..)`"))),
            );
            return;
        }
        let parts = components(value);
        if parts.iter().any(|c| !c.is_finite()) {
            out.push(VfxDiagnostic::schema(
                at,
                format!("{} must be finite, found {value:?}", self.what()),
            ));
            return;
        }
        let Some(range) = self.param.range else {
            return;
        };
        let (min, max) = (f64::from(range.min), f64::from(range.max));
        if parts.iter().any(|&c| c < min || c > max) {
            out.push(
                VfxDiagnostic::schema(
                    at,
                    format!(
                        "{} is {value:?}, outside [{}, {}]",
                        self.what(),
                        range.min,
                        range.max
                    ),
                )
                .suggesting(Some(format!(
                    "use a value from {} to {} (every component)",
                    range.min, range.max
                ))),
            );
        }
    }

    fn what(&self) -> String {
        format!("argument `{}` of `{}`", self.name, self.module)
    }
}

/// A literal's components as `f64` (exact for every `f32`, `u32` and `i32`).
fn components(value: &Value) -> Vec<f64> {
    match *value {
        Value::F32(x) => vec![f64::from(x)],
        Value::Float2(v) => v.iter().copied().map(f64::from).collect(),
        Value::Float3(v) => v.iter().copied().map(f64::from).collect(),
        Value::Float4(v) => v.iter().copied().map(f64::from).collect(),
        Value::U32(x) => vec![f64::from(x)],
        Value::I32(x) => vec![f64::from(x)],
    }
}

/// Every structural problem in `effect` (empty when it is valid).
pub fn validate(effect: &Effect) -> Vec<VfxDiagnostic> {
    let mut out = Vec::new();
    for name in effect.params.keys() {
        check_name(name, &pointer(&["params", name]), &mut out);
    }
    if let Some(warmup) = effect.warmup {
        check_positive(warmup, "/warmup", "a warmup", &mut out);
    }
    for (name, emitter) in &effect.emitters {
        let at = pointer(&["emitters", name]);
        check_name(name, &at, &mut out);
        check_emitter(effect, emitter, &at, &mut out);
    }
    out
}

fn check_emitter(effect: &Effect, emitter: &Emitter, at: &str, out: &mut Vec<VfxDiagnostic>) {
    check_bounds(emitter, at, out);
    if let Some(duration) = emitter.duration {
        check_positive(duration, &format!("{at}/duration"), "a duration", out);
    }
    if let Some(delay) = emitter.delay.filter(|d| !(d.is_finite() && *d >= 0.0)) {
        out.push(VfxDiagnostic::schema(
            format!("{at}/delay"),
            format!("a delay must be finite and at least 0, found {delay}"),
        ));
    }
    if let Some(cull) = emitter.cull {
        check_positive(
            cull.distance,
            &format!("{at}/cull/distance"),
            "a cull distance",
            out,
        );
    }
    if let Some(scale) = emitter.time_scale {
        check_positive(scale, &format!("{at}/time_scale"), "a time scale", out);
    }
    for (i, rule) in emitter.spawn.iter().enumerate() {
        check_spawn(effect, rule, &format!("{at}/spawn/{i}"), out);
    }
    check_source(effect, emitter, at, out);
    for name in emitter.attributes.keys() {
        let here = format!("{at}{}", pointer(&["attributes", name]));
        check_name(name, &here, out);
        if is_reserved_attribute(name) {
            out.push(
                VfxDiagnostic::schema(&here, format!("`{name}` is a built-in attribute"))
                    .suggesting(Some(format!("remove it, or rename it (e.g. `my_{name}`)"))),
            );
        }
    }
    for (stack, modules) in [
        ("spawn_stack", &emitter.spawn_stack),
        ("update_stack", &emitter.update_stack),
    ] {
        for (i, module) in modules.iter().enumerate() {
            check_module(effect, module, &format!("{at}/{stack}/{i}"), out);
        }
    }
    for (i, renderer) in emitter.renderers.iter().enumerate() {
        check_renderer(emitter, renderer, &format!("{at}/renderers/{i}"), out);
    }
}

/// A renderer's attributes name a built-in or declared attribute of the type it reads, its
/// distances are positive and its axis a direction.
fn check_renderer(
    emitter: &Emitter,
    renderer: &RendererDesc,
    at: &str,
    out: &mut Vec<VfxDiagnostic>,
) {
    match renderer {
        RendererDesc::Sprite {
            facing,
            size_attr,
            color_attr,
            soft_fade,
            blend,
            cast_shadows,
            pivot,
            param_attr,
            ..
        } => {
            let at = format!("{at}/Sprite");
            if !pivot.iter().all(|c| c.is_finite()) {
                out.push(VfxDiagnostic::schema(
                    format!("{at}/pivot"),
                    format!("a sprite pivot must be finite, found {pivot:?}"),
                ));
            }
            if param_attr != crate::format::PARAM_ATTR
                || emitter.attributes.contains_key(param_attr)
            {
                let here = format!("{at}/param_attr");
                check_drawn_attribute(emitter, param_attr, &[AttrType::Float4], &here, out);
            }
            if *cast_shadows && *blend == Blend::Additive {
                out.push(VfxDiagnostic::schema(
                    format!("{at}/cast_shadows"),
                    "an additive sprite adds light and absorbs none, so it can't cast shadows",
                ));
            }
            let size = format!("{at}/size_attr");
            check_drawn_attribute(emitter, size_attr, &[AttrType::Float2], &size, out);
            let color = format!("{at}/color_attr");
            check_drawn_attribute(emitter, color_attr, &[AttrType::Float4], &color, out);
            if let Some(fade) = soft_fade {
                let here = format!("{at}/soft_fade");
                check_positive(*fade, &here, "a soft fade distance", out);
            }
            match facing {
                Facing::Axis(axis) => check_axis(axis, &format!("{at}/facing/Axis"), out),
                Facing::Custom { up, normal } => {
                    check_axis(up, &format!("{at}/facing/Custom/up"), out);
                    check_axis(normal, &format!("{at}/facing/Custom/normal"), out);
                }
                Facing::Camera | Facing::Velocity => {}
            }
        }
        RendererDesc::Ribbon {
            width_attr,
            color_attr,
            uv,
            facing,
            max_gap,
            ..
        } => {
            let at = format!("{at}/Ribbon");
            let width = format!("{at}/width_attr");
            let types = [AttrType::F32, AttrType::Float2];
            check_drawn_attribute(emitter, width_attr, &types, &width, out);
            let color = format!("{at}/color_attr");
            check_drawn_attribute(emitter, color_attr, &[AttrType::Float4], &color, out);
            if let RibbonUv::Tile(metres) = uv {
                check_positive(*metres, &format!("{at}/uv/Tile"), "a tile length", out);
            }
            if let RibbonFacing::Axis(axis) = facing {
                check_axis(axis, &format!("{at}/facing/Axis"), out);
            }
            check_positive(*max_gap, &format!("{at}/max_gap"), "a ribbon's gap", out);
        }
        RendererDesc::Mesh {
            rotation,
            scale,
            spin_axis,
            soft_fade,
            ..
        } => {
            let at = format!("{at}/Mesh");
            if let Some(fade) = soft_fade {
                check_positive(
                    *fade,
                    &format!("{at}/soft_fade"),
                    "a soft fade distance",
                    out,
                );
            }
            let length = rotation.iter().map(|c| c * c).sum::<f32>().sqrt();
            if !rotation.iter().all(|c| c.is_finite()) || (length - 1.0).abs() > 1e-3 {
                out.push(VfxDiagnostic::schema(
                    format!("{at}/rotation"),
                    format!("a mesh rotation must be a unit quaternion, found {rotation:?}"),
                ));
            }
            if !scale.iter().all(|c| c.is_finite()) {
                out.push(VfxDiagnostic::schema(
                    format!("{at}/scale"),
                    format!("a mesh scale must be finite, found {scale:?}"),
                ));
            }
            check_axis(spin_axis, &format!("{at}/spin_axis"), out);
        }
    }
}

/// A facing axis must be a finite, non-zero direction.
fn check_axis(axis: &[f32; 3], at: &str, out: &mut Vec<VfxDiagnostic>) {
    let finite = axis.iter().all(|c| c.is_finite());
    if !finite || axis.iter().all(|c| *c == 0.0) {
        out.push(VfxDiagnostic::schema(
            at,
            format!("a facing axis must be a finite, non-zero direction, found {axis:?}"),
        ));
    }
}

/// `name` must be a built-in or declared attribute of one of the types `types`.
fn check_drawn_attribute(
    emitter: &Emitter,
    name: &str,
    types: &[AttrType],
    at: &str,
    out: &mut Vec<VfxDiagnostic>,
) {
    let found = Builtin::from_name(name)
        .map(Builtin::ty)
        .or_else(|| emitter.attributes.get(name).copied());
    match found {
        Some(t) if types.contains(&t) => {}
        Some(t) => {
            let wanted: Vec<String> = types.iter().map(|t| format!("{t:?}")).collect();
            out.push(VfxDiagnostic::schema(
                at,
                format!(
                    "the renderer reads `{name}` as {}, but it is {t:?}",
                    wanted.join(" or ")
                ),
            ));
        }
        None => {
            let known: Vec<&str> = Builtin::ALL
                .iter()
                .map(|b| b.name())
                .chain(emitter.attributes.keys().map(String::as_str))
                .collect();
            out.push(
                VfxDiagnostic::schema(at, format!("`{name}` is not an attribute of this emitter"))
                    .suggesting(
                        did_you_mean(name, known.iter().copied())
                            .first()
                            .map(|n| format!("did you mean `{n}`?")),
                    ),
            );
        }
    }
}

fn check_bounds(emitter: &Emitter, at: &str, out: &mut Vec<VfxDiagnostic>) {
    let (min, max) = (emitter.bounds.min, emitter.bounds.max);
    let empty = min
        .iter()
        .zip(&max)
        .any(|(lo, hi)| lo.partial_cmp(hi) != Some(std::cmp::Ordering::Less));
    if empty {
        out.push(
            VfxDiagnostic::schema(
                format!("{at}/bounds"),
                format!("bounds are empty: min {min:?} must be below max {max:?} on every axis"),
            )
            .suggesting(Some("make every `max` component larger than `min`".into())),
        );
    }
}

fn check_positive(value: f32, at: &str, what: &str, out: &mut Vec<VfxDiagnostic>) {
    if !(value.is_finite() && value > 0.0) {
        out.push(VfxDiagnostic::schema(
            at,
            format!("{what} must be finite and above 0, found {value}"),
        ));
    }
}

fn check_spawn(effect: &Effect, rule: &SpawnRule, at: &str, out: &mut Vec<VfxDiagnostic>) {
    match rule {
        SpawnRule::Rate { per_second } => {
            check_rate(effect, per_second, &format!("{at}/Rate/per_second"), out);
        }
        SpawnRule::PerDistance { per_metre } => {
            check_rate(
                effect,
                per_metre,
                &format!("{at}/PerDistance/per_metre"),
                out,
            );
        }
        SpawnRule::FromParticles { count, .. } => {
            if !(1..=64).contains(count) {
                out.push(VfxDiagnostic::schema(
                    format!("{at}/FromParticles/count"),
                    format!("particles per source particle must be 1..=64, found {count}"),
                ));
            }
        }
        SpawnRule::Burst {
            at: time,
            every,
            count,
            most,
        } => {
            if let Some(most) = most.filter(|m| m < count) {
                out.push(VfxDiagnostic::schema(
                    format!("{at}/Burst/most"),
                    format!("a burst's most ({most}) must be at least its count ({count})"),
                ));
            }
            if !(time.is_finite() && *time >= 0.0) {
                out.push(VfxDiagnostic::schema(
                    format!("{at}/Burst/at"),
                    format!("a burst time must be finite and at least 0, found {time}"),
                ));
            }
            if let Some(every) = every {
                check_positive(*every, &format!("{at}/Burst/every"), "a burst period", out);
            }
        }
    }
}

/// An emitter spawning from another's particles (`SpawnRule::FromParticles`) has that one rule,
/// and its source is another emitter of the effect, in the same space, with no source itself.
fn check_source(effect: &Effect, emitter: &Emitter, at: &str, out: &mut Vec<VfxDiagnostic>) {
    let sourced: Vec<usize> = emitter
        .spawn
        .iter()
        .enumerate()
        .filter(|(_, s)| matches!(s, SpawnRule::FromParticles { .. }))
        .map(|(i, _)| i)
        .collect();
    let Some(&first) = sourced.first() else {
        return;
    };
    let here = format!("{at}/spawn/{first}/FromParticles/emitter");
    if emitter.spawn.len() > 1 {
        out.push(
            VfxDiagnostic::schema(
                format!("{at}/spawn"),
                "an emitter spawning from another emitter's particles has no other spawn rule",
            )
            .suggesting(Some("move the other rules to a separate emitter".into())),
        );
    }
    let name = emitter.source().unwrap_or_default();
    let Some(source) = effect.emitters.get(name) else {
        out.push(VfxDiagnostic::schema(
            here,
            format!("the effect has no emitter `{name}` to spawn from"),
        ));
        return;
    };
    if std::ptr::eq(source, emitter) {
        out.push(VfxDiagnostic::schema(
            here,
            "an emitter can't spawn from itself",
        ));
    } else if source.source().is_some() {
        out.push(VfxDiagnostic::schema(
            here,
            format!(
                "`{name}` spawns from another emitter's particles itself; chains aren't supported"
            ),
        ));
    } else if source.sim_space != emitter.sim_space {
        out.push(VfxDiagnostic::schema(
            here,
            format!("`{name}` simulates in another space; a source must share the emitter's space"),
        ));
    }
}

/// A rate is a literal, a parameter or a random range of `F32`, finite and at least 0.
fn check_rate(effect: &Effect, rate: &ParamValue, at: &str, out: &mut Vec<VfxDiagnostic>) {
    match rate {
        ParamValue::Lit(value) => check_rate_value(value, &format!("{at}/Lit"), out),
        ParamValue::Random { min, max } => {
            check_rate_value(min, &format!("{at}/Random/min"), out);
            check_rate_value(max, &format!("{at}/Random/max"), out);
        }
        ParamValue::Param { .. } => check_param(effect, rate, at, out),
        ParamValue::Curve(_) | ParamValue::Texture(_) => out.push(
            VfxDiagnostic::schema(at, "a rate cannot come from a curve or a texture").suggesting(
                Some("use `Lit(F32(..))`, `Param(name: ..)` or `Random(..)`".into()),
            ),
        ),
        ParamValue::Bind(_) | ParamValue::Entity(_) => out.push(binding_outside_component(at)),
    }
}

fn check_rate_value(value: &Value, at: &str, out: &mut Vec<VfxDiagnostic>) {
    match value {
        Value::F32(n) if n.is_finite() && *n >= 0.0 => {}
        Value::F32(n) => out.push(VfxDiagnostic::schema(
            at,
            format!("a rate must be finite and at least 0, found {n}"),
        )),
        other => out.push(
            VfxDiagnostic::schema(at, format!("a rate is an F32, found {:?}", other.ty()))
                .suggesting(Some("write the rate as `F32(..)`".into())),
        ),
    }
}

fn check_module(effect: &Effect, module: &ModuleUse, at: &str, out: &mut Vec<VfxDiagnostic>) {
    for (name, arg) in &module.args {
        let here = format!("{at}{}", pointer(&["args", name]));
        check_name(name, &here, out);
        check_param(effect, arg, &here, out);
        check_curve_and_binding(arg, &here, out);
        if let ParamValue::Random { min, max } = arg
            && min.ty() != max.ty()
        {
            out.push(VfxDiagnostic::schema(
                format!("{here}/Random"),
                format!("`min` is {:?} but `max` is {:?}", min.ty(), max.ty()),
            ));
        }
    }
}

/// Curve text parses; bindings appear only in `VfxEffect.params`.
fn check_curve_and_binding(value: &ParamValue, at: &str, out: &mut Vec<VfxDiagnostic>) {
    match value {
        ParamValue::Curve(text) if !text.starts_with(ASSET_PREFIX) => {
            if let Err(e) = crate::interface::parse_curve(text) {
                out.push(
                    VfxDiagnostic::schema(format!("{at}/Curve"), e.to_string()).suggesting(Some(
                        "write keys as `time: value`, e.g. `\"0.0: 1.0, 1.0: (0.0)\"`, or name \
                         a curve asset `asset:<id>`"
                            .into(),
                    )),
                );
            }
        }
        ParamValue::Bind(_) | ParamValue::Entity(_) => out.push(binding_outside_component(at)),
        _ => {}
    }
}

/// `Bind(..)` or `Entity(..)` where only `VfxEffect.params` may hold one.
fn binding_outside_component(at: &str) -> VfxDiagnostic {
    VfxDiagnostic::schema(
        at,
        "`Bind(..)` and `Entity(..)` set an effect parameter from its entity, so only \
         `VfxEffect.params` may hold them",
    )
    .suggesting(Some(
        "declare an effect parameter, pass it with `Param(..)`, and bind it on the entity".into(),
    ))
}

/// A `Param` names an effect parameter.
fn check_param(effect: &Effect, value: &ParamValue, at: &str, out: &mut Vec<VfxDiagnostic>) {
    let ParamValue::Param { name, .. } = value else {
        return;
    };
    if effect.params.contains_key(name) {
        return;
    }
    let close = did_you_mean(name, effect.params.keys().map(String::as_str));
    let suggestion = match close.first() {
        Some(best) => Some(format!("did you mean `{best}`?")),
        None => Some(format!("declare `{name}` under `params`")),
    };
    out.push(
        VfxDiagnostic::schema(
            format!("{at}/Param/name"),
            format!("no effect parameter is named `{name}`"),
        )
        .suggesting(suggestion),
    );
}

/// Names follow ADR-0068: `[A-Za-z0-9_-]+`.
pub(crate) fn check_name(name: &str, at: &str, out: &mut Vec<VfxDiagnostic>) {
    let ok = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if !ok {
        let fixed: String = name
            .chars()
            .map(|c| match c.is_ascii_alphanumeric() || c == '-' {
                true => c,
                false => '_',
            })
            .collect();
        out.push(
            VfxDiagnostic::schema(at, format!("`{name}` is not a valid name ([A-Za-z0-9_-]+)"))
                .suggesting((!fixed.is_empty()).then(|| format!("rename it `{fixed}`"))),
        );
    }
}

pub(crate) fn from_reflect(e: &ReflectError) -> VfxDiagnostic {
    VfxDiagnostic::schema(e.path(), e.problem()).suggesting(e.fix())
}

pub(crate) fn from_scene(e: &SceneError) -> VfxDiagnostic {
    match e {
        SceneError::InvalidValue {
            pointer,
            expected,
            found,
            ..
        } => VfxDiagnostic::schema(pointer, format!("expected {expected}, found {found} ({e})")),
        other => VfxDiagnostic::schema("", other.to_string()),
    }
}

/// An RFC 6901 pointer from tokens.
pub(crate) fn pointer(tokens: &[&str]) -> String {
    tokens
        .iter()
        .map(|t| format!("/{}", t.replace('~', "~0").replace('/', "~1")))
        .collect()
}

/// The 1-based line a diagnostic points at: a syntax error's own line, else its JSON Pointer
/// followed through the text's keys.
pub(crate) fn line_of(text: &str, d: &VfxDiagnostic) -> usize {
    let syntax = d
        .message
        .strip_prefix("line ")
        .and_then(|rest| rest.split(',').next())
        .and_then(|n| n.parse().ok());
    syntax.unwrap_or_else(|| pointer_line(text, &d.path))
}

/// Finds each token of `pointer` in turn, each after the one before: a key as `"key"` or
/// `key:`, an index as that element of the next list. The 1-based line of the last one found.
fn pointer_line(text: &str, pointer: &str) -> usize {
    let at = pointer_offset(text, pointer);
    text[..at].matches('\n').count() + 1
}

/// The byte offset [`pointer_line`] finds (on its line, where the token starts).
fn pointer_offset(text: &str, pointer: &str) -> usize {
    let mut at = 0;
    for token in pointer.split('/').skip(1) {
        let token = token.replace("~1", "/").replace("~0", "~");
        let next = match token.parse::<usize>() {
            Ok(i) => list_element(text, at, i),
            Err(_) => key_at(text, at, &token),
        };
        match next {
            Some(found) => at = found,
            None => break,
        }
    }
    at
}

/// Where key `key` next appears at or after `from`, quoted or as a field name.
fn key_at(text: &str, from: usize, key: &str) -> Option<usize> {
    let quoted = text[from..].find(&format!("\"{key}\"")).map(|o| from + o);
    let field = text[from..]
        .match_indices(&format!("{key}:"))
        .map(|(o, _)| from + o)
        .find(|&o| {
            text[..o]
                .chars()
                .next_back()
                .is_none_or(|c| !(c.is_alphanumeric() || c == '_'))
        });
    match (quoted, field) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// Where element `index` of the next list (`[...]`) at or after `from` starts.
fn list_element(text: &str, from: usize, index: usize) -> Option<usize> {
    let open = from + text[from..].find('[')?;
    let mut depth = 0usize;
    let mut element = 0usize;
    let mut starting = true;
    let mut in_string = false;
    let mut escaped = false;
    for (o, c) in text[open..].char_indices() {
        let here = open + o;
        if in_string {
            match (escaped, c) {
                (true, _) => escaped = false,
                (false, '\\') => escaped = true,
                (false, '"') => in_string = false,
                _ => {}
            }
            continue;
        }
        if depth == 1 && starting && !c.is_whitespace() && c != ']' {
            if element == index {
                return Some(here);
            }
            starting = false;
        }
        match c {
            '"' => in_string = true,
            '[' | '(' | '{' => depth += 1,
            ']' | ')' | '}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return None;
                }
            }
            ',' if depth == 1 => {
                element += 1;
                starting = true;
            }
            _ => {}
        }
    }
    None
}

/// Sets `d`'s location: a compile diagnostic's own site, else the line of `file` (whose text is
/// `text`) its syntax error or JSON Pointer names, at that line's first non-blank column.
pub fn locate(file: &str, text: &str, d: &mut VfxDiagnostic) {
    if let Some(site) = &d.compile {
        d.location = Some(SourceLocation {
            file: site.file.clone(),
            line: site.line,
            col: site.col,
        });
        return;
    }
    let line = line_of(text, d);
    let offset = pointer_offset(text, &d.path);
    let on_line = text[..offset].matches('\n').count() + 1 == line;
    let col = match on_line {
        true => offset - text[..offset].rfind('\n').map_or(0, |n| n + 1) + 1,
        false => text
            .lines()
            .nth(line.saturating_sub(1))
            .map_or(1, |l| l.len() - l.trim_start().len() + 1),
    };
    d.location = Some(SourceLocation {
        file: file.to_owned(),
        line: u32::try_from(line).unwrap_or(u32::MAX),
        col: u32::try_from(col).unwrap_or(u32::MAX),
    });
}
