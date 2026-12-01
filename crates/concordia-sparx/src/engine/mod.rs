//! The `vfx` engine module (`[vfx]` in `concordia.toml`; M11 11.5, ADR-0242): the `VfxEffect`
//! component, the `VfxBurst` signal, the presentation-only `VfxRuntime` written by
//! `vfx.triggers`, the particle clock, instance seeds, effect durations and extraction.
//! Nothing here touches the GPU or the world hash.

mod clock;
mod component;
mod duration;
mod extract;
mod params;
mod seed;
mod triggers;

use std::num::NonZeroU32;
use std::sync::Arc;

use concordia_api::{ApiError, Engine, EngineModule, PlaySetup};
use concordia_assets::Importer;
use concordia_reflect::{RegistryError, TypeRegistry};
use concordia_terra::{Phase, Schedule, SystemCtx, World, register_component, system};
use serde::{Deserialize, Serialize};

pub use clock::{FrameSteps, ParticleStep, VfxPlay};
pub use component::{EffectCull, PendingBurst, VfxBurst, VfxEffect, VfxRuntime};
pub use duration::{DurationError, EffectDuration, effect_duration};
pub use extract::EffectInstance;
pub use params::{check_effect_params, instance_inputs, resolve_params};
pub use seed::{fixed_seed, instance_seed};
pub use triggers::TRIGGERS;

/// `[vfx]`'s settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VfxSettings {
    /// The most particle steps one rendered frame simulates (older ones are skipped; default 4).
    pub max_catch_up_ticks: NonZeroU32,
}

impl Default for VfxSettings {
    fn default() -> Self {
        Self {
            max_catch_up_ticks: NonZeroU32::new(4).unwrap_or(NonZeroU32::MIN),
        }
    }
}

/// Registers the effect types: gameplay's `VfxEffect`, `VfxBurst` and `VfxRuntime`, and the
/// `.vfx.ron` (`Effect`) and `.vfxmod.ron` (`ModuleDescriptor`) document types for `schema.get`.
pub fn register_types(registry: &mut TypeRegistry) -> Result<(), RegistryError> {
    register_component::<VfxEffect>(registry)?;
    register_component::<VfxBurst>(registry)?;
    register_component::<VfxRuntime>(registry)?;
    registry.register::<crate::format::Effect>()?;
    registry.register::<crate::module::ModuleDescriptor>()?;
    Ok(())
}

/// The importers the module brings: `*.vfx.ron` effects and `*.vfxmod.ron` project modules.
pub fn importers() -> Vec<Arc<dyn Importer>> {
    vec![
        Arc::new(crate::EffectImporter::default()),
        Arc::new(crate::module_import::VfxModuleImporter),
    ]
}

/// A play world's setup: `VfxRuntime` registered presentation-only, `vfx.triggers` in the
/// Presentation phase and the session's [`VfxPlay`] clock as play state.
pub fn play_setup(settings: &VfxSettings, session_seed: u64, world: &mut World) -> PlaySetup {
    world.register_presentation::<VfxRuntime>();
    let play = VfxPlay::new(settings.max_catch_up_ticks);
    let mut triggers = triggers::Triggers::new(play.clone(), session_seed);
    let mut schedule = Schedule::new();
    schedule.add_in(
        Phase::Presentation,
        system(TRIGGERS, move |world: &mut World, ctx: &SystemCtx<'_>| {
            triggers.tick(world, ctx);
        }),
    );
    PlaySetup {
        schedule,
        state: Some(Box::new(play)),
    }
}

/// The `vfx` engine module. It adds no methods (`vfx.validate` and `vfx.stats` are 11.11's).
#[derive(Debug, Clone, Default)]
pub struct VfxModule {
    settings: VfxSettings,
}

impl VfxModule {
    /// The module with `settings`.
    pub fn new(settings: VfxSettings) -> Self {
        Self { settings }
    }

    /// Its settings.
    pub fn settings(&self) -> &VfxSettings {
        &self.settings
    }
}

impl EngineModule for VfxModule {
    fn name(&self) -> &'static str {
        "vfx"
    }

    fn register_types(&self, registry: &mut TypeRegistry) -> Result<(), RegistryError> {
        register_types(registry)
    }

    fn start_play_in(&self, engine: &mut Engine, world: &mut World) -> Result<PlaySetup, ApiError> {
        Ok(play_setup(&self.settings, engine.sim_seed(), world))
    }
}
