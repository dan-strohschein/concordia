//! Generated kernels into the DDC and through the shader compiler, diagnostics mapped back.

use std::path::{Path, PathBuf};

use concordia_core::ddc::Ddc;
use concordia_core::fs::{Visibility, write_atomically};
use concordia_shaders::{
    CompileRequest, Diagnostic, ShaderCompiler, ShaderError, ShaderModule, Stage as ShaderStage,
    Target,
};

use super::{GeneratedKernel, GeneratedKernels};
use crate::module::Stage;
use crate::validate::{CompileSite, VfxDiagnostic, pointer};

/// Where generated kernel sources live: `<ddc>/sparx-kernels/<kernel key>.slang`, content
/// addressed, so a human can read the kernel an emitter runs and deleting it is always safe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KernelStore {
    dir: PathBuf,
}

impl KernelStore {
    /// The store inside a project DDC.
    pub fn in_ddc(ddc: &Ddc) -> Self {
        Self::new(ddc.root().join("sparx-kernels"))
    }

    /// A store at `dir`.
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// The file of `kernel`.
    pub fn path(&self, kernel: &GeneratedKernel) -> PathBuf {
        self.dir.join(format!("{}.slang", kernel.key))
    }

    /// Writes `kernel` unless a kernel with its key is already stored (kernels with one key are
    /// interchangeable: they differ at most in the glue's file name).
    fn ensure(&self, kernel: &GeneratedKernel) -> std::io::Result<PathBuf> {
        let path = self.path(kernel);
        if !path.is_file() {
            std::fs::create_dir_all(&self.dir)?;
            write_atomically(&path, kernel.source.as_bytes(), Visibility::Default)?;
        }
        Ok(path)
    }
}

/// An emitter's compiled kernels for one target.
#[derive(Debug, Clone, PartialEq)]
pub struct CompiledKernels {
    /// The generated kernels' shared key.
    pub key: String,
    /// The target.
    pub target: Target,
    /// The Spawn kernel.
    pub spawn: ShaderModule,
    /// The Update kernel.
    pub update: ShaderModule,
}

/// Stores both kernels in `store` and compiles them for `target` through `compiler` (the
/// project's `CachedCompiler`, so an unchanged kernel never recompiles).
///
/// Every problem of both stages is returned as a `Compile` diagnostic naming the module (or the
/// glue, `<effect path>#<emitter>`), emitter, stage, file, line and column.
pub fn compile_kernels(
    kernels: &GeneratedKernels,
    target: Target,
    store: &KernelStore,
    compiler: &dyn ShaderCompiler,
) -> Result<CompiledKernels, Vec<VfxDiagnostic>> {
    let spawn = compile_one(kernels, &kernels.spawn, target, store, compiler);
    let update = compile_one(kernels, &kernels.update, target, store, compiler);
    match (spawn, update) {
        (Ok(spawn), Ok(update)) => Ok(CompiledKernels {
            key: kernels.key.clone(),
            target,
            spawn,
            update,
        }),
        (spawn, update) => Err([spawn.err(), update.err()]
            .into_iter()
            .flatten()
            .flatten()
            .collect()),
    }
}

fn compile_one(
    kernels: &GeneratedKernels,
    kernel: &GeneratedKernel,
    target: Target,
    store: &KernelStore,
    compiler: &dyn ShaderCompiler,
) -> Result<ShaderModule, Vec<VfxDiagnostic>> {
    let path = store.ensure(kernel).map_err(|e| {
        vec![site(
            kernels,
            kernel.stage,
            None,
            "",
            0,
            0,
            format!("writing {}: {e}", store.path(kernel).display()),
        )]
    })?;
    let request = CompileRequest {
        path,
        entry: kernel.entry.to_owned(),
        stage: ShaderStage::Compute,
        target,
        defines: kernels.defines.clone(),
        include_dirs: vec![concordia_shaders::builtin_dir()],
    };
    compiler
        .compile(&request)
        .map_err(|e| map_error(kernels, kernel, &e))
}

/// A shader error as `Compile` diagnostics: module files keep their names, everything else is
/// the glue.
fn map_error(
    kernels: &GeneratedKernels,
    kernel: &GeneratedKernel,
    error: &ShaderError,
) -> Vec<VfxDiagnostic> {
    match error {
        ShaderError::Compile { diagnostics, .. } => diagnostics
            .iter()
            .map(|d| map_diagnostic(kernels, kernel, d))
            .collect(),
        other => vec![site(
            kernels,
            kernel.stage,
            None,
            "",
            0,
            0,
            other.to_string(),
        )],
    }
}

fn map_diagnostic(
    kernels: &GeneratedKernels,
    kernel: &GeneratedKernel,
    d: &Diagnostic,
) -> VfxDiagnostic {
    let file = slashed(&d.file);
    match kernel.modules.iter().find(|m| m.file == file) {
        Some(m) => {
            let mut out = site(
                kernels,
                kernel.stage,
                Some(&m.reference),
                &format!("/{}/{}", kernel.stage.stack(), m.index),
                d.line,
                d.col,
                d.message.clone(),
            );
            out.message = format!("{file}:{}:{}: {}", d.line, d.col, d.message);
            if let Some(c) = &mut out.compile {
                c.file = file;
            }
            out
        }
        None => site(
            kernels,
            kernel.stage,
            None,
            "",
            d.line,
            d.col,
            d.message.clone(),
        ),
    }
}

/// A `Compile` diagnostic at `path` under the emitter, reported in the glue unless the caller
/// names the module's file.
fn site(
    kernels: &GeneratedKernels,
    stage: Stage,
    module: Option<&str>,
    path: &str,
    line: u32,
    col: u32,
    message: String,
) -> VfxDiagnostic {
    let file = kernels.glue_file();
    let mut d = VfxDiagnostic::compile(
        format!("{}{path}", pointer(&["emitters", &kernels.emitter])),
        format!("{file}:{line}:{col}: {message}"),
    );
    d.compile = Some(CompileSite {
        module: module.map(str::to_owned),
        emitter: kernels.emitter.clone(),
        stage,
        file,
        line,
        col,
    });
    d
}

fn slashed(path: &Path) -> String {
    path.display().to_string().replace('\\', "/")
}
