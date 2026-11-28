//! `DestructionModule`: the `[destruction]` engine module (play only).

use std::collections::BTreeSet;
use std::sync::Arc;

use concordia_api::{ApiError, ApiErrorKind, Engine, EngineModule, MethodInfo, PlaySetup};
use concordia_reflect::{RegistryError, TypeRegistry};
use concordia_terra::{Phase, Schedule, World, register_component};

use concordia_assets::{AssetDb, AssetRef};
use concordia_fracture::Slot;

use crate::{
    Breakable, DestructionSettings, Fragment, Loaded, MemorySource, PieceLooks, destruction_system,
};

/// Breaks the play world's breakables; the edit world is never touched (ADR-0032).
#[derive(Debug, Clone, Copy, Default)]
pub struct DestructionModule {
    settings: DestructionSettings,
}

impl DestructionModule {
    /// The module with `settings`.
    pub fn new(settings: DestructionSettings) -> Self {
        Self { settings }
    }
}

impl EngineModule for DestructionModule {
    fn name(&self) -> &'static str {
        "destruction"
    }

    fn engine_state(&self) -> Option<Box<dyn std::any::Any + Send>> {
        Some(Box::new(crate::caching::PendingRebuild::default()))
    }

    fn register_types(&self, registry: &mut TypeRegistry) -> Result<(), RegistryError> {
        register_component::<Breakable>(registry)?;
        register_component::<crate::Field>(registry)?;
        register_component::<crate::FieldAge>(registry)?;
        register_component::<crate::DebrisAge>(registry)?;
        register_component::<crate::Played>(registry)?;
        register_component::<Fragment>(registry)
    }

    fn methods(&self) -> Vec<MethodInfo> {
        vec![
            MethodInfo::of::<crate::DestructionCrumble>(),
            MethodInfo::of::<crate::DestructionApplyStrain>(),
            MethodInfo::of::<crate::DestructionRecord>(),
            MethodInfo::of::<crate::DestructionPlay>(),
            MethodInfo::of::<crate::DestructionRebuild>(),
            MethodInfo::of::<crate::DestructionExport>(),
        ]
    }

    /// Loads every recipe the play world's breakables name, then schedules `destruction.break`.
    fn start_play_in(&self, engine: &mut Engine, world: &mut World) -> Result<PlaySetup, ApiError> {
        let mut recipes = BTreeSet::new();
        if let Ok(mut q) = world.query::<&Breakable>() {
            q.for_each(world, |_, b| {
                recipes.insert(b.recipe.clone());
            });
        }
        let mut source = MemorySource::default();
        for path in recipes {
            match load(engine, &path) {
                Ok(loaded) => source = source.with(&path, loaded),
                // A broken recipe leaves its breakable whole; the system warns once.
                Err(e) => {
                    tracing::warn!(target: "concordia::destruction", path, error = %e.message, "breakable not loaded")
                }
            }
        }
        if let Some(pending) = engine.state_mut::<crate::caching::PendingRebuild>() {
            crate::caching::arm(pending, world);
        }
        let source: Arc<dyn crate::BreakableSource> = Arc::new(source);
        let mut schedule = Schedule::new();
        schedule.add_in(
            Phase::PostPhysics,
            destruction_system(source.clone(), self.settings),
        );
        Ok(PlaySetup {
            schedule,
            state: Some(Box::new(crate::methods::PlayLibrary(source))),
        })
    }
}

fn load(engine: &mut Engine, path: &str) -> Result<Loaded, ApiError> {
    let (recipe, stored) = concordia_fracture::load(engine, path)?;
    let structure = concordia_fracture::structure(&stored.fracture, &recipe.structure)
        .map_err(|e| ApiError::new(ApiErrorKind::InvalidParams, format!("{path}: {e}")))?;
    let looks = bake(engine, &recipe, &stored).unwrap_or_else(|e| {
        tracing::warn!(target: "concordia::destruction", path, error = %e, "breakable not drawn");
        None
    });
    Ok(Loaded {
        fracture: stored.fracture,
        structure,
        looks,
    })
}

/// Bakes the pieces into one surface and one interior mesh and hands them to the asset database,
/// under references derived from the pieces' DDC key. `None` without an asset database.
fn bake(
    engine: &mut Engine,
    recipe: &concordia_fracture::Breakable,
    stored: &concordia_fracture::Stored,
) -> Result<Option<PieceLooks>, String> {
    let Some(db) = engine.state_mut::<AssetDb>() else {
        return Ok(None);
    };
    let mut mesh = |slot: Slot| -> Result<Option<AssetRef>, String> {
        let Some(data) =
            concordia_fracture::piece_mesh(&stored.fracture, slot, recipe.metres_per_tile)
                .map_err(|e| e.to_string())?
        else {
            return Ok(None);
        };
        let reference = concordia_fracture::piece_mesh_ref(&stored.key, slot);
        db.insert_derived_mesh(reference.clone(), data)
            .map_err(|e| e.to_string())?;
        Ok(Some(reference))
    };
    let (surface, interior) = (mesh(Slot::Surface)?, mesh(Slot::Interior)?);
    let interior_material = recipe
        .interior_material
        .as_deref()
        .map(str::parse::<AssetRef>)
        .transpose()
        .map_err(|e| format!("interior_material: {e}"))?;
    Ok(Some(PieceLooks {
        surface,
        interior,
        interior_material,
    }))
}
