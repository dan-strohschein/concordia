//! The module contract and the built-in library (M11 11.3a).

use std::collections::BTreeMap;
use std::path::Path;

use concordia_shaders::{CompileRequest, ShaderCompiler, Stage as ShaderStage, Target};
use concordia_sparx::contract::{StackModule, Stacks, check_stacks, lint_module_source};
use concordia_sparx::format::AttrType;
use concordia_sparx::module::{
    BUILTIN_MODULES, BuiltinModule, ModuleDescriptor, Stage, builtin_module, read_module,
    write_module,
};
use concordia_sparx::{DiagnosticKind, VfxDiagnostic};

fn descriptor(module: &BuiltinModule) -> ModuleDescriptor {
    read_module(module.descriptor)
        .unwrap_or_else(|e| panic!("{} is a valid descriptor: {e:?}", module.name))
}

fn builtin(name: &str) -> ModuleDescriptor {
    descriptor(builtin_module(&format!("builtin:vfx-module/{name}")).expect("a built-in"))
}

/// A test module in `stages` reading and writing the given attributes.
fn test_module(
    stages: &[Stage],
    reads: &[(&str, AttrType)],
    writes: &[(&str, AttrType)],
) -> ModuleDescriptor {
    let map =
        |attrs: &[(&str, AttrType)]| attrs.iter().map(|(n, t)| ((*n).to_owned(), *t)).collect();
    ModuleDescriptor {
        stages: stages.to_vec(),
        reads: map(reads),
        writes: map(writes),
        params: BTreeMap::new(),
        interfaces: Vec::new(),
        doc: "A test module.".to_owned(),
    }
}

fn stack<'a>(modules: &[(&'a str, &'a ModuleDescriptor)]) -> Vec<StackModule<'a>> {
    modules
        .iter()
        .map(|(reference, descriptor)| StackModule {
            reference,
            descriptor,
        })
        .collect()
}

fn check(
    spawn: &[(&str, &ModuleDescriptor)],
    update: &[(&str, &ModuleDescriptor)],
) -> Vec<VfxDiagnostic> {
    let (spawn, update) = (stack(spawn), stack(update));
    check_stacks(&Stacks {
        at: "/emitters/embers",
        spawn: &spawn,
        update: &update,
        defaults: &BTreeMap::new(),
    })
}

#[test]
fn descriptor_roundtrips_canonically() {
    assert_eq!(BUILTIN_MODULES.len(), 5);
    for module in BUILTIN_MODULES {
        let parsed = descriptor(module);
        let text = write_module(&parsed).expect("writes");
        insta::assert_snapshot!(format!("module_{}", module.name), text);
        assert_eq!(
            text, module.descriptor,
            "{}.vfxmod.ron is stored canonically",
            module.name
        );
        assert_eq!(read_module(&text).expect("reads back"), parsed);
    }
}

#[test]
fn read_before_write_is_an_error_naming_both_modules() {
    let reader = test_module(&[Stage::Update], &[("heat", AttrType::F32)], &[]);
    let writer = test_module(&[Stage::Update], &[], &[("heat", AttrType::F32)]);
    let problems = check(&[], &[("asset:cool", &reader), ("asset:heat_up", &writer)]);
    assert_eq!(problems.len(), 1, "{problems:?}");
    let problem = &problems[0];
    assert_eq!(problem.kind, DiagnosticKind::Contract);
    assert_eq!(problem.path, "/emitters/embers/update_stack/0");
    assert!(
        problem.message.contains("asset:cool"),
        "{}",
        problem.message
    );
    assert!(
        problem.message.contains("asset:heat_up"),
        "{}",
        problem.message
    );
    assert!(problem.message.contains("heat"), "{}", problem.message);

    // Written earlier, in the Spawn stack, is fine; so is a built-in default.
    let spawn_writer = test_module(&[Stage::Spawn], &[], &[("heat", AttrType::F32)]);
    assert!(
        check(
            &[("asset:heat_up", &spawn_writer)],
            &[("asset:cool", &reader)]
        )
        .is_empty()
    );
    let lifetime = builtin("init_lifetime");
    let colour = builtin("color_over_life");
    assert!(
        check(
            &[("builtin:vfx-module/init_lifetime", &lifetime)],
            &[("builtin:vfx-module/color_over_life", &colour)]
        )
        .is_empty()
    );
    // An optional built-in with no writer and no default is an error too.
    let weighed = test_module(&[Stage::Update], &[("mass", AttrType::F32)], &[]);
    let unwritten = check(&[], &[("asset:weighed", &weighed)]);
    assert_eq!(unwritten.len(), 1, "mass has no writer: {unwritten:?}");
    assert!(unwritten[0].message.contains("mass"));
}

