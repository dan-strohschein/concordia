//! Template code generation (M11 11.4): kernels from emitters, compiled and cached.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use concordia_core::ddc::Ddc;
use concordia_shaders::{
    CachedCompiler, CompileRequest, ShaderCompiler, ShaderError, ShaderModule, SlangToolchain,
    SlangcCompiler,
};
use concordia_sparx::codegen::{
    EmitterSource, GeneratedKernels, KernelInputs, KernelStore, KernelTarget, ModuleCode,
    TEMPLATE_VERSION, assemble, compile_kernels, layout_for, prelude,
};
use concordia_sparx::contract::ALIVE;
use concordia_sparx::format::{AttrType, Effect, ModuleUse, ParamValue, Value};
use concordia_sparx::module::{BUILTIN_MODULES, Stage, read_module};
use concordia_sparx::{DiagnosticKind, read_effect};

mod support;

use support::{Slang, run_and_read, shared, storage, test_device};

const CAMPFIRE_PATH: &str = "assets/vfx/campfire.vfx.ron";
const FIXTURES: &str = "crates/concordia-sparx/tests/fixtures/codegen";

fn campfire() -> Effect {
    read_effect(include_str!("fixtures/codegen/campfire.vfx.ron")).expect("a valid fixture")
}

fn source<'a>(effect: &'a Effect, path: &'a str, emitter: &'a str) -> EmitterSource<'a> {
    EmitterSource {
        effect_path: path,
        effect,
        emitter,
    }
}

fn generate(effect: &Effect, path: &str, emitter: &str, inputs: &KernelInputs) -> GeneratedKernels {
    let source = source(effect, path, emitter);
    let layout = layout_for(&source, inputs).unwrap_or_else(|e| panic!("{emitter}: {e:#?}"));
    assemble(&source, &layout, inputs).unwrap_or_else(|e| panic!("{emitter}: {e:#?}"))
}

/// A fixture module (`tests/fixtures/codegen/<name>`), reported at its repository path.
fn fixture_module(name: &str, descriptor: &str, source: &str) -> ModuleCode {
    ModuleCode {
        name: name.to_owned(),
        file: format!("{FIXTURES}/{name}.slang"),
        descriptor: read_module(descriptor).expect("a valid fixture descriptor"),
        source: source.to_owned(),
    }
}

/// An emitter of `capacity` 64 with these stacks, in an effect with the campfire's parameters.
fn effect_with(
    emitter: &str,
    spawn: Vec<ModuleUse>,
    update: Vec<ModuleUse>,
    attributes: &[(&str, AttrType)],
) -> Effect {
    let mut effect = campfire();
    let mut e = effect.emitters["flames"].clone();
    e.capacity = 64;
    e.spawn_stack = spawn;
    e.update_stack = update;
    e.attributes = attributes
        .iter()
        .map(|(n, t)| ((*n).to_owned(), *t))
        .collect();
    effect.emitters = BTreeMap::from([(emitter.to_owned(), e)]);
    effect
}

fn uses(references: &[&str]) -> Vec<ModuleUse> {
    references
        .iter()
        .map(|r| ModuleUse {
            module: (*r).to_owned(),
            args: BTreeMap::new(),
        })
        .collect()
}

/// `slangc` behind a counter of real compiles.
#[derive(Debug)]
struct Counting {
    inner: SlangcCompiler,
    compiles: AtomicUsize,
}

impl ShaderCompiler for Counting {
    fn compile(&self, request: &CompileRequest) -> Result<ShaderModule, ShaderError> {
        self.compiles.fetch_add(1, Ordering::SeqCst);
        self.inner.compile(request)
    }

    fn version(&self) -> &str {
        self.inner.version()
    }
}

/// A cached compiler over a fresh DDC, counting real compiles, and its kernel store.
struct FreshCache {
    _dir: tempfile::TempDir,
    compiler: Slang<CachedCompiler<Counting, Ddc>>,
    store: KernelStore,
}

impl FreshCache {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("temp dir");
        let ddc = Ddc::new(dir.path().join("ddc"));
        let store = KernelStore::in_ddc(&ddc);
        let inner = SlangcCompiler::new(SlangToolchain::locate().expect("the Slang toolchain"));
        Self {
            _dir: dir,
            compiler: Slang(CachedCompiler::new(
                Counting {
                    inner,
                    compiles: AtomicUsize::new(0),
                },
                ddc,
            )),
            store,
        }
    }

    fn compiles(&self) -> usize {
        self.compiler.0.inner().compiles.load(Ordering::SeqCst)
    }

    fn compile(
        &self,
        kernels: &GeneratedKernels,
        target: KernelTarget,
    ) -> concordia_sparx::codegen::CompiledKernels<ShaderModule> {
        compile_kernels(kernels, target, &self.store, &self.compiler)
            .unwrap_or_else(|e| panic!("{} for {target:?}: {e:#?}", kernels.emitter))
    }
}

