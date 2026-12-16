//! Template code generation: one emitter to one Spawn and one Update kernel (ADR-0240 item 5).
//!
//! [`assemble`] fills a fixed, versioned template ([`TEMPLATE_VERSION`]) by plain string
//! substitution: a header, the [`prelude`] (`SparxCtx`, `sparx_random`), the layout's
//! declarations, the data interfaces' Slang APIs, each module's generated structs and its source
//! in stack order, and the glue that loads the attributes, calls each module and stores its
//! writes. There is no AST or IR; Slang optimizes. Every module body follows
//! `#line 1 "<module file>"` and every stretch of glue `#line <n> "<effect path>#<emitter>"`,
//! where `n` is the line in the generated file, so compiler diagnostics name the file to edit.
//! [`compile_kernels`] writes the sources into the DDC and compiles them through a
//! [`KernelCompiler`] (the engine's adapter over its cached shader compiler).
//!
//! ```
//! use concordia_sparx::codegen::{EmitterSource, KernelInputs, assemble, layout_for};
//! let effect = concordia_sparx::read_effect(
//!     r#"Effect(version: 1, emitters: { "puff": (capacity: 8, bounds: (min: (0.0, 0.0, 0.0), max: (1.0, 1.0, 1.0)),
//!        update_stack: [(module: "builtin:vfx-module/gravity")]) })"#,
//! ).expect("valid");
//! let inputs = KernelInputs::builtins();
//! let source = EmitterSource { effect_path: "assets/vfx/puff.vfx.ron", effect: &effect, emitter: "puff" };
//! let layout = layout_for(&source, &inputs).expect("a layout");
//! let kernels = assemble(&source, &layout, &inputs).expect("generated");
//! assert!(kernels.update.source.contains("gravity(r, w, p, ctx);"));
//! ```

mod compile;
mod template;

use std::collections::{BTreeMap, BTreeSet};

pub use compile::{
    CheckOnly, CompiledKernels, KernelCompiler, KernelError, KernelRequest, KernelStore,
    KernelTarget, compile_kernels,
};
pub use template::{
    ARGUMENT_STREAM, PARAM_WORDS, TEMPLATE_VERSION, interface_declarations, module_structs,
    param_stride, param_words, prelude,
};

use crate::contract::TICK_FLAGS;
use crate::format::{Effect, Emitter, RendererDesc};
use crate::layout::{AttributeLayout, AttributeUse, Builtin};
use crate::module::{BUILTIN_MODULES, BuiltinModule, ModuleDescriptor, Stage, read_module};
use crate::module_import::ProjectModule;
use crate::validate::{CompileSite, VfxDiagnostic, pointer};

/// One module's code: its function name, the file its source is reported at, descriptor and source.
#[derive(Debug, Clone, PartialEq)]
pub struct ModuleCode {
    /// The function's name (also the prefix of its generated structs, in PascalCase).
    pub name: String,
    /// The path diagnostics name (`#line 1 "<file>"`): the file an author edits.
    pub file: String,
    /// Its descriptor.
    pub descriptor: ModuleDescriptor,
    /// Its Slang source (one function with the generated signature).
    pub source: String,
}

impl ModuleCode {
    /// A built-in module, reported at `crates/concordia-sparx/modules/<name>.slang`.
    pub fn builtin(module: &BuiltinModule) -> Result<Self, Vec<VfxDiagnostic>> {
        Ok(Self {
            name: module.name.to_owned(),
            file: format!("crates/concordia-sparx/{}", module.source_path()),
            descriptor: read_module(module.descriptor)?,
            source: module.source.to_owned(),
        })
    }

    /// An imported project module, reported at `file` (its project-relative `.slang` path).
    pub fn project(module: &ProjectModule, file: impl Into<String>) -> Self {
        Self {
            name: module.name.clone(),
            file: file.into(),
            descriptor: module.descriptor.clone(),
            source: module.source.clone(),
        }
    }
}

/// A data interface's Slang API, as the codegen includes it (from a `DataInterface`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterfaceCode {
    /// The version, part of the kernel key.
    pub version: u32,
    /// The declarations modules call.
    pub slang: String,
}

/// Everything the kernels are built from besides the emitter: modules by reference, data
/// interfaces by name and preprocessor defines.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct KernelInputs {
    /// Module code by reference (`builtin:vfx-module/<name>`, `asset:<id>`).
    pub modules: BTreeMap<String, ModuleCode>,
    /// Data interface APIs by name (`InterfaceRegistry::kernel_inputs`).
    pub interfaces: BTreeMap<String, InterfaceCode>,
    /// Preprocessor defines for every kernel compile (part of the key).
    pub defines: BTreeMap<String, String>,
}

impl KernelInputs {
    /// Every built-in module and data interface, no defines.
    pub fn builtins() -> Self {
        let modules = BUILTIN_MODULES
            .iter()
            .filter_map(|m| {
                ModuleCode::builtin(m)
                    .ok()
                    .map(|code| (m.reference(), code))
            })
            .collect();
        Self {
            modules,
            interfaces: crate::interface::InterfaceRegistry::builtins().kernel_inputs(),
            ..Self::default()
        }
    }

