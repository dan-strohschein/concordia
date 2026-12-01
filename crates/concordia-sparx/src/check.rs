//! An effect's text checked all the way down (M11 11.11): its schema and module checks against
//! the engine's data interfaces, each sound emitter's layout and generated kernels, and, with a
//! compiler, the compiled kernels. `vfx.validate` and kernel hot reload both run it.

use std::collections::BTreeMap;

use crate::codegen::{
    CompiledKernels, EmitterSource, GeneratedKernels, KernelCompiler, KernelInputs, KernelStore,
    KernelTarget, ModuleCode, assemble, compile_kernels, layout_for,
};
use crate::format::Effect;
use crate::layout::AttributeLayout;
use crate::module::ModuleDescriptor;
use crate::module_import::ProjectModule;
use crate::validate::{InterfaceEnv, VfxDiagnostic, locate, read_effect_shape, validate_for};

/// Where `asset:` modules come from: the module and the project-relative file its source is
/// reported at, `None` when nothing is imported under the reference, or why it can't be read.
pub trait ProjectModules {
    /// The module `reference` names.
    fn project_module(&self, reference: &str) -> Result<Option<(ProjectModule, String)>, String>;
}

/// Resolves no `asset:` module.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoProjectModules;

impl ProjectModules for NoProjectModules {
    fn project_module(&self, _: &str) -> Result<Option<(ProjectModule, String)>, String> {
        Ok(None)
    }
}

/// How kernels are compiled: the compiler, its target and where sources are stored.
pub struct Compile<'a, M> {
    /// The compiler (the engine's adapter over its cached shader compiler).
    pub compiler: &'a dyn KernelCompiler<Module = M>,
    /// The target.
    pub target: KernelTarget,
    /// Where generated sources are written.
    pub store: &'a KernelStore,
}

/// One emitter as checked.
#[derive(Debug, Clone, PartialEq)]
pub struct EmitterCheck<M> {
    /// Its name.
    pub name: String,
    /// Its capacity.
    pub capacity: u32,
    /// Its attribute layout, when the emitter has no problems.
    pub layout: Option<AttributeLayout>,
    /// Its generated kernels, when the emitter has no problems.
    pub kernels: Option<GeneratedKernels>,
    /// Its compiled kernels, when a compiler ran and they compiled.
    pub compiled: Option<CompiledKernels<M>>,
}

/// An effect as checked.
#[derive(Debug, Clone, PartialEq)]
pub struct EffectCheck<M> {
    /// The effect, when it reads structurally.
    pub effect: Option<Effect>,
    /// Every problem, located in the files.
    pub diagnostics: Vec<VfxDiagnostic>,
    /// Every emitter, by name.
    pub emitters: Vec<EmitterCheck<M>>,
    /// Whether kernels were compiled (a compiler was given).
    pub compiled: bool,
}

impl<M> EffectCheck<M> {
    /// No problems.
    pub fn ok(&self) -> bool {
        self.diagnostics.is_empty()
    }
}

/// Checks the effect at project-relative `path` whose text is `text`: every diagnostic is
/// collected and located ([`locate`]). An emitter with a schema or contract problem is reported
/// without a layout or kernels (its codegen would repeat them); the others are generated and,
/// with `compile`, compiled.
pub fn check_effect<M>(
    path: &str,
    text: &str,
    modules: &dyn ProjectModules,
    interfaces: &InterfaceEnv,
    compile: Option<&Compile<'_, M>>,
) -> EffectCheck<M> {
    let mut out = EffectCheck {
        effect: None,
        diagnostics: Vec::new(),
        emitters: Vec::new(),
        compiled: compile.is_some(),
    };
    let effect = match read_effect_shape(text) {
        Ok(effect) => effect,
        Err(found) => {
            out.diagnostics = found;
            return located(out, path, text);
        }
    };
    let resolver = |r: &str| -> Result<Option<ModuleDescriptor>, String> {
        modules
            .project_module(r)
            .map(|m| m.map(|(m, _)| m.descriptor))
    };
    out.diagnostics = validate_for(&effect, &resolver, interfaces);
    let inputs = kernel_inputs(&effect, modules);
    for (name, emitter) in &effect.emitters {
        let mut check = EmitterCheck {
            name: name.clone(),
            capacity: emitter.capacity,
            layout: None,
            kernels: None,
            compiled: None,
        };
        let at = crate::validate::pointer(&["emitters", name]);
        let sound = !out
            .diagnostics
            .iter()
            .any(|d| d.path == at || d.path.starts_with(&format!("{at}/")));
        if sound {
            emitter_kernels(
                path,
                &effect,
                &inputs,
                compile,
                &mut check,
                &mut out.diagnostics,
            );
        }
        out.emitters.push(check);
    }
    out.effect = Some(effect);
    located(out, path, text)
}

/// Generates (and compiles) one sound emitter's kernels into `check`.
fn emitter_kernels<M>(
    path: &str,
    effect: &Effect,
    inputs: &KernelInputs,
    compile: Option<&Compile<'_, M>>,
    check: &mut EmitterCheck<M>,
    diagnostics: &mut Vec<VfxDiagnostic>,
) {
    let source = EmitterSource {
        effect_path: path,
        effect,
        emitter: &check.name,
    };
    let generated = layout_for(&source, inputs)
        .and_then(|layout| assemble(&source, &layout, inputs).map(|k| (layout, k)));
    let (layout, kernels) = match generated {
        Ok(done) => done,
        Err(found) => return diagnostics.extend(found),
    };
    if let Some(c) = compile {
        match compile_kernels(&kernels, c.target, c.store, c.compiler) {
            Ok(compiled) => check.compiled = Some(compiled),
            Err(found) => diagnostics.extend(found),
        }
    }
    check.layout = Some(layout);
    check.kernels = Some(kernels);
}

/// The built-ins and interfaces plus every `asset:` module the effect names that resolves.
fn kernel_inputs(effect: &Effect, modules: &dyn ProjectModules) -> KernelInputs {
    let mut inputs = KernelInputs::builtins();
    let references: BTreeMap<&str, ()> = effect
        .emitters
        .values()
        .flat_map(|e| e.spawn_stack.iter().chain(&e.update_stack))
        .map(|u| (u.module.as_str(), ()))
        .collect();
    for reference in references.keys() {
        if let Ok(Some((module, file))) = modules.project_module(reference) {
            inputs = inputs.with_module(*reference, ModuleCode::project(&module, file));
        }
    }
    inputs
}

fn located<M>(mut out: EffectCheck<M>, path: &str, text: &str) -> EffectCheck<M> {
    out.diagnostics.sort_by(|a, b| a.path.cmp(&b.path));
    for d in &mut out.diagnostics {
        locate(path, text, d);
    }
    out
}
