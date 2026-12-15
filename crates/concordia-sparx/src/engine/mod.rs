//! The `vfx` engine module (`[vfx]` in `concordia.toml`; M11 11.5, ADR-0242): the `VfxEffect`
//! component, the `VfxBurst` signal, the presentation-only `VfxRuntime` written by
//! `vfx.triggers`, the particle clock, instance seeds, effect durations and extraction; and
//! (11.11) `vfx.validate` and kernel hot reload. Nothing here touches the GPU or the world hash.

mod clock;
mod component;
mod duration;
mod extract;
mod finish;
mod methods;
mod params;
mod reload;
mod seed;
mod stats;
mod telemetry;
mod triggers;

use std::collections::BTreeSet;
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex, MutexGuard};

use concordia_api::{ApiError, Engine, EngineModule, MethodInfo, PlaySetup, WorldSel};
use concordia_assets::{AssetDb, AssetRef, Importer, ScriptEffects};
use concordia_reflect::{RegistryError, TypeRegistry};
use concordia_terra::{Phase, Schedule, SystemCtx, World, register_component, system};
use serde::{Deserialize, Serialize};

use crate::interface::{InterfaceRegistry, Requirement};
use crate::validate::InterfaceEnv;

pub use clock::{FrameSteps, ParticleStep, VfxPlay};
pub use component::{
    EffectCull, EffectFinish, PendingBurst, VfxAge, VfxBurst, VfxEffect, VfxReset, VfxRuntime,
};
pub use duration::{DurationError, EffectDuration, effect_duration};
pub use extract::EffectInstance;
pub use finish::{EffectLibrary, FINISH, finishing_effects, warmup_seconds};
pub use methods::{EmitterReport, KernelKeys, VfxValidate, VfxValidateParams, VfxValidateResult};
pub use params::{check_effect_params, instance_inputs, resolve_params};
pub use reload::{
    EffectStatus, EmitterKernels, KernelGenerations, ReloadOutcome, Reloads, SyncInputs,
    VfxCompiler,
};
pub use seed::{fixed_seed, instance_seed};
pub use stats::{
    EmitterStats, InstanceStats, ParticleGpuTime, ReloadReport, VfxStats, VfxStatsParams,
    VfxStatsResult,
};
pub use telemetry::{DrawTiming, EmitterCounts, TelemetryFrame, VfxTelemetry};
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
    register_component::<VfxReset>(registry)?;
    register_component::<VfxRuntime>(registry)?;
    register_component::<VfxAge>(registry)?;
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
    play_setup_with(
        settings,
        session_seed,
        world,
        KernelGenerations::default(),
        EffectLibrary::default(),
    )
}

/// [`play_setup`] with the kernel generations reloads bump (each bump becomes a `VfxRuntime`
/// generation bump on the next tick) and the effects `vfx.finish` measures (M21 21.40).
pub fn play_setup_with(
    settings: &VfxSettings,
    session_seed: u64,
    world: &mut World,
    kernels: KernelGenerations,
    library: EffectLibrary,
) -> PlaySetup {
    world.register_presentation::<VfxRuntime>();
    world.insert_resource(ScriptEffects(Arc::new(
        crate::effect_import::ScriptEffectBuilder,
    )));
    let play = VfxPlay::new(settings.max_catch_up_ticks);
    let mut triggers = triggers::Triggers::new(play.clone(), session_seed, kernels);
    let mut schedule = Schedule::new();
    schedule.add_in(
        Phase::FrameEnd,
        system(FINISH, move |world: &mut World, ctx: &SystemCtx<'_>| {
            finish::tick(world, ctx, &library);
        }),
    );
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

/// The `vfx` engine module: the effect types, the play setup, `vfx.validate` and kernel hot
/// reload.
#[derive(Debug, Clone, Default)]
pub struct VfxModule {
    settings: VfxSettings,
    compiler: Option<VfxCompiler>,
    interfaces: Option<InterfaceEnv>,
    reloads: Arc<Mutex<Reloads>>,
    telemetry: Option<Arc<dyn VfxTelemetry>>,
    drops: telemetry::DropLog,
    library: EffectLibrary,
}

impl VfxModule {
    /// The module with `settings`: no kernel compiler (kernels are generated, not compiled), and
    /// every built-in data interface available.
    pub fn new(settings: VfxSettings) -> Self {
        Self {
            settings,
            ..Self::default()
        }
    }

    /// Compiles kernels with `compiler` (in `vfx.validate` and reloads).
    pub fn with_compiler(mut self, compiler: VfxCompiler) -> Self {
        self.compiler = Some(compiler);
        self
    }

    /// Reads the renderer's particle counts through `telemetry` (`vfx.stats`); without one the
    /// counts are null.
    pub fn with_telemetry(mut self, telemetry: Arc<dyn VfxTelemetry>) -> Self {
        self.telemetry = Some(telemetry);
        self
    }

    /// The engine meets `provided` (the renderer's GI decides the SDF clipmap): interfaces
    /// needing anything else are unavailable, and modules using them are diagnostics.
    pub fn with_requirements(mut self, provided: &BTreeSet<Requirement>) -> Self {
        self.interfaces = Some(InterfaceEnv::of(&InterfaceRegistry::builtins(), provided));
        self
    }