    /// Adds (or replaces) a data interface's API under its name.
    pub fn with_data_interface(self, interface: &dyn crate::interface::DataInterface) -> Self {
        let name = interface.name().to_owned();
        self.with_interface(name, crate::interface::interface_code(interface))
    }

    /// Adds (or replaces) the module `reference` names.
    pub fn with_module(mut self, reference: impl Into<String>, code: ModuleCode) -> Self {
        self.modules.insert(reference.into(), code);
        self
    }

    /// Adds (or replaces) the data interface `name`.
    pub fn with_interface(mut self, name: impl Into<String>, code: InterfaceCode) -> Self {
        self.interfaces.insert(name.into(), code);
        self
    }
}

/// The emitter to generate: its effect, the effect's path (for diagnostics) and its name.
#[derive(Debug, Clone, Copy)]
pub struct EmitterSource<'a> {
    /// The effect's project-relative path (`assets/vfx/<name>.vfx.ron`).
    pub effect_path: &'a str,
    /// The effect.
    pub effect: &'a Effect,
    /// The emitter's name in `effect.emitters`.
    pub emitter: &'a str,
}

impl EmitterSource<'_> {
    /// The file generated glue is reported at: `<effect path>#<emitter>`.
    pub fn glue_file(&self) -> String {
        format!("{}#{}", self.effect_path, self.emitter)
    }

    fn at(&self) -> String {
        pointer(&["emitters", self.emitter])
    }

    fn find(&self) -> Result<&Emitter, Vec<VfxDiagnostic>> {
        self.effect.emitters.get(self.emitter).ok_or_else(|| {
            vec![self.error(
                None,
                Stage::Spawn,
                "",
                format!("the effect has no emitter `{}`", self.emitter),
            )]
        })
    }

    /// A `Compile` diagnostic at `path` (relative to the emitter).
    fn error(
        &self,
        module: Option<&str>,
        stage: Stage,
        path: &str,
        message: String,
    ) -> VfxDiagnostic {
        let mut d = VfxDiagnostic::compile(format!("{}{path}", self.at()), message);
        d.compile = Some(CompileSite {
            module: module.map(str::to_owned),
            emitter: self.emitter.to_owned(),
            stage,
            file: self.glue_file(),
            line: 0,
            col: 0,
        });
        d
    }
}

/// One module in a generated kernel: its reference, reported file and stack position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KernelModule {
    /// The module reference.
    pub reference: String,
    /// The file its body is reported at.
    pub file: String,
    /// Its position in the stage's stack.
    pub index: usize,
}

/// One stage's generated kernel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedKernel {
    /// The stage.
    pub stage: Stage,
    /// The compute entry point (`sparx_spawn`, `sparx_update`).
    pub entry: &'static str,
    /// BLAKE3 (hex) of the template version, stage, source (glue file name aside), interface
    /// versions and defines: kernels with equal keys are interchangeable.
    pub key: String,
    /// The Slang source.
    pub source: String,
    /// The stack's modules, in order.
    pub modules: Vec<KernelModule>,
    /// The data interfaces it includes, in slot order (name order): the records its dispatch's
    /// interface buffer holds per instance (`interface::pack_table`).
    pub interfaces: Vec<String>,
}

/// An emitter's two kernels.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedKernels {
    /// BLAKE3 (hex) of both kernels' keys: emitters with identical stacks and layouts share it.
    pub key: String,
    /// The effect's path.
    pub effect_path: String,
    /// The emitter's name.
    pub emitter: String,
    /// Preprocessor defines for the compile.
    pub defines: BTreeMap<String, String>,
    /// The Spawn kernel.
    pub spawn: GeneratedKernel,
    /// The Update kernel.
    pub update: GeneratedKernel,
}

impl GeneratedKernels {
    /// The kernel of `stage`.
    pub fn kernel(&self, stage: Stage) -> &GeneratedKernel {
        match stage {
            Stage::Spawn => &self.spawn,
            Stage::Update => &self.update,
        }
    }

    /// The file generated glue is reported at: `<effect path>#<emitter>`.
    pub fn glue_file(&self) -> String {
        format!("{}#{}", self.effect_path, self.emitter)
    }
}

/// What the simulation itself touches in the Update kernel: it ages particles before the stack
/// and moves them by their velocity after it.
fn simulation_use() -> AttributeUse {
    let names = [Builtin::Age, Builtin::Position, Builtin::Velocity].map(|b| b.name().to_owned());
    AttributeUse {
        reads: names.iter().cloned().collect(),
        writes: names.into_iter().collect(),
        defaults: BTreeSet::new(),
    }
}