#[test]
fn spawn_only_module_in_update_stack_is_an_error() {
    let sphere = builtin("spawn_sphere");
    let problems = check(&[], &[("builtin:vfx-module/spawn_sphere", &sphere)]);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].kind, DiagnosticKind::Contract);
    assert_eq!(problems[0].path, "/emitters/embers/update_stack/0");
    assert!(
        problems[0]
            .message
            .contains("builtin:vfx-module/spawn_sphere")
    );
    assert!(problems[0].message.contains("Spawn"));
    assert!(check(&[("builtin:vfx-module/spawn_sphere", &sphere)], &[]).is_empty());
}

#[test]
fn type_conflict_between_modules_is_an_error() {
    let float = test_module(&[Stage::Spawn], &[], &[("heat", AttrType::F32)]);
    let vector = test_module(&[Stage::Update], &[("heat", AttrType::Float3)], &[]);
    let problems = check(&[("asset:warm", &float)], &[("asset:glow", &vector)]);
    assert_eq!(problems.len(), 1, "{problems:?}");
    let problem = &problems[0];
    assert_eq!(problem.kind, DiagnosticKind::Contract);
    assert_eq!(problem.path, "/emitters/embers/update_stack/0");
    assert!(
        problem.message.contains("asset:warm"),
        "{}",
        problem.message
    );
    assert!(
        problem.message.contains("asset:glow"),
        "{}",
        problem.message
    );

    // A module disagreeing with a built-in attribute's type is an error too.
    let flat = test_module(&[Stage::Spawn], &[], &[("velocity", AttrType::F32)]);
    assert_eq!(check(&[("asset:flat", &flat)], &[]).len(), 1);
}

#[test]
fn module_source_lint_rejects_static_and_resources() {
    let source = "\
// static in a comment is fine, as is \"Texture2D\" in a string.
static float counter;
RWStructuredBuffer<float> sneaky;
void bad(in BadReads r, inout BadWrites w, BadParams p, SparxCtx ctx)
{
    static uint calls = 0;
    Texture2D local;
    w.heat = r.heat;
}
";
    let problems = lint_module_source("assets/vfx/modules/bad.slang", source);
    let lines: Vec<_> = problems.iter().map(|p| p.message.clone()).collect();
    assert!(problems.iter().all(|p| p.kind == DiagnosticKind::Contract));
    for expected in [
        "bad.slang:2: `static`",
        "bad.slang:2: a module may not declare globals",
        "bad.slang:3: `RWStructuredBuffer`",
        "bad.slang:3: a module may not declare globals",
        "bad.slang:6: `static`",
        "bad.slang:7: `Texture2D`",
    ] {
        assert!(
            lines.iter().any(|l| l.contains(expected)),
            "{expected} in {lines:#?}"
        );
    }
    assert_eq!(problems.len(), 6, "{lines:#?}");
    for module in BUILTIN_MODULES {
        let problems = lint_module_source(&module.source_path(), module.source);
        assert!(problems.is_empty(), "{}: {problems:?}", module.name);
    }
}

#[test]
fn builtin_module_docs_are_present() {
    for module in BUILTIN_MODULES {
        let d = descriptor(module);
        assert!(!d.doc.trim().is_empty(), "{} has a doc", module.name);
        assert!(!d.stages.is_empty(), "{} runs somewhere", module.name);
        for (name, param) in &d.params {
            assert!(
                !param.doc.trim().is_empty(),
                "{}.{name} is documented",
                module.name
            );
            assert_eq!(
                param.default.ty(),
                param.ty,
                "{}.{name}'s default has its type",
                module.name
            );
        }
        let signature = format!(
            "void {}(in {n}Reads r, inout {n}Writes w, {n}Params p, SparxCtx ctx)",
            module.name,
            n = pascal(module.name)
        );
        assert!(
            module.source.contains(&signature),
            "{} has the generated signature",
            module.name
        );
    }
}

