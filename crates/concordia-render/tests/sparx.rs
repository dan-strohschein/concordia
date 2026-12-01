//! `concordia-render::sparx`: Sparx's generated kernels compile through the engine's shader
//! compiler and cache, and their errors keep the module's file and line (M11 11.4).

use concordia_render::sparx::SparxKernelCompiler;
use concordia_sparx::codegen::{
    EmitterSource, KernelInputs, KernelStore, KernelTarget, ModuleCode, assemble, compile_kernels,
    layout_for,
};
use concordia_sparx::module::read_module;
use concordia_sparx::{DiagnosticKind, read_effect};

const EFFECT: &str = r#"Effect(version: 1, emitters: { "puff": (capacity: 64,
    bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)),
    spawn_stack: [(module: "builtin:vfx-module/spawn_sphere"), (module: "builtin:vfx-module/init_lifetime")],
    update_stack: [(module: "builtin:vfx-module/gravity"), (module: "asset:nudge"), (module: "builtin:vfx-module/kill_by_age")]) })"#;

const NUDGE: &str = r#"ModuleDescriptor(
    doc: "Nudges velocity.",
    interfaces: [],
    params: {},
    reads: {
        "velocity": Float3,
    },
    stages: [
        Update,
    ],
    writes: {
        "velocity": Float3,
    },
)"#;

fn kernels(nudge_body: &str) -> concordia_sparx::codegen::GeneratedKernels {
    let effect = read_effect(EFFECT).expect("a valid effect");
    let nudge = ModuleCode {
        name: "nudge".to_owned(),
        file: "assets/vfx/modules/nudge.slang".to_owned(),
        descriptor: read_module(NUDGE).expect("a valid descriptor"),
        source: format!(
            "void nudge(in NudgeReads r, inout NudgeWrites w, NudgeParams p, SparxCtx ctx)\n{{\n{nudge_body}\n}}\n"
        ),
    };
    let inputs = KernelInputs::builtins().with_module("asset:nudge", nudge);
    let source = EmitterSource {
        effect_path: "assets/vfx/puff.vfx.ron",
        effect: &effect,
        emitter: "puff",
    };
    let layout = layout_for(&source, &inputs).expect("a layout");
    assemble(&source, &layout, &inputs).expect("generated")
}

#[test]
fn generated_kernels_compile_through_the_engine_adapter() {
    let compiler = SparxKernelCompiler::new(concordia_testkit::shaders::shader_compiler());
    let dir = tempfile::tempdir().unwrap();
    let store = KernelStore::new(dir.path().to_path_buf());
    let kernels = kernels("    w.velocity = r.velocity * 0.5;");
    for target in [KernelTarget::Msl, KernelTarget::SpirV] {
        let compiled = compile_kernels(&kernels, target, &store, &compiler)
            .unwrap_or_else(|e| panic!("{target:?}: {e:#?}"));
        assert_eq!(compiled.spawn.entry, "sparx_spawn");
        assert_eq!(compiled.update.entry, "sparx_update");
        assert_eq!(
            compiled.update.reflection.threads_per_group,
            Some([64, 1, 1])
        );
    }
}

#[test]
fn kernel_errors_keep_the_module_file_and_line() {
    let compiler = SparxKernelCompiler::new(concordia_testkit::shaders::shader_compiler());
    let dir = tempfile::tempdir().unwrap();
    let store = KernelStore::new(dir.path().to_path_buf());
    // The function's line 3 (its body's first line) names an undefined variable.
    let kernels = kernels("    w.velocity = r.velocity * no_such_factor;");
    for target in [KernelTarget::Msl, KernelTarget::SpirV] {
        let errors = compile_kernels(&kernels, target, &store, &compiler).expect_err("an error");
        let e = errors
            .iter()
            .find(|e| e.message.contains("nudge.slang"))
            .unwrap_or_else(|| panic!("{target:?}: {errors:#?}"));
        assert_eq!(e.kind, DiagnosticKind::Compile);
        assert_eq!(e.path, "/emitters/puff/update_stack/1");
        let site = e.compile.as_ref().unwrap();
        assert_eq!(site.module.as_deref(), Some("asset:nudge"));
        assert_eq!(site.file, "assets/vfx/modules/nudge.slang");
        assert_eq!(site.line, 3, "{target:?}: {e:?}");
    }
}

/// Every data interface's API compiles through the engine adapter (M11 11.10a): `scene_sdf`
/// imports `clipmap.slang` from this crate's shaders, which the adapter adds.
#[test]
fn interface_kernels_compile_through_the_engine_adapter() {
    let effect = read_effect(
        r#"Effect(version: 1, emitters: { "fountain": (capacity: 64,
        bounds: (min: (-1.0, -1.0, -1.0), max: (1.0, 1.0, 1.0)),
        spawn_stack: [(module: "builtin:vfx-module/init_lifetime"), (module: "builtin:vfx-module/inherit_velocity")],
        update_stack: [(module: "builtin:vfx-module/collide_depth"), (module: "builtin:vfx-module/collide_sdf"),
            (module: "builtin:vfx-module/color_over_life", args: { "end": Curve("0.0: (1.0, 1.0, 1.0, 1.0), 1.0: (0.0, 0.0, 0.0, 0.0)") })]) })"#,
    )
    .expect("a valid effect");
    let inputs = KernelInputs::builtins();
    let source = EmitterSource {
        effect_path: "assets/vfx/fountain.vfx.ron",
        effect: &effect,
        emitter: "fountain",
    };
    let layout = layout_for(&source, &inputs).expect("a layout");
    let kernels = assemble(&source, &layout, &inputs).expect("generated");
    assert_eq!(kernels.spawn.interfaces, ["transform"]);
    assert_eq!(
        kernels.update.interfaces,
        ["curve", "scene_depth", "scene_sdf"]
    );
    let compiler = SparxKernelCompiler::new(concordia_testkit::shaders::shader_compiler());
    let dir = tempfile::tempdir().unwrap();
    let store = KernelStore::new(dir.path().to_path_buf());
    for target in [KernelTarget::Msl, KernelTarget::SpirV] {
        compile_kernels(&kernels, target, &store, &compiler)
            .unwrap_or_else(|e| panic!("{target:?}: {e:#?}"));
    }
}