/// What a ribbon needs the simulation to write (11.9): `ribbon_id` (0 unless a module assigns
/// one) and `spawn_index` (the Spawn glue sets it to the particle's `Id`, its instance's spawn
/// order).
fn ribbon_use() -> AttributeUse {
    AttributeUse {
        reads: BTreeSet::new(),
        writes: [Builtin::RibbonId, Builtin::SpawnIndex]
            .map(|b| b.name().to_owned())
            .into(),
        defaults: BTreeSet::new(),
    }
}

/// The layout's inputs for an emitter: one use per stack module (its descriptor's reads and
/// writes, without the kernel-local `alive` flag) and the simulation's own.
pub fn attribute_uses(
    source: &EmitterSource,
    inputs: &KernelInputs,
) -> Result<Vec<AttributeUse>, Vec<VfxDiagnostic>> {
    let emitter = source.find()?;
    let mut uses = vec![simulation_use()];
    if emitter
        .renderers
        .iter()
        .any(|r| matches!(r, RendererDesc::Ribbon { .. }))
    {
        uses.push(ribbon_use());
    }
    let mut errors = Vec::new();
    for stage in [Stage::Spawn, Stage::Update] {
        for (i, module) in stack(emitter, stage).iter().enumerate() {
            if let Some(code) = resolve(source, inputs, stage, i, &module.module, &mut errors) {
                uses.push(descriptor_use(&code.descriptor));
            }
        }
    }
    match errors.is_empty() {
        true => Ok(uses),
        false => Err(errors),
    }
}

/// A descriptor's reads and writes as an [`AttributeUse`], without the tick flags ([`TICK_FLAGS`]).
pub fn descriptor_use(descriptor: &ModuleDescriptor) -> AttributeUse {
    let names = |m: &BTreeMap<String, _>| {
        m.keys()
            .filter(|n| !TICK_FLAGS.contains(&n.as_str()))
            .cloned()
            .collect::<BTreeSet<_>>()
    };
    AttributeUse {
        reads: names(&descriptor.reads),
        writes: names(&descriptor.writes),
        defaults: descriptor.zeroed.iter().cloned().collect(),
    }
}

/// The emitter's attribute layout from its modules' descriptors ([`attribute_uses`]); errors are
/// pathed from the effect root.
pub fn layout_for(
    source: &EmitterSource,
    inputs: &KernelInputs,
) -> Result<AttributeLayout, Vec<VfxDiagnostic>> {
    let emitter = source.find()?;
    let uses = attribute_uses(source, inputs)?;
    AttributeLayout::new(emitter.capacity, &emitter.attributes, &uses).map_err(|errors| {
        errors
            .into_iter()
            .map(|mut d| {
                d.path = format!("{}{}", source.at(), d.path);
                d
            })
            .collect()
    })
}

/// Generates the emitter's Spawn and Update kernels: deterministic, byte for byte.
///
/// Every problem is returned (`Compile` diagnostics): an emitter or module that doesn't resolve,
/// an attribute missing from `layout` or of another type, an argument the template can't fill
/// (a `Bind`, an `Entity`, a curve for an integer), a data interface with no Slang API, a
/// module name that isn't a Slang identifier, two modules with one function name.
pub fn assemble(
    source: &EmitterSource,
    layout: &AttributeLayout,
    inputs: &KernelInputs,
) -> Result<GeneratedKernels, Vec<VfxDiagnostic>> {
    let emitter = source.find()?;
    let spawn = template::kernel(source, emitter, layout, inputs, Stage::Spawn);
    let update = template::kernel(source, emitter, layout, inputs, Stage::Update);
    let (spawn, update) = match (spawn, update) {
        (Ok(s), Ok(u)) => (s, u),
        (s, u) => {
            let mut errors: Vec<_> = [s.err(), u.err()].into_iter().flatten().flatten().collect();
            errors.sort_by(|a, b| a.path.cmp(&b.path));
            errors.dedup();
            return Err(errors);
        }
    };
    let key = blake3::hash(format!("{}\0{}", spawn.key, update.key).as_bytes())
        .to_hex()
        .to_string();
    Ok(GeneratedKernels {
        key,
        effect_path: source.effect_path.to_owned(),
        emitter: source.emitter.to_owned(),
        defines: inputs.defines.clone(),
        spawn,
        update,
    })
}

fn stack(emitter: &Emitter, stage: Stage) -> &[crate::format::ModuleUse] {
    match stage {
        Stage::Spawn => &emitter.spawn_stack,
        Stage::Update => &emitter.update_stack,
    }
}

fn resolve<'a>(
    source: &EmitterSource,
    inputs: &'a KernelInputs,
    stage: Stage,
    index: usize,
    reference: &str,
    errors: &mut Vec<VfxDiagnostic>,
) -> Option<&'a ModuleCode> {
    let code = inputs.modules.get(reference);
    if code.is_none() {
        errors.push(source.error(
            Some(reference),
            stage,
            &format!("/{}/{index}/module", stage.stack()),
            format!("no code for module `{reference}`"),
        ));
    }
    code
}