#[test]
fn every_builtin_module_compiles_alone() {
    let compiler = concordia_testkit::shaders::shader_compiler();
    let dir = std::env::temp_dir().join(format!("concordia-sparx-modules-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    for module in BUILTIN_MODULES {
        let path = dir.join(format!("{}.slang", module.name));
        std::fs::write(&path, harness(module)).expect("writes the harness");
        for target in [Target::Msl, Target::SpirV] {
            let request = CompileRequest {
                path: path.clone(),
                entry: "sparx_test_kernel".to_owned(),
                stage: ShaderStage::Compute,
                target,
                defines: BTreeMap::new(),
                include_dirs: vec![concordia_shaders::builtin_dir()],
            };
            if let Err(e) = compiler.compile(&request) {
                panic!("{} for {target:?}: {e}", module.name);
            }
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// `spawn_sphere` as `SpawnSphere`.
fn pascal(name: &str) -> String {
    name.split('_')
        .map(|w| {
            let mut c = w.chars();
            c.next().map_or(String::new(), |f| {
                f.to_ascii_uppercase().to_string() + c.as_str()
            })
        })
        .collect()
}

fn fields(m: &BTreeMap<String, AttrType>) -> Vec<(&String, AttrType)> {
    m.iter().map(|(k, t)| (k, *t)).collect()
}

fn slang_type(ty: AttrType) -> &'static str {
    match ty {
        AttrType::F32 => "float",
        AttrType::Float2 => "float2",
        AttrType::Float3 => "float3",
        AttrType::Float4 => "float4",
        AttrType::U32 => "uint",
        AttrType::I32 => "int",
    }
}

fn slang_struct(name: &str, fields: &[(&String, AttrType)]) -> String {
    let mut text = format!("struct {name}\n{{\n    uint sparx_pad;\n");
    for (field, ty) in fields {
        text += &format!("    {} {field};\n", slang_type(*ty));
    }
    text + "};\n"
}

/// A minimal stand-in for 11.4's generated kernel: the module's structs, a stub `SparxCtx`, the
/// module and a compute entry point that calls it once.
fn harness(module: &BuiltinModule) -> String {
    let d = descriptor(module);
    let n = pascal(module.name);
    let params: Vec<_> = d.params.iter().map(|(k, p)| (k, p.ty)).collect();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join(module.source_path());
    let mut text = String::from(
        "struct SparxCtx\n{\n    float dt;\n    float emitter_age;\n    uint seed;\n};\n\
         float sparx_random(SparxCtx ctx, uint stream)\n{\n    uint h = ctx.seed * 747796405u + stream * 2891336453u;\n    \
         h = ((h >> ((h >> 28u) + 4u)) ^ h) * 277803737u;\n    return float((h >> 22u) ^ h) / 4294967296.0;\n}\n",
    );
    text += &slang_struct(&format!("{n}Reads"), &fields(&d.reads));
    text += &slang_struct(&format!("{n}Writes"), &fields(&d.writes));
    text += &slang_struct(&format!("{n}Params"), &params);
    text += &format!("#line 1 \"{}\"\n{}", forward(&source), module.source);
    text += &format!(
        "#line 1 \"sparx-harness\"\nRWStructuredBuffer<float> sparx_out;\n\
         [shader(\"compute\")]\n[numthreads(64, 1, 1)]\n\
         void sparx_test_kernel(uint3 id : SV_DispatchThreadID)\n{{\n    \
         SparxCtx ctx = {{ 0.016, 0.0, id.x }};\n    {n}Reads r = {{}};\n    {n}Writes w = {{}};\n    \
         {n}Params p = {{}};\n    {}(r, w, p, ctx);\n    sparx_out[id.x] = float(w.sparx_pad);\n}}\n",
        module.name
    );
    text
}

fn forward(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}
