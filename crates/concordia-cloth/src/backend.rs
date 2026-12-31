//! Choosing where cloth is solved: the CPU reference or the GPU (M8 8.8b), like the path tracer.

#[cfg(feature = "gpu")]
use std::sync::Arc;

use concordia_core::math::Vec3;
#[cfg(feature = "gpu")]
use concordia_rhi::Device;
#[cfg(feature = "gpu")]
use concordia_shaders::ShaderCompiler;

#[cfg(feature = "gpu")]
use crate::gpu::{GpuCloth, GpuSolver};
use crate::{Cloth, ClothError, ClothState, SolverSettings, Surroundings};

/// Where a cloth is solved.
#[derive(Debug, Clone)]
pub enum Backend {
    /// The CPU reference (always available).
    Cpu,
    /// A GPU.
    #[cfg(feature = "gpu")]
    Gpu(Arc<GpuSolver>),
}

impl Backend {
    /// The GPU on `device` when there is one and the solver builds there, else the CPU.
    #[cfg(feature = "gpu")]
    pub fn auto(device: Option<(Arc<dyn Device>, &dyn ShaderCompiler)>) -> Self {
        device
            .and_then(|(device, compiler)| GpuSolver::new(device, compiler).ok())
            .map_or(Self::Cpu, |gpu| Self::Gpu(Arc::new(gpu)))
    }

    /// Readies `cloth` to be solved here (on a GPU, its constraints are uploaded once).
    pub fn prepare(&self, cloth: Cloth) -> Result<Simulation, ClothError> {
        let on = match self {
            Self::Cpu => On::Cpu(Box::new(cloth)),
            #[cfg(feature = "gpu")]
            Self::Gpu(gpu) => On::Gpu(Box::new(gpu.upload(cloth)?)),
        };
        Ok(Simulation(on))
    }
}

/// A cloth ready to step on one backend.
#[derive(Debug)]
pub struct Simulation(On);

#[derive(Debug)]
enum On {
    Cpu(Box<Cloth>),
    #[cfg(feature = "gpu")]
    Gpu(Box<GpuCloth>),
}

impl Simulation {
    /// The cloth's constraints.
    pub fn cloth(&self) -> &Cloth {
        match &self.0 {
            On::Cpu(cloth) => cloth,
            #[cfg(feature = "gpu")]
            On::Gpu(gpu) => gpu.cloth(),
        }
    }

    /// Runs on a GPU.
    pub fn on_gpu(&self) -> bool {
        match &self.0 {
            On::Cpu(_) => false,
            #[cfg(feature = "gpu")]
            On::Gpu(_) => true,
        }
    }

    /// The GPU time of the last step (ms); `None` on the CPU, before a step, or when the device
    /// can't measure it.
    pub fn gpu_ms(&self) -> Option<f32> {
        match &self.0 {
            On::Cpu(_) => None,
            #[cfg(feature = "gpu")]
            On::Gpu(gpu) => gpu.gpu_ms(),
        }
    }

    /// Advances `state` by `dt` while the skin moves to `skinned` ([`Cloth::step`]).
    pub fn step(
        &self,
        state: &mut ClothState,
        skinned: &[Vec3],
        dt: f32,
        settings: &SolverSettings,
    ) -> Result<(), ClothError> {
        self.step_in(state, skinned, dt, settings, &Surroundings::default())
    }

    /// Advances `state` by `dt` among `around` ([`Cloth::step_in`]).
    pub fn step_in(
        &self,
        state: &mut ClothState,
        skinned: &[Vec3],
        dt: f32,
        settings: &SolverSettings,
        around: &Surroundings,
    ) -> Result<(), ClothError> {
        match &self.0 {
            On::Cpu(cloth) => cloth.step_in(state, skinned, dt, settings, around),
            #[cfg(feature = "gpu")]
            On::Gpu(gpu) => gpu.step_in(state, skinned, dt, settings, around),
        }
    }
}
