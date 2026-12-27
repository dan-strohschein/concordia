//! `ClothModule`: the `[cloth]` engine module.

use concordia_api::{
    ApiError, DebugGeometry, Engine, EngineModule, MethodInfo, PlaySetup, WorldSel,
};
use concordia_reflect::{RegistryError, TypeRegistry};
use std::sync::Arc;

use concordia_rhi::DeviceFactory;
use concordia_shaders::ShaderCompiler;
use concordia_terra::{World, register_component};
use serde::{Deserialize, Serialize};

use crate::{
    Backend, ClothCreate, ClothInspect, ClothProxies, ClothSetMap, ClothStatus, ClothWind,
    WornGarment,
};

/// Cloth's engine-lifetime state: the solvers and the editor's brush view.
pub(crate) struct EngineState {
    pub(crate) solvers: crate::play::Solvers,
    pub(crate) brush: Option<crate::paint::BrushView>,
}

/// Where garments are solved in play (`[cloth] backend`).
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BackendChoice {
    /// The GPU when one builds, else the CPU.
    #[default]
    auto,
    /// The CPU reference.
    cpu,
    /// The GPU (the CPU, logged, when there is none).
    gpu,
}

/// `[cloth]`'s play settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClothSettings {
    /// Where garments are solved.
    pub backend: BackendChoice,
    /// Whether garments are solved in play at all (off: they are drawn skinned).
    pub simulate: bool,
}

impl Default for ClothSettings {
    fn default() -> Self {
        Self {
            backend: BackendChoice::auto,
            simulate: true,
        }
    }
}

/// Serves `cloth.*` and solves worn garments in play; enabled by `[cloth]` (needs `[assets]`;
/// garments follow poses from `[anim]` and meet bodies from `[physics]`).
#[derive(Clone, Default)]
pub struct ClothModule {
    settings: ClothSettings,
    device: Option<DeviceFactory>,
    compiler: Option<Arc<dyn ShaderCompiler>>,
}

impl std::fmt::Debug for ClothModule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClothModule")
            .field("settings", &self.settings)
            .field("device", &self.device.is_some())
            .field("compiler", &self.compiler.is_some())
            .finish()
    }
}

impl ClothModule {
    /// The module with `settings`, solving on GPUs from `device` (none: always the CPU).
    pub fn new(settings: ClothSettings, device: Option<DeviceFactory>) -> Self {
        Self {
            settings,
            device,
            compiler: None,
        }
    }

    /// The module compiling the GPU solver's kernels with `compiler` (none: always the CPU).
    pub fn with_shader_compiler(self, compiler: Arc<dyn ShaderCompiler>) -> Self {
        Self {
            compiler: Some(compiler),
            ..self
        }
    }
}

impl EngineModule for ClothModule {
    fn name(&self) -> &'static str {
        "cloth"
    }

    fn engine_state(&self) -> Option<Box<dyn std::any::Any + Send>> {
        Some(Box::new(EngineState {
            solvers: crate::play::Solvers::new(self.device.clone(), self.compiler.clone()),
            brush: None,
        }))
    }

    fn register_types(&self, registry: &mut TypeRegistry) -> Result<(), RegistryError> {
        register_component::<WornGarment>(registry)?;
        register_component::<ClothWind>(registry)?;
        register_component::<ClothStatus>(registry)
    }

    fn methods(&self) -> Vec<MethodInfo> {
        vec![
            MethodInfo::of::<ClothCreate>(),
            MethodInfo::of::<ClothInspect>(),
            MethodInfo::of::<ClothSetMap>(),
            MethodInfo::of::<ClothProxies>(),
            MethodInfo::of::<crate::ClothVertices>(),
            MethodInfo::of::<crate::ClothPaint>(),
            MethodInfo::of::<crate::ClothBrush>(),
        ]
    }

    /// Loads every garment the play world's wearers name, then schedules `cloth.step`.
    fn start_play_in(&self, engine: &mut Engine, world: &mut World) -> Result<PlaySetup, ApiError> {
        if !self.settings.simulate {
            return Ok(PlaySetup::default());
        }
        let library = crate::play::load(engine, world);
        // A device is made only for a play world that wears a garment.
        let backend = match (library.is_empty(), engine.state_mut::<EngineState>()) {
            (false, Some(s)) => s
                .solvers
                .backend(self.settings.backend)
                .map_err(|e| ApiError::new(concordia_api::ApiErrorKind::Internal, e.to_string()))?,
            _ => Backend::Cpu,
        };
        crate::play::setup(library, backend)
    }

    fn debug_layers(&self) -> Vec<&'static str> {
        crate::debug::LAYERS.to_vec()
    }

    fn debug_geometry(
        &self,
        engine: &Engine,
        world: WorldSel,
        layer: &str,
    ) -> Option<DebugGeometry> {
        crate::debug::geometry(engine, world, layer)
    }
}
