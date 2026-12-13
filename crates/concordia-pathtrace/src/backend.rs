//! Choosing where to trace: the GPU by default, the CPU as the fallback (ADR-0101).

use std::sync::Arc;

use concordia_rhi::Device;
use concordia_shaders::ShaderCompiler;

use crate::cpu::{HdrImage, Settings, render_cpu};
use crate::gpu::GpuTracer;
use crate::{PathTraceError, Scene};

/// Where a render runs.
#[derive(Debug, Clone)]
pub enum Backend {
    /// The CPU (always available).
    Cpu,
    /// A GPU.
    Gpu(Arc<GpuTracer>),
}

impl Backend {
    /// The GPU on `device` when there is one and the tracer builds there, else the CPU.
    pub fn auto(device: Option<(Arc<dyn Device>, Arc<dyn ShaderCompiler>)>) -> Self {
        device
            .and_then(|(device, compiler)| GpuTracer::new(device, compiler).ok())
            .map_or(Self::Cpu, |gpu| Self::Gpu(Arc::new(gpu)))
    }
}

/// Renders `scene` on `backend`. A scene whose materials read the scene behind them (M21 21.15)
/// renders on the CPU: only it traces what is behind a surface (the GPU kernel can't recurse); so
/// does one with height fog or a solid background (M21 21.44: the kernel has neither).
pub fn render(
    scene: &Scene,
    settings: &Settings,
    backend: &Backend,
) -> Result<HdrImage, PathTraceError> {
    match backend {
        Backend::Gpu(gpu) if !scene.reads_scene() && !scene.needs_cpu_view_terms() => {
            gpu.render(scene, settings)
        }
        Backend::Gpu(_) | Backend::Cpu => render_cpu(scene, settings),
    }
}
