//! Sparx on the GPU (M11; ADR-0240, ADR-0241). `concordia-sparx` generates kernels without a
//! shader toolchain; this module is the engine's side: [`SparxKernelCompiler`], which compiles
//! generated kernels through `concordia-shaders` (and its cache), the pools ([`pool`]), the
//! simulation passes ([`sim`], 11.6) and data interface bindings ([`bind`], 11.10b). Sorting
//! and sprites are 11.8's, ribbons ([`ribbon`]) 11.9's,
//! particle shadows ([`shadow`]) M10 10.3b's.

pub mod bind;
#[cfg(test)]
mod bind_tests;
pub mod draw;
pub(crate) mod effects;
pub mod pool;
pub mod ribbon;
#[cfg(test)]
mod ribbon_tests;
pub mod shadow;
pub mod sim;
pub mod sort;
#[cfg(test)]
mod sourced_tests;
pub mod telemetry;
#[cfg(test)]
mod tests;

pub use crate::forward_pass::REPLAY_PASS;
pub use bind::{InterfaceBinder, InterfaceResources};
pub use effects::{DRAW_SPAN, SORT_PASS, SpriteDraws};
pub use sim::{
    DefinitionId, FrameInput, SIMULATE_PASS, SimFrame, SimInstance, SparxInitPush, SparxSim,
    SparxSimPush, add_simulate_pass,
};
pub use telemetry::SparxTelemetry;

use concordia_shaders::{
    CompileRequest, ShaderCompiler, ShaderError, ShaderModule, Stage as ShaderStage, Target,
};
use concordia_sparx::codegen::{KernelCompiler, KernelError, KernelRequest, KernelTarget};

/// Sparx's [`KernelCompiler`] over a [`ShaderCompiler`] (in the engine, the project's
/// `CachedCompiler`, so an unchanged kernel never recompiles).
#[derive(Debug)]
pub struct SparxKernelCompiler<C> {
    compiler: C,
}

impl<C: ShaderCompiler> SparxKernelCompiler<C> {
    /// Compiles with `compiler`.
    pub fn new(compiler: C) -> Self {
        Self { compiler }
    }

    /// The wrapped compiler.
    pub fn inner(&self) -> &C {
        &self.compiler
    }
}

impl<C: ShaderCompiler> KernelCompiler for SparxKernelCompiler<C> {
    type Module = ShaderModule;

    fn compile_kernel(&self, kernel: &KernelRequest) -> Result<ShaderModule, Vec<KernelError>> {
        self.compiler
            .compile(&compile_request(kernel))
            .map_err(kernel_errors)
    }
}

/// The shader compile of a kernel: its compute entry point, with the engine's built-in modules
/// and this crate's shaders (the `scene_sdf` interface imports `clipmap.slang`, which walks
/// `concordia-bvh`'s trees).
fn compile_request(kernel: &KernelRequest) -> CompileRequest {
    CompileRequest {
        path: kernel.path.clone(),
        entry: kernel.entry.clone(),
        stage: ShaderStage::Compute,
        target: shader_target(kernel.target),
        defines: kernel.defines.clone(),
        include_dirs: vec![
            concordia_shaders::builtin_dir(),
            concordia_bvh::shader_dir(),
            crate::pipelines::shader_dir(),
        ],
    }
}

/// The shader requests of an emitter's two kernels for `target`, stored in `store` (the shader
/// inventory's, M19 19.2: the same requests `SparxKernelCompiler` makes).
pub fn kernel_requests(
    kernels: &concordia_sparx::codegen::GeneratedKernels,
    target: Target,
    store: &concordia_sparx::codegen::KernelStore,
) -> [CompileRequest; 2] {
    [&kernels.spawn, &kernels.update].map(|kernel| {
        compile_request(&KernelRequest {
            path: store.path(kernel),
            entry: kernel.entry.to_owned(),
            stage: kernel.stage,
            target: kernel_target(target),
            defines: kernels.defines.clone(),
        })
    })
}

/// The shader target of a kernel target.
pub fn shader_target(target: KernelTarget) -> Target {
    match target {
        KernelTarget::Msl => Target::Msl,
        KernelTarget::SpirV => Target::SpirV,
    }
}

/// The `vfx` module's kernel compiler over `compiler` (the project's, so validation, reloads and
/// the renderer share compiled kernels), targeting `backend`'s language.
pub fn vfx_compiler(
    compiler: std::sync::Arc<dyn ShaderCompiler>,
    backend: concordia_rhi::Backend,
) -> concordia_sparx::engine::VfxCompiler {
    concordia_sparx::engine::VfxCompiler {
        compiler: std::sync::Arc::new(concordia_sparx::codegen::CheckOnly(
            SparxKernelCompiler::new(compiler),
        )),
        target: kernel_target(Target::from(backend)),
    }
}

/// The kernel target of a shader target (a device's backend gives the latter).
pub fn kernel_target(target: Target) -> KernelTarget {
    match target {
        Target::Msl => KernelTarget::Msl,
        Target::SpirV => KernelTarget::SpirV,
    }
}

/// A shader error as kernel errors: each compiler diagnostic at its `#line` position, or one
/// error without a position (toolchain, IO, reflection).
fn kernel_errors(error: ShaderError) -> Vec<KernelError> {
    match error {
        ShaderError::Compile { diagnostics, .. } => diagnostics
            .into_iter()
            .map(|d| KernelError {
                file: d.file.display().to_string(),
                line: d.line,
                col: d.col,
                message: d.message,
            })
            .collect(),
        other => vec![KernelError {
            file: String::new(),
            line: 0,
            col: 0,
            message: other.to_string(),
        }],
    }
}
