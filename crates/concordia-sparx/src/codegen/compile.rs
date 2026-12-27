//! Generated kernels into the DDC and through a [`KernelCompiler`], diagnostics mapped back.

use std::collections::BTreeMap;
use std::path::PathBuf;

use concordia_core::ddc::Ddc;
use concordia_core::fs::{Visibility, write_atomically};

use super::{GeneratedKernel, GeneratedKernels};
use crate::module::Stage;
use crate::validate::{CompileSite, VfxDiagnostic, pointer};

/// The shading language a kernel is compiled to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum KernelTarget {
    /// Metal Shading Language.
    Msl,
    /// SPIR-V (Vulkan).
    SpirV,
}

/// One generated kernel to compile: a `.slang` file, its compute entry point, stage and target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KernelRequest {
    /// The stored source file.
    pub path: PathBuf,
    /// The compute entry point (`sparx_spawn`, `sparx_update`).
    pub entry: String,
    /// The kernel's stage.
    pub stage: Stage,
    /// The target.
    pub target: KernelTarget,
    /// Preprocessor defines.
    pub defines: BTreeMap<String, String>,
}

/// One compiler message at its source position (`#line` positions: a module's file or the glue).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KernelError {
    /// The file as the compiler reports it (`0` line and column when unknown).
    pub file: String,
    /// 1-based line.
    pub line: u32,
    /// 1-based column.
    pub col: u32,
    /// The message.
    pub message: String,
}

/// Compiles generated kernels; the engine's adapter over its shader compiler (and cache) is
/// `concordia-render::sparx`, so this crate never depends on a shader toolchain or the RHI.
pub trait KernelCompiler: Send + Sync {
    /// What a successful compile gives (the engine's shader module).
    type Module;

    /// Compiles one kernel, or every error the compiler reported.
    fn compile_kernel(&self, request: &KernelRequest) -> Result<Self::Module, Vec<KernelError>>;
}

/// A compiler whose modules are thrown away: only whether kernels compile, and their errors
/// (`vfx.validate` and the `vfx` module's reloads, which need no GPU objects).
#[derive(Debug)]
pub struct CheckOnly<C>(pub C);

impl<C: KernelCompiler> KernelCompiler for CheckOnly<C> {
    type Module = ();

    fn compile_kernel(&self, request: &KernelRequest) -> Result<(), Vec<KernelError>> {
        self.0.compile_kernel(request).map(|_| ())
    }
}

/// Where generated kernel sources live: `<ddc>/sparx-kernels/<kernel key>.slang`, content
/// addressed, so a human can read the kernel an emitter runs and deleting it is always safe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KernelStore {
    dir: PathBuf,
}

impl KernelStore {
    /// The store inside a project DDC.
    pub fn in_ddc(ddc: &Ddc) -> Self {
        Self::in_ddc_root(ddc.root())
    }

    /// The store inside the project DDC rooted at `root` (where the DDC need not exist yet).
    pub fn in_ddc_root(root: &std::path::Path) -> Self {
        Self::new(root.join("sparx-kernels"))
    }

    /// A store at `dir`.
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Its folder.
    pub fn dir(&self) -> &std::path::Path {
        &self.dir
    }

    /// The file of `kernel`.
    pub fn path(&self, kernel: &GeneratedKernel) -> PathBuf {
        self.dir.join(format!("{}.slang", kernel.key))
    }

    /// Writes `kernel` unless a kernel with its key is already stored (kernels with one key are
    /// interchangeable: they differ at most in the glue's file name).
    pub fn ensure(&self, kernel: &GeneratedKernel) -> std::io::Result<PathBuf> {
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
pub struct CompiledKernels<M> {
    /// The generated kernels' shared key.
    pub key: String,
    /// The target.
    pub target: KernelTarget,
    /// The Spawn kernel.
    pub spawn: M,
    /// The Update kernel.
    pub update: M,
}

/// Stores both kernels in `store` and compiles them for `target` through `compiler` (the
/// engine's adapter over its cached shader compiler, so an unchanged kernel never recompiles).
///
/// Every problem of both stages is returned as a `Compile` diagnostic naming the module (or the
/// glue, `<effect path>#<emitter>`), emitter, stage, file, line and column.
pub fn compile_kernels<M>(
    kernels: &GeneratedKernels,
    target: KernelTarget,
    store: &KernelStore,
    compiler: &dyn KernelCompiler<Module = M>,
) -> Result<CompiledKernels<M>, Vec<VfxDiagnostic>> {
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

fn compile_one<M>(
    kernels: &GeneratedKernels,
    kernel: &GeneratedKernel,
    target: KernelTarget,
    store: &KernelStore,
    compiler: &dyn KernelCompiler<Module = M>,
) -> Result<M, Vec<VfxDiagnostic>> {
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
    let request = KernelRequest {
        path,
        entry: kernel.entry.to_owned(),
        stage: kernel.stage,
        target,
        defines: kernels.defines.clone(),
    };
    compiler.compile_kernel(&request).map_err(|errors| {
        errors
            .iter()
            .map(|e| map_error(kernels, kernel, e))
            .collect()
    })
}

/// A compiler error as a `Compile` diagnostic: module files keep their names, anything else
/// (the glue, or no position at all) is reported in the glue.
fn map_error(
    kernels: &GeneratedKernels,
    kernel: &GeneratedKernel,
    e: &KernelError,
) -> VfxDiagnostic {
    let file = e.file.replace('\\', "/");
    match kernel.modules.iter().find(|m| m.file == file) {
        Some(m) => {
            let mut out = site(
                kernels,
                kernel.stage,
                Some(&m.reference),
                &format!("/{}/{}", kernel.stage.stack(), m.index),
                e.line,
                e.col,
                e.message.clone(),
            );
            out.message = format!("{file}:{}:{}: {}", e.line, e.col, e.message);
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
            e.line,
            e.col,
            e.message.clone(),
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
