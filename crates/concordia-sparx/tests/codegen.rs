//! Template code generation (M11 11.4): kernels from emitters, compiled and cached.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use concordia_core::ddc::Ddc;
use concordia_shaders::{
    CachedCompiler, CompileRequest, ShaderCompiler, ShaderError, ShaderModule, SlangToolchain,
    SlangcCompiler, Target,
};
use concordia_sparx::codegen::{
    EmitterSource, GeneratedKernels, InterfaceCode, KernelInputs, KernelStore, ModuleCode,
    TEMPLATE_VERSION, assemble, compile_kernels, layout_for, prelude,
};
use concordia_sparx::contract::ALIVE;
use concordia_sparx::format::{AttrType, Effect, ModuleUse, ParamValue, Value};
use concordia_sparx::module::{BUILTIN_MODULES, Stage, read_module};
use concordia_sparx::{DiagnosticKind, read_effect};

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

/// The stand-in Slang API of the `transform` interface until 11.10 (as `tests/module.rs`'s).
fn transform_stub() -> InterfaceCode {
    InterfaceCode {
        version: 0,
        slang: "float3 sparx_transform_velocity(SparxCtx ctx)\n{\n    return float3(0.0, 0.0, 0.0);\n}\n"
            .to_owned(),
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
    compiler: CachedCompiler<Counting, Ddc>,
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
            compiler: CachedCompiler::new(
                Counting {
                    inner,
                    compiles: AtomicUsize::new(0),
                },
                ddc,
            ),
            store,
        }
    }

    fn compiles(&self) -> usize {
        self.compiler.inner().compiles.load(Ordering::SeqCst)
    }

    fn compile(
        &self,
        kernels: &GeneratedKernels,
        target: Target,
    ) -> concordia_sparx::codegen::CompiledKernels {
        compile_kernels(kernels, target, &self.store, &self.compiler)
            .unwrap_or_else(|e| panic!("{} for {target:?}: {e:#?}", kernels.emitter))
    }
}

/// The tests' shared shader cache (as the other Slang tests use) and a store beside it.
fn shared() -> (concordia_testkit::shaders::TestShaderCompiler, KernelStore) {
    let store =
        KernelStore::new(concordia_testkit::shaders::shader_ddc_dir().join("sparx-kernels"));
    (concordia_testkit::shaders::shader_compiler(), store)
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
    for target in [Target::Msl, Target::SpirV] {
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
    for target in [Target::Msl, Target::SpirV] {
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
    for target in [Target::Msl, Target::SpirV] {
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
        &[("frame", AttrType::U32)],
    );
    let inputs = KernelInputs::builtins().with_interface("transform", transform_stub());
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
    for target in [Target::Msl, Target::SpirV] {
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
    for target in [Target::Msl, Target::SpirV] {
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
    let target = Target::SpirV;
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
    let first = cache.compile(&a, Target::Msl);
    let second = cache.compile(&b, Target::Msl);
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
        .insert("end".to_owned(), ParamValue::Curve("asset:fade".to_owned()));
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
    assert!(errors[2].message.contains("curve"), "{}", errors[2].message);

    // A data interface with no Slang API (none exist before 11.10) is one too.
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
    for target in [Target::Msl, Target::SpirV] {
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
            target: Target::from(device.caps().backend),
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
