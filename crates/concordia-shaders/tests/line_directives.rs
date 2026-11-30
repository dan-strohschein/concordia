//! Generated kernels report errors at the module's own file and line (M11 11.0, spike 1).
//!
//! Sparx's codegen (11.4) concatenates module functions into one kernel; `#line` directives
//! are what make `slangc` name the module file, on MSL and SPIR-V alike.

mod common;

use std::path::{Path, PathBuf};

use common::{fixtures, request, toolchain};
use concordia_shaders::{Diagnostic, ShaderCompiler, ShaderError, SlangcCompiler, Stage, Target};

/// The kernel that calls both modules, appended after their bodies.
const KERNEL: &str = "\
RWStructuredBuffer<float> out_buffer;
[shader(\"compute\")]
[numthreads(1, 1, 1)]
void sparx_kernel() { out_buffer[0] = module_a(1.0) + module_b(2.0); }
";

/// Line of the deliberate type error in each module fixture.
const MODULE_A_ERROR_LINE: u32 = 5;
const MODULE_B_ERROR_LINE: u32 = 7;

fn module(name: &str) -> PathBuf {
    fixtures().join("line_directives").join(name)
}

/// A `#line` directive naming `path` (forward slashes, so no escapes are needed).
fn line_directive(line: usize, path: &Path) -> String {
    format!(
        "#line {line} \"{}\"\n",
        path.display().to_string().replace('\\', "/")
    )
}

/// Concatenates the modules and the kernel, with or without `#line` directives.
fn generate(generated: &Path, with_line_directives: bool) -> String {
    let mut text = String::new();
    for name in ["module_a.slang", "module_b.slang"] {
        let path = module(name);
        if with_line_directives {
            text += &line_directive(1, &path);
        }
        text += &std::fs::read_to_string(&path).unwrap();
    }
    if with_line_directives {
        let next = text.lines().count() + 2;
        text += &line_directive(next, generated);
    }
    text + KERNEL
}

/// Writes the generated kernel to a fresh directory and compiles it for `target`.
fn compile_generated(target: Target, with_line_directives: bool, tag: &str) -> Vec<Diagnostic> {
    let dir = std::env::temp_dir().join(format!(
        "concordia-line-directives-{}-{tag}-{target:?}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let generated = dir.join("sparx_kernel.slang");
    std::fs::write(&generated, generate(&generated, with_line_directives)).unwrap();
    let mut req = request("unused", "sparx_kernel", Stage::Compute, target);
    req.path = generated;
    let err = SlangcCompiler::new(toolchain()).compile(&req).unwrap_err();
    std::fs::remove_dir_all(&dir).unwrap();
    let ShaderError::Compile { diagnostics, .. } = err else {
        panic!("expected Compile, got {err}")
    };
    diagnostics
}

/// The diagnostic whose message mentions `needle`.
fn diagnostic<'a>(diagnostics: &'a [Diagnostic], needle: &str) -> &'a Diagnostic {
    diagnostics
        .iter()
        .find(|d| d.message.contains("type mismatch") && d.file.to_string_lossy().contains(needle))
        .unwrap_or_else(|| panic!("no type mismatch in {needle}: {diagnostics:#?}"))
}

#[test]
fn generated_kernel_errors_name_the_module_file_and_line() {
    for target in [Target::Msl, Target::SpirV] {
        let diagnostics = compile_generated(target, true, "with-line");
        assert_eq!(diagnostics.len(), 2, "{target:?}: {diagnostics:#?}");
        let a = diagnostic(&diagnostics, "module_a.slang");
        assert_eq!(a.file, module("module_a.slang"), "{target:?}: {a:?}");
        assert_eq!(a.line, MODULE_A_ERROR_LINE, "{target:?}: {a:?}");
        let b = diagnostic(&diagnostics, "module_b.slang");
        assert_eq!(b.file, module("module_b.slang"), "{target:?}: {b:?}");
        assert_eq!(b.line, MODULE_B_ERROR_LINE, "{target:?}: {b:?}");
    }
}

#[test]
fn without_line_directives_errors_point_into_the_generated_file() {
    let module_a_lines = std::fs::read_to_string(module("module_a.slang"))
        .unwrap()
        .lines()
        .count() as u32;
    for target in [Target::Msl, Target::SpirV] {
        let diagnostics = compile_generated(target, false, "without-line");
        assert_eq!(diagnostics.len(), 2, "{target:?}: {diagnostics:#?}");
        assert!(
            diagnostics
                .iter()
                .all(|d| d.file.ends_with("sparx_kernel.slang")),
            "{target:?}: {diagnostics:#?}"
        );
        let lines: Vec<u32> = diagnostics.iter().map(|d| d.line).collect();
        assert_eq!(
            lines,
            [MODULE_A_ERROR_LINE, module_a_lines + MODULE_B_ERROR_LINE],
            "{target:?}: {diagnostics:#?}"
        );
    }
}