    /// Its settings.
    pub fn settings(&self) -> &VfxSettings {
        &self.settings
    }

    fn interfaces(&self) -> InterfaceEnv {
        self.interfaces
            .clone()
            .unwrap_or_else(InterfaceEnv::all_builtins)
    }

    fn lock(&self) -> MutexGuard<'_, Reloads> {
        self.reloads.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// The `vfx` module's engine state (`Engine::state::<VfxState>()`): its compiler, interfaces and
/// reload state.
#[derive(Debug, Clone)]
pub struct VfxState {
    /// The kernel compiler, if one was injected.
    pub compiler: Option<VfxCompiler>,
    /// The data interfaces this engine provides.
    pub interfaces: InterfaceEnv,
    /// The renderer's particle counts, when a renderer reports them.
    pub telemetry: Option<Arc<dyn VfxTelemetry>>,
    reloads: Arc<Mutex<Reloads>>,
    drops: telemetry::DropLog,
    library: EffectLibrary,
}

impl VfxState {
    /// The reload state of every effect seen in play.
    pub fn reloads(&self) -> MutexGuard<'_, Reloads> {
        self.reloads.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Logs, once per instance emitter, that the latest read-back counts show spawns dropped for want
/// of a free slot (no silent loss: `vfx.stats` has the counts, `log.tail` the warning).
pub fn report_drops(engine: &mut Engine) {
    let Some(state) = engine.state::<VfxState>() else {
        return;
    };
    if let Some(latest) = state.telemetry.as_ref().and_then(|t| t.latest()) {
        state.drops.report(&latest);
    }
}

/// Checks the play world's effects whose files changed (or that are new) and swaps in good
/// kernels; see [`Reloads::sync`]. The engine runs it after every simulation advance.
pub fn sync_effects(engine: &mut Engine) -> Vec<AssetRef> {
    let Some(state) = engine.state::<VfxState>().cloned() else {
        return Vec::new();
    };
    if engine.world(WorldSel::play).is_err() {
        return Vec::new();
    }
    // `vfx.triggers` records the effects in play each tick.
    let effects = state.reloads().generations().in_play();
    let root = engine.project().to_path_buf();
    let Some(db) = engine.state_mut::<AssetDb>() else {
        return Vec::new();
    };
    let inputs = SyncInputs {
        root: &root,
        interfaces: &state.interfaces,
        compiler: state.compiler.as_ref(),
    };
    state.reloads().sync(&effects, db, &inputs)
}

/// Loads the effects of the play world's finishing effects that `vfx.finish` hasn't measured
/// (M21 21.40); an effect spawned this tick can finish from the next.
pub fn load_finishing_effects(engine: &mut Engine) {
    let Some(library) = engine.state::<VfxState>().map(|s| s.library.clone()) else {
        return;
    };
    let Ok(world) = engine.world(WorldSel::play) else {
        return;
    };
    let wanted = finishing_effects(world);
    if wanted.is_empty() {
        return;
    }
    let (db, play) = engine.state_and_play_mut::<AssetDb>();
    let Some(db) = db else {
        return;
    };
    match play.and_then(|w| w.resource::<concordia_assets::TransientSession>()) {
        Some(session) => library.load_missing(&wanted, &mut session.assets.over(db)),
        None => library.load_missing(&wanted, db),
    }
}

impl EngineModule for VfxModule {
    fn name(&self) -> &'static str {
        "vfx"
    }

    fn register_types(&self, registry: &mut TypeRegistry) -> Result<(), RegistryError> {
        register_types(registry)
    }

    fn methods(&self) -> Vec<MethodInfo> {
        vec![
            MethodInfo::of::<VfxValidate>(),
            MethodInfo::of::<VfxStats>(),
        ]
    }

    fn engine_state(&self) -> Option<Box<dyn std::any::Any + Send>> {
        Some(Box::new(VfxState {
            compiler: self.compiler.clone(),
            interfaces: self.interfaces(),
            telemetry: self.telemetry.clone(),
            reloads: Arc::clone(&self.reloads),
            drops: self.drops.clone(),
            library: self.library.clone(),
        }))
    }

    fn after_sim(&self, engine: &mut Engine) {
        sync_effects(engine);
        report_drops(engine);
        load_finishing_effects(engine);
    }

    /// Watched edits reach the play world's effects without a tick (a no-op while the asset
    /// database's revision stands still).
    fn poll(&self, engine: &mut Engine) {
        sync_effects(engine);
        report_drops(engine);
    }

    fn start_play_in(&self, engine: &mut Engine, world: &mut World) -> Result<PlaySetup, ApiError> {
        let kernels = self.lock().generations();
        let library = EffectLibrary::default();
        if let Some(db) = engine.state_mut::<AssetDb>() {
            library.load_missing(&finishing_effects(world), db);
        }
        if let Some(state) = engine.state_mut::<VfxState>() {
            state.library = library.clone();
        }
        Ok(play_setup_with(
            &self.settings,
            engine.sim_seed(),
            world,
            kernels,
            library,
        ))
    }
}