#[test]
fn generated_kernels_are_byte_identical_across_runs_and_thread_counts() {
    let effect = campfire();
    let inputs = KernelInputs::builtins();
    let once: Vec<_> = ["embers", "flames"]
        .map(|e| generate(&effect, CAMPFIRE_PATH, e, &inputs))
        .into();
    for threads in [1, 2, 8] {
        let runs: Vec<Vec<GeneratedKernels>> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..threads)
                .map(|_| {
                    scope.spawn(|| {
                        ["embers", "flames"]
                            .map(|e| generate(&effect, CAMPFIRE_PATH, e, &inputs))
                            .into()
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        for run in runs {
            assert_eq!(run, once, "{threads} threads");
        }
    }
    let again = KernelInputs::builtins();
    assert_eq!(generate(&effect, CAMPFIRE_PATH, "flames", &again), once[1]);
}

#[test]
fn generated_kernels_snapshot() {
    let effect = campfire();
    let inputs = KernelInputs::builtins();
    for emitter in ["embers", "flames"] {
        let kernels = generate(&effect, CAMPFIRE_PATH, emitter, &inputs);
        insta::assert_snapshot!(format!("kernel_{emitter}_spawn"), kernels.spawn.source);
        insta::assert_snapshot!(format!("kernel_{emitter}_update"), kernels.update.source);
    }
}

/// Data interfaces in generated kernels (M11 11.10a): each API in its slot, a `Curve` argument
/// sampled over normalized age, and both kernels compiling on MSL and SPIR-V.
#[test]
fn interface_kernels_snapshot() {
    let effect =
        read_effect(include_str!("fixtures/codegen/fountain.vfx.ron")).expect("a valid fixture");
    let inputs = KernelInputs::builtins();
    let kernels = generate(&effect, "assets/vfx/fountain.vfx.ron", "sparks", &inputs);
    assert_eq!(kernels.spawn.interfaces, ["transform"]);
    assert_eq!(
        kernels.update.interfaces,
        ["curve", "scene_depth", "scene_sdf"]
    );
    insta::assert_snapshot!("kernel_sparks_spawn", kernels.spawn.source);
    insta::assert_snapshot!("kernel_sparks_update", kernels.update.source);
    let (compiler, store) = shared();
    for target in [KernelTarget::Msl, KernelTarget::SpirV] {
        if let Err(e) = compile_kernels(&kernels, target, &store, &compiler) {
            panic!("{target:?}: {e:#?}");
        }
    }
}

/// M21 21.22: `limit_speed` and `radial_velocity` in an Update kernel, with `Random` and `Curve`
/// arguments and the `transform` interface the followed pivot reads; compiled for both targets.
#[test]
fn speed_shaping_kernel_snapshot() {
    let effect =
        read_effect(include_str!("fixtures/codegen/burst.vfx.ron")).expect("a valid fixture");
    let inputs = KernelInputs::builtins();
    let kernels = generate(&effect, "assets/vfx/burst.vfx.ron", "burst", &inputs);
    assert_eq!(kernels.update.interfaces, ["curve", "transform"]);
    insta::assert_snapshot!("kernel_burst_update", kernels.update.source);
    let (compiler, store) = shared();
    for target in [KernelTarget::Msl, KernelTarget::SpirV] {
        if let Err(e) = compile_kernels(&kernels, target, &store, &compiler) {
            panic!("{target:?}: {e:#?}");
        }
    }
}

/// M21 21.22: the base-attribute modules (drawn colour and size scaled over life, added
/// velocities, a random cell) in Spawn and Update kernels; compiled for both targets.
#[test]
fn base_attribute_kernel_snapshot() {
    let effect =
        read_effect(include_str!("fixtures/codegen/based.vfx.ron")).expect("a valid fixture");
    let inputs = KernelInputs::builtins();
    let kernels = generate(&effect, "assets/vfx/based.vfx.ron", "based", &inputs);
    insta::assert_snapshot!("kernel_based_spawn", kernels.spawn.source);
    insta::assert_snapshot!("kernel_based_update", kernels.update.source);
    let (compiler, store) = shared();
    for target in [KernelTarget::Msl, KernelTarget::SpirV] {
        if let Err(e) = compile_kernels(&kernels, target, &store, &compiler) {
            panic!("{target:?}: {e:#?}");
        }
    }
}

#[test]
fn module_order_is_preserved_in_the_kernel() {
    let inputs = KernelInputs::builtins();
    let calls = |order: &[&'static str]| {
        let refs: Vec<String> = order
            .iter()
            .map(|n| format!("builtin:vfx-module/{n}"))
            .collect();
        let refs: Vec<&str> = refs.iter().map(String::as_str).collect();
        let effect = effect_with("puff", vec![], uses(&refs), &[]);
        let text = generate(&effect, "assets/vfx/puff.vfx.ron", "puff", &inputs)
            .update
            .source;
        let position = |n: &str| {
            text.find(&format!("        {n}(r, w, p, ctx);"))
                .unwrap_or_else(|| panic!("{n} is called"))
        };
        let definition = |n: &str| text.find(&format!("void {n}(")).unwrap();
        let mut by_call: Vec<&'static str> = order.to_vec();
        by_call.sort_by_key(|n| position(n));
        let mut by_definition: Vec<&'static str> = order.to_vec();
        by_definition.sort_by_key(|n| definition(n));
        (by_call, by_definition, text)
    };
    for order in [
        ["gravity", "drag", "curl_noise_force", "kill_by_age"],
        ["kill_by_age", "curl_noise_force", "drag", "gravity"],
    ] {
        let (by_call, by_definition, text) = calls(&order);
        assert_eq!(by_call, order, "calls in stack order");
        assert_eq!(by_definition, order, "functions in stack order");
        for (i, name) in order.iter().enumerate() {
            assert!(
                text.contains(&format!("    // {i}: `builtin:vfx-module/{name}`")),
                "{name} at {i}"
            );
        }
    }
}

/// The emitter `flames` with `broken` (an asset module) in its update stack.
fn with_module(reference: &str, code: ModuleCode) -> (Effect, KernelInputs) {
    let effect = effect_with(
        "flames",
        uses(&["builtin:vfx-module/init_lifetime"]),
        uses(&["builtin:vfx-module/gravity", reference]),
        &[],
    );
    (
        effect,
        KernelInputs::builtins().with_module(reference, code),
    )
}

#[test]
fn compile_error_names_the_module_file_and_line() {
    let code = fixture_module(
        "broken",
        include_str!("fixtures/codegen/broken.vfxmod.ron"),
        include_str!("fixtures/codegen/broken.slang"),
    );
    let (effect, inputs) = with_module("asset:broken", code);
    let kernels = generate(&effect, CAMPFIRE_PATH, "flames", &inputs);
    let (compiler, store) = shared();
    for target in [KernelTarget::Msl, KernelTarget::SpirV] {
        let errors = compile_kernels(&kernels, target, &store, &compiler).expect_err("broken");
        let e = errors
            .iter()
            .find(|e| e.message.contains("broken.slang"))
            .unwrap_or_else(|| panic!("{target:?}: {errors:#?}"));
        assert_eq!(e.kind, DiagnosticKind::Compile);
        assert_eq!(e.path, "/emitters/flames/update_stack/1");
        let site = e.compile.as_ref().expect("a compile site");
        assert_eq!(site.module.as_deref(), Some("asset:broken"), "{target:?}");
        assert_eq!(site.emitter, "flames");
        assert_eq!(site.stage, Stage::Update);
        assert_eq!(site.file, format!("{FIXTURES}/broken.slang"), "{target:?}");
        assert_eq!(site.line, 7, "{target:?}: {e:?}");
        assert!(site.col > 0, "{target:?}: {e:?}");
        assert!(
            e.message
                .starts_with(&format!("{FIXTURES}/broken.slang:7:")),
            "{}",
            e.message
        );
    }
}

#[test]
fn error_in_generated_glue_names_the_effect_and_emitter() {
    // A module whose source never defines its function: the glue's call is what fails.
    let mut code = fixture_module(
        "broken",
        include_str!("fixtures/codegen/broken.vfxmod.ron"),
        "// Defines nothing.\n",
    );
    code.name = "ghost".to_owned();
    let (effect, inputs) = with_module("asset:ghost", code);
    let kernels = generate(&effect, CAMPFIRE_PATH, "flames", &inputs);
    let call_line = kernels
        .update
        .source
        .lines()
        .position(|l| l.trim() == "ghost(r, w, p, ctx);")
        .expect("the call")
        + 1;
    let (compiler, store) = shared();
    for target in [KernelTarget::Msl, KernelTarget::SpirV] {
        let errors = compile_kernels(&kernels, target, &store, &compiler).expect_err("no ghost");
        let e = errors
            .iter()
            .find(|e| {
                e.compile
                    .as_ref()
                    .is_some_and(|c| c.line as usize == call_line)
            })
            .unwrap_or_else(|| panic!("{target:?}: {errors:#?}"));
        assert_eq!(e.kind, DiagnosticKind::Compile);
        assert_eq!(e.path, "/emitters/flames");
        let site = e.compile.as_ref().expect("a compile site");
        assert_eq!(site.module, None, "{target:?}");
        assert_eq!(site.file, format!("{CAMPFIRE_PATH}#flames"), "{target:?}");
        assert_eq!(site.stage, Stage::Update);
        assert_eq!(site.line as usize, call_line, "{target:?}: {e:?}");
    }
}

#[test]
fn writing_an_undeclared_attribute_fails_to_compile() {
    let code = fixture_module(
        "sneaky",
        include_str!("fixtures/codegen/sneaky.vfxmod.ron"),
        include_str!("fixtures/codegen/sneaky.slang"),
    );
    let (effect, inputs) = with_module("asset:sneaky", code);
    let kernels = generate(&effect, CAMPFIRE_PATH, "flames", &inputs);
    let (compiler, store) = shared();
    for target in [KernelTarget::Msl, KernelTarget::SpirV] {
        let errors = compile_kernels(&kernels, target, &store, &compiler).expect_err("undeclared");
        let e = errors
            .iter()
            .find(|e| e.message.contains("sneaky.slang"))
            .unwrap_or_else(|| panic!("{target:?}: {errors:#?}"));
        let site = e.compile.as_ref().expect("a compile site");
        assert_eq!(site.module.as_deref(), Some("asset:sneaky"));
        assert_eq!(site.file, format!("{FIXTURES}/sneaky.slang"), "{target:?}");
        assert_eq!(site.line, 6, "{target:?}: {e:?}");
    }
}

#[test]
fn every_builtin_module_compiles_in_a_generated_kernel() {
    let descriptors: Vec<_> = BUILTIN_MODULES
        .iter()
        .map(|m| (m.reference(), read_module(m.descriptor).unwrap()))
        .collect();
    let in_stage = |stage: Stage| -> Vec<ModuleUse> {
        let refs: Vec<&str> = descriptors
            .iter()
            .filter(|(_, d)| d.stages.contains(&stage))
            .map(|(r, _)| r.as_str())
            .collect();
        uses(&refs)
    };
    let effect = effect_with(
        "everything",
        in_stage(Stage::Spawn),
        in_stage(Stage::Update),
        &[
            ("frame", AttrType::U32),
            ("base_color", AttrType::Float4),
            ("base_size", AttrType::Float2),
            ("base_velocity", AttrType::Float3),
            ("dynamic_param", AttrType::Float4),
        ],
    );
    let inputs = KernelInputs::builtins();
    let kernels = generate(
        &effect,
        "assets/vfx/everything.vfx.ron",
        "everything",
        &inputs,
    );
    let called = |k: &concordia_sparx::codegen::GeneratedKernel| k.modules.len();
    assert_eq!(
        called(&kernels.spawn) + called(&kernels.update),
        BUILTIN_MODULES.len(),
        "every built-in is in exactly one stage's stack"
    );
    let (compiler, store) = shared();
    for target in [KernelTarget::Msl, KernelTarget::SpirV] {
        if let Err(e) = compile_kernels(&kernels, target, &store, &compiler) {
            panic!("{target:?}: {e:#?}");
        }
    }
}

#[test]
fn unchanged_emitter_hits_the_cache() {
    let cache = FreshCache::new();
    let effect = campfire();
    let inputs = KernelInputs::builtins();
    let kernels = generate(&effect, CAMPFIRE_PATH, "flames", &inputs);
    for target in [KernelTarget::Msl, KernelTarget::SpirV] {
        let before = cache.compiles();
        let first = cache.compile(&kernels, target);
        assert_eq!(cache.compiles() - before, 2, "{target:?}: spawn and update");
        let regenerated = generate(&effect, CAMPFIRE_PATH, "flames", &inputs);
        assert_eq!(cache.compile(&regenerated, target), first, "{target:?}");
        assert_eq!(
            cache.compiles() - before,
            2,
            "{target:?}: a hit compiles nothing"
        );
    }
    assert!(
        cache.store.path(&kernels.update).is_file(),
        "the source is in the DDC"
    );
    let stored = std::fs::read_to_string(cache.store.path(&kernels.update)).unwrap();
    assert_eq!(stored, kernels.update.source);
}

#[test]
fn changing_one_module_recompiles_only_its_users() {
    let wind = |strength: &str| ModuleCode {
        name: "wind".to_owned(),
        file: "assets/vfx/modules/wind.slang".to_owned(),
        descriptor: read_module(include_str!("fixtures/codegen/broken.vfxmod.ron")).unwrap(),
        source: format!(
            "void wind(in WindReads r, inout WindWrites w, WindParams p, SparxCtx ctx)\n{{\n    \
             w.velocity = r.velocity + float3({strength}, 0.0, 0.0) * p.strength * ctx.dt;\n}}\n"
        ),
    };
    let mut effect = effect_with(
        "windy",
        uses(&["builtin:vfx-module/init_lifetime"]),
        uses(&["builtin:vfx-module/gravity", "asset:wind"]),
        &[],
    );
    let calm = effect_with(
        "calm",
        uses(&["builtin:vfx-module/init_lifetime"]),
        uses(&["builtin:vfx-module/gravity"]),
        &[],
    );
    effect
        .emitters
        .insert("calm".to_owned(), calm.emitters["calm"].clone());
    let cache = FreshCache::new();
    let target = KernelTarget::SpirV;
    let compile_all = |inputs: &KernelInputs| {
        ["calm", "windy"].map(|e| generate(&effect, CAMPFIRE_PATH, e, inputs))
    };
    let before = compile_all(&KernelInputs::builtins().with_module("asset:wind", wind("1.0")));
    for k in &before {
        cache.compile(k, target);
    }
    assert_eq!(
        cache.compiles(),
        3,
        "calm and windy share their Spawn kernel"
    );
    let after = compile_all(&KernelInputs::builtins().with_module("asset:wind", wind("2.0")));
    let [calm_before, windy_before] = &before;
    let [calm_after, windy_after] = &after;
    assert_eq!(calm_after, calm_before, "calm doesn't use the module");
    assert_eq!(
        windy_after.spawn.key, windy_before.spawn.key,
        "wind only updates"
    );
    assert_ne!(windy_after.update.key, windy_before.update.key);
    for k in &after {
        cache.compile(k, target);
    }
    assert_eq!(cache.compiles(), 4, "only windy's Update kernel recompiles");
}

#[test]
fn identical_stacks_share_one_kernel() {
    let effect = campfire();
    let mut other = campfire();
    let flames = other.emitters.remove("flames").unwrap();
    other.emitters = BTreeMap::from([("torch".to_owned(), flames)]);
    let inputs = KernelInputs::builtins();
    let a = generate(&effect, CAMPFIRE_PATH, "flames", &inputs);
    let b = generate(&other, "assets/vfx/torch.vfx.ron", "torch", &inputs);
    assert_eq!(a.key, b.key);
    assert_eq!(a.spawn.key, b.spawn.key);
    assert_ne!(
        a.update.source, b.update.source,
        "each names its own glue file"
    );
    assert_ne!(
        a.key,
        generate(&effect, CAMPFIRE_PATH, "embers", &inputs).key,
        "different stacks, different kernels"
    );
    let cache = FreshCache::new();
    let first = cache.compile(&a, KernelTarget::Msl);
    let second = cache.compile(&b, KernelTarget::Msl);
    assert_eq!(cache.compiles(), 2, "one kernel per stage, compiled once");
    assert_eq!(first.spawn, second.spawn);
    assert_eq!(first.update, second.update);
}

#[test]
fn the_layout_comes_from_the_module_descriptors() {
    let effect = effect_with(
        "puff",
        uses(&["builtin:vfx-module/spawn_sphere"]),
        uses(&[
            "builtin:vfx-module/flipbook_frame",
            "builtin:vfx-module/kill_by_age",
        ]),
        &[("frame", AttrType::U32), ("unused", AttrType::F32)],
    );
    let layout = layout_for(
        &source(&effect, "assets/vfx/puff.vfx.ron", "puff"),
        &KernelInputs::builtins(),
    )
    .expect("a layout");
    let names: Vec<_> = layout.regions().iter().map(|r| r.name.as_str()).collect();
    assert_eq!(
        names,
        ["position", "velocity", "age", "lifetime", "id", "frame"],
        "`alive` is kernel-local and `unused` is pruned"
    );
    assert!(!names.contains(&ALIVE));

    // A module using an attribute the emitter doesn't declare: the layout's error, from the root.
    let effect = effect_with(
        "puff",
        vec![],
        uses(&["builtin:vfx-module/flipbook_frame"]),
        &[],
    );
    let errors = layout_for(
        &source(&effect, "assets/vfx/puff.vfx.ron", "puff"),
        &KernelInputs::builtins(),
    )
    .expect_err("frame is undeclared");
    assert_eq!(
        errors[0].path, "/emitters/puff/attributes/frame",
        "{errors:#?}"
    );
}

#[test]
fn arguments_the_template_cannot_fill_are_diagnostics() {
    let mut effect = campfire();
    let flames = effect.emitters.get_mut("flames").unwrap();
    flames.update_stack[2]
        .args
        .insert("end".to_owned(), ParamValue::Bind("Fire/heat".to_owned()));
    flames.update_stack[0]
        .args
        .insert("acceleration".to_owned(), ParamValue::Lit(Value::F32(1.0)));
    flames.update_stack[1].args.insert(
        "coefficient".to_owned(),
        ParamValue::Param {
            name: "nope".to_owned(),
            scale: 1.0,
        },
    );
    let inputs = KernelInputs::builtins();
    let source = source(&effect, CAMPFIRE_PATH, "flames");
    let layout = layout_for(&source, &inputs).unwrap();
    let errors = assemble(&source, &layout, &inputs).expect_err("three bad arguments");
    let paths: Vec<_> = errors.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "/emitters/flames/update_stack/0/args/acceleration",
            "/emitters/flames/update_stack/1/args/coefficient",
            "/emitters/flames/update_stack/2/args/end",
        ],
        "{errors:#?}"
    );
    assert!(errors.iter().all(|e| e.kind == DiagnosticKind::Compile));
    assert!(errors[2].message.contains("Bind"), "{}", errors[2].message);

    // A data interface with no Slang API in the inputs is one too.
    let mut inputs = inputs;
    inputs.interfaces.clear();
    let effect = effect_with(
        "puff",
        uses(&["builtin:vfx-module/inherit_velocity"]),
        vec![],
        &[],
    );
    let source = EmitterSource {
        effect_path: "assets/vfx/puff.vfx.ron",
        effect: &effect,
        emitter: "puff",
    };
    let layout = layout_for(&source, &inputs).unwrap();
    let errors = assemble(&source, &layout, &inputs).expect_err("no transform API");
    assert_eq!(errors.len(), 1, "{errors:#?}");
    assert!(
        errors[0].message.contains("`transform`"),
        "{}",
        errors[0].message
    );
}

#[test]
fn the_template_holds_the_one_sparx_random() {
    let kernels = generate(
        &campfire(),
        CAMPFIRE_PATH,
        "flames",
        &KernelInputs::builtins(),
    );
    for kernel in [&kernels.spawn, &kernels.update] {
        assert!(kernel.source.contains(prelude()));
        assert_eq!(kernel.source.matches("float sparx_random(").count(), 1);
        assert!(
            kernel
                .source
                .contains(&format!("template v{TEMPLATE_VERSION}"))
        );
    }
    // No other Slang in the crate's tests declares it: the module harness uses the prelude.
    let harness = include_str!("module.rs");
    assert!(!harness.contains(&["float sparx_", "random("].concat()));
    assert!(!harness.contains(&["struct Sparx", "Ctx"].concat()));
}

/// Cold and cached compile times of a typical emitter (V10: reported, never asserted; targets
/// ≤ 1.5 s cold and ≤ 5 ms per hit on the reference machines).
#[test]
fn compile_times_are_reported() {
    let effect = campfire();
    let inputs = KernelInputs::builtins();
    for target in [KernelTarget::Msl, KernelTarget::SpirV] {
        let cache = FreshCache::new();
        let start = Instant::now();
        let kernels = generate(&effect, CAMPFIRE_PATH, "flames", &inputs);
        cache.compile(&kernels, target);
        let cold = start.elapsed();
        let hits = 20;
        let start = Instant::now();
        for _ in 0..hits {
            let kernels = generate(&effect, CAMPFIRE_PATH, "flames", &inputs);
            cache.compile(&kernels, target);
        }
        let hit = start.elapsed() / hits;
        assert_eq!(cache.compiles(), 2);
        eprintln!(
            "sparx codegen `flames` ({target:?}, both stages): cold {:.0} ms, cache hit {:.2} ms",
            cold.as_secs_f64() * 1e3,
            hit.as_secs_f64() * 1e3
        );
    }
}

/// The kernel file of a GPU test (removed when dropped).
fn temp_kernel(text: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("random_probe.slang");
    std::fs::write(&path, text).unwrap();
    (dir, path)
}

#[test]
fn gpu_and_cpu_random_agree() {
    use concordia_rhi::{
        BufferDesc, BufferUsage, Command, CommandList, ComputePipelineDesc, MemoryLocation,
        QueueKind, Submit,
    };
    use concordia_sparx::reference::random::{RandomKey, sparx_argument_random, sparx_random};
    use std::num::NonZeroU64;

    let Ok(backend) = concordia_rhi_select::choose_from_env(Default::default()) else {
        return;
    };
    let device = match concordia_rhi_select::new_headless(backend) {
        Ok(d) => d,
        Err(e) => {
            assert!(!concordia_testkit::device_required(backend), "{e}");
            eprintln!("gpu_and_cpu_random_agree: no {backend:?} device ({e}); skipped");
            return;
        }
    };
    let (_dir, path) = temp_kernel(&format!(
        "import bindless;\n{}\nstruct ProbePush {{ uint out; uint count; uint2 seed; uint tick; uint module; uint stream; }};\n\
         [shader(\"compute\")]\n[numthreads(64, 1, 1)]\n\
         void random_probe(uint3 tid : SV_DispatchThreadID, uniform ProbePush push)\n{{\n    \
         if (tid.x >= push.count) {{ return; }}\n    \
         SparxCtx ctx = {{ 0.0, 0.0, push.seed, tid.x * 7919u, push.module + tid.x % 3u, push.tick }};\n    \
         uint stream = push.stream + tid.x % 5u;\n    \
         float value = tid.x % 2u == 0u ? sparx_random(ctx, stream) : sparx_argument_random(ctx, stream);\n    \
         g_buffers.ptr[push.out][tid.x] = asuint(value);\n}}\n",
        prelude()
    ));
    let module = concordia_testkit::shaders::shader_compiler()
        .compile(&CompileRequest {
            path,
            entry: "random_probe".to_owned(),
            stage: concordia_shaders::Stage::Compute,
            target: concordia_shaders::Target::from(device.caps().backend),
            defines: BTreeMap::new(),
            include_dirs: vec![concordia_shaders::builtin_dir()],
        })
        .expect("the probe compiles");
    let pipeline = device
        .create_compute_pipeline(&ComputePipelineDesc {
            shader: module.source(),
            threads_per_group: [64, 1, 1],
            label: "sparx random probe".into(),
        })
        .unwrap();
    let count = 4096u32;
    let size = u64::from(count) * 4;
    let buffer = |usage, memory| {
        device
            .create_buffer(&BufferDesc {
                size: NonZeroU64::new(size).unwrap(),
                usage,
                memory,
                label: "sparx random".into(),
            })
            .unwrap()
    };
    let out = buffer(
        BufferUsage::STORAGE | BufferUsage::BINDLESS | BufferUsage::COPY_SRC,
        MemoryLocation::Upload,
    );
    let readback = buffer(BufferUsage::COPY_DST, MemoryLocation::Readback);
    let seed = 0x0123_4567_89ab_cdefu64;
    let (tick, module_base, stream_base) = (977u32, 4u32, 1u32);
    let push: Vec<u8> = [
        device.buffer_index(out).unwrap().0,
        count,
        seed as u32,
        (seed >> 32) as u32,
        tick,
        module_base,
        stream_base,
    ]
    .iter()
    .flat_map(|w| w.to_le_bytes())
    .collect();
    let mut list = CommandList::new("sparx random probe");
    list.push(Command::SetPipeline(pipeline))
        .push(Command::PushConstants(push))
        .push(Command::Dispatch {
            groups: [count.div_ceil(64), 1, 1],
        })
        .push(Command::CopyBuffer {
            src: out,
            src_offset: 0,
            dst: readback,
            dst_offset: 0,
            size,
        });
    device
        .submit(Submit {
            queue: QueueKind::Graphics,
            commands: &list,
            wait: &[],
            signal: &[],
        })
        .unwrap();
    device.wait_idle().unwrap();
    let bytes = device.read_buffer(readback, 0, size).unwrap();
    device.destroy_buffer(out);
    device.destroy_buffer(readback);
    for i in 0..count {
        let gpu = u32::from_le_bytes(bytes[i as usize * 4..][..4].try_into().unwrap());
        let key = RandomKey {
            instance_seed: seed,
            id: i * 7919,
            module: module_base + i % 3,
            tick,
        };
        let stream = stream_base + i % 5;
        let cpu = match i % 2 {
            0 => sparx_random(&key, stream),
            _ => sparx_argument_random(&key, stream),
        };
        assert_eq!(gpu, cpu.to_bits(), "{backend:?}: thread {i}: {key:?}");
    }
}

/// A test module with two `Random`-able parameters `a` and `b`.
fn probe_module(name: &str, writes: &[&str], body: &str) -> ModuleCode {
    use concordia_sparx::module::{ModuleDescriptor, ModuleParam};
    let param = |doc: &str| ModuleParam {
        ty: AttrType::F32,
        default: Value::F32(0.0),
        range: None,
        doc: doc.to_owned(),
    };
    let n = concordia_sparx::module::pascal_case(name);
    ModuleCode {
        name: name.to_owned(),
        file: format!("assets/vfx/modules/{name}.slang"),
        descriptor: ModuleDescriptor {
            stages: vec![Stage::Update],
            reads: BTreeMap::new(),
            writes: writes
                .iter()
                .map(|w| ((*w).to_owned(), AttrType::F32))
                .collect(),
            zeroed: Vec::new(),
            params: BTreeMap::from([("a".to_owned(), param("A.")), ("b".to_owned(), param("B."))]),
            interfaces: Vec::new(),
            doc: "A probe.".to_owned(),
        },
        source: format!(
            "void {name}(in {n}Reads r, inout {n}Writes w, {n}Params p, SparxCtx ctx)\n{{\n{body}\n}}\n"
        ),
    }
}

#[test]
fn random_arguments_are_fixed_for_a_particles_life() {
    use concordia_rhi::{Command, CommandList, ComputePipelineDesc};
    use concordia_sparx::reference::random::{RandomKey, sparx_argument_random};

    // The rule, on the CPU mirror: tick-free, per particle, per stream, per module index.
    let draw = |id: u32, module: u32, tick: u32, stream: u32| {
        let key = RandomKey {
            instance_seed: 0xfeed_beef_0000_0042,
            id,
            module,
            tick,
        };
        sparx_argument_random(&key, stream)
    };
    for id in 0..32 {
        let first = draw(id, 1, 0, 0);
        assert!(
            (1..50).all(|tick| draw(id, 1, tick, 0) == first),
            "particle {id}"
        );
        assert_ne!(first, draw(id + 1, 1, 0, 0), "two particles");
        assert_ne!(first, draw(id, 1, 0, 4), "two arguments of one module");
        assert_ne!(first, draw(id, 2, 0, 0), "one module twice");
    }

    // The generated kernel: `clear`, then `stamp` twice. The first `stamp` call records its `a` in
    // `x` and `b` in `y`; the second its `a` in `z`.
    let clear = probe_module("clear", &["x", "z"], "    w.x = 0.0;\n    w.z = 0.0;");
    let stamp = probe_module(
        "stamp",
        &["x", "y", "z"],
        "    if (w.x == 0.0)\n    {\n        w.x = p.a;\n        w.y = p.b;\n    }\n    else\n    {\n        w.z = p.a;\n    }",
    );
    let random = || ParamValue::Random {
        min: Value::F32(0.0),
        max: Value::F32(1.0),
    };
    let stamp_use = ModuleUse {
        module: "asset:stamp".to_owned(),
        args: BTreeMap::from([("a".to_owned(), random()), ("b".to_owned(), random())]),
    };
    let effect = effect_with(
        "probe",
        vec![],
        vec![
            uses(&["asset:clear"]).remove(0),
            stamp_use.clone(),
            stamp_use,
        ],
        &[
            ("x", AttrType::F32),
            ("y", AttrType::F32),
            ("z", AttrType::F32),
        ],
    );
    let inputs = KernelInputs::builtins()
        .with_module("asset:clear", clear)
        .with_module("asset:stamp", stamp);
    let source = source(&effect, "assets/vfx/probe.vfx.ron", "probe");
    let layout = layout_for(&source, &inputs).unwrap();
    let kernels = assemble(&source, &layout, &inputs).unwrap();
    assert!(
        kernels
            .update
            .source
            .contains("p.a = lerp(0.0, 1.0, sparx_argument_random(ctx, 0u));")
    );
    assert!(
        kernels
            .update
            .source
            .contains("p.b = lerp(0.0, 1.0, sparx_argument_random(ctx, 4u));")
    );

    let Some(device) = test_device() else {
        return;
    };
    let target = match device.caps().backend {
        concordia_rhi::Backend::Metal => KernelTarget::Msl,
        concordia_rhi::Backend::Vulkan => KernelTarget::SpirV,
    };
    let (compiler, store) = shared();
    let compiled = compile_kernels(&kernels, target, &store, &compiler).unwrap();
    let pipeline = device
        .create_compute_pipeline(&ComputePipelineDesc {
            shader: compiled.update.source(),
            threads_per_group: [64, 1, 1],
            label: "sparx random arguments".into(),
        })
        .unwrap();
    let capacity = 64u32;
    let id_of = |slot: u32| slot * 3 + 5;
    let mut pool = vec![0u8; layout.pool_bytes() as usize];
    let ids = layout.region("id").unwrap();
    for slot in 0..capacity {
        let at = (ids.offset + u64::from(slot) * u64::from(ids.stride)) as usize;
        pool[at..at + 4].copy_from_slice(&id_of(slot).to_le_bytes());
    }
    let pool = storage(device.as_ref(), &pool);
    let params = storage(device.as_ref(), &[0; 16]);
    let words = |w: &[u32]| w.iter().flat_map(|x| x.to_le_bytes()).collect::<Vec<u8>>();
    // One slice of `capacity` listed particles (slots in order) and its survival flags.
    let alive = storage(device.as_ref(), &words(&(0..capacity).collect::<Vec<_>>()));
    let flags = storage(device.as_ref(), &vec![0; capacity as usize * 4]);
    let work_prefix = storage(device.as_ref(), &words(&[0, capacity]));
    let index = |b| device.buffer_index(b).unwrap().0;
    let seed = 0xfeed_beef_0000_0042u64;
    let mut seen: Vec<[u32; 3]> = Vec::new();
    for tick in [3u32, 4, 5, 90] {
        // sparx_sim.slang's record: flags (active), requested, tick, seed, dt, the two ages.
        let record = [
            1,
            0,
            tick,
            seed as u32,
            (seed >> 32) as u32,
            0.016f32.to_bits(),
            1.0f32.to_bits(),
            1.0f32.to_bits(),
        ];
        let records = storage(device.as_ref(), &words(&record));
        // SparxSimPush: attributes, params, records, counters, dead, alive, next, flags, prefix,
        // spawn_counts, spawn_prefix, work_counts, work_prefix, dispatch, draws, interfaces,
        // slices, capacity, record_base, param_words.
        let unused = index(params);
        let push: Vec<u8> = words(&[
            index(pool),
            index(params),
            index(records),
            unused,
            unused,
            index(alive),
            unused,
            index(flags),
            unused,
            unused,
            unused,
            unused,
            index(work_prefix),
            unused,
            unused,
            0,
            1,
            capacity,
            0,
            4,
        ]);
        let mut list = CommandList::new("sparx random arguments");
        list.push(Command::SetPipeline(pipeline))
            .push(Command::PushConstants(push))
            .push(Command::Dispatch {
                groups: [capacity.div_ceil(64), 1, 1],
            });
        let bytes = run_and_read(device.as_ref(), list, pool, layout.pool_bytes());
        device.destroy_buffer(records);
        let read = |name: &str, slot: u32| {
            let r = layout.region(name).unwrap();
            let at = (r.offset + u64::from(slot) * u64::from(r.stride)) as usize;
            u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
        };
        let now: Vec<[u32; 3]> = (0..capacity)
            .map(|slot| [read("x", slot), read("y", slot), read("z", slot)])
            .collect();
        if seen.is_empty() {
            seen = now.clone();
        }
        assert_eq!(now, seen, "tick {tick}: the draws never change");
    }
    for buffer in [pool, params, alive, flags, work_prefix] {
        device.destroy_buffer(buffer);
    }
    for (slot, [x, y, z]) in seen.iter().enumerate() {
        let id = id_of(slot as u32);
        // clear is module 0, the two stamps modules 1 and 2; `a` is stream 0, `b` stream 4.
        assert_eq!(*x, draw(id, 1, 0, 0).to_bits(), "slot {slot}: x");
        assert_eq!(*y, draw(id, 1, 0, 4).to_bits(), "slot {slot}: y");
        assert_eq!(*z, draw(id, 2, 0, 0).to_bits(), "slot {slot}: z");
        assert!(x != y && x != z, "slot {slot}: {x} {y} {z}");
    }
    let mut xs: Vec<u32> = seen.iter().map(|v| v[0]).collect();
    xs.sort_unstable();
    xs.dedup();
    assert_eq!(
        xs.len(),
        capacity as usize,
        "every particle draws its own value"
    );
}

#[test]
fn emitters_spawning_at_another_emitters_particles_compile_in_both_spaces() {
    // M21 21.51: a sourced emitter's Spawn kernel reads the source pool through its record and
    // starts each ribbon at the source particle's Id.
    let (compiler, store) = shared();
    for space in ["World", "Local"] {
        let text = format!(
            r#"Effect(version: 1, emitters: {{
            "src": (capacity: 8, sim_space: {space}, bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)),
                spawn: [Burst(at: 0.0, count: 3)]),
            "trail": (capacity: 64, sim_space: {space}, bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)),
                spawn: [FromParticles(emitter: "src", count: 2)],
                renderers: [Ribbon(material: "asset:0193c1d4-0000-7000-8000-000000000001",
                    blend: PremultipliedAlpha, lighting: Unlit, uv: Stretch, facing: Camera,
                    max_segments: 64, max_gap: 10.0)]),
        }})"#
        );
        let effect = read_effect(&text).expect("a valid effect");
        let inputs = KernelInputs::builtins();
        let kernels = generate(&effect, "assets/vfx/trail.vfx.ron", "trail", &inputs);
        let spawn = &kernels.spawn.source;
        assert!(spawn.contains("SPARX_RECORD_SOURCE_EACH"), "{spawn}");
        assert!(
            spawn.contains("uint a_ribbon_id = sparx_sourced != 0u ? sparx_source_id : 0u;"),
            "{spawn}"
        );
        let own = generate(&effect, "assets/vfx/trail.vfx.ron", "src", &inputs);
        assert!(
            !own.spawn.source.contains("SPARX_RECORD_SOURCE_EACH"),
            "an emitter with no source keeps the plain entry"
        );
        for target in [KernelTarget::Msl, KernelTarget::SpirV] {
            if let Err(e) = compile_kernels(&kernels, target, &store, &compiler) {
                panic!("{space} {target:?}: {e:#?}");
            }
        }
    }
}
