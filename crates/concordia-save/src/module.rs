//! `[saves]`: every play world gets a save cache, seeded on its first tick by `saves.seed` (first
//! in `PrePhysics`, before any script reads it), and a handler that writes script saves out.

use std::sync::Arc;

use concordia_api::{ApiError, EngineModule, LevelChange, MethodInfo, PlaySetup};
use concordia_core::external::ExternalInputs;
use concordia_reflect::{RegistryError, TypeRegistry};
use concordia_script::{PlaySaveCache, SaveService};
use concordia_script_protocol::save::{SaveCache, UserSettings};
use concordia_terra::{Phase, Schedule, SystemCtx, World, register_component, system};

use crate::{PlaySaves, SaveStore};

/// The name of the system that seeds the cache.
pub const SEED_SYSTEM: &str = "saves.seed";

/// The saves engine module: registers the save types and gives each play world a
/// [`PlaySaveCache`] over its store and a [`PlaySaves`] handler.
#[derive(Debug, Clone)]
pub struct SavesModule {
    store: SaveStore,
}

impl SavesModule {
    /// Saves into `store`.
    pub fn new(store: SaveStore) -> Self {
        Self { store }
    }

    /// The store.
    pub fn store(&self) -> &SaveStore {
        &self.store
    }
}

/// Registers `SaveCache` (what a processor declares to read saves; it is never stored on an
/// entity) and `UserSettings`, so schemas and translation maps can name their fields.
pub fn register_types(registry: &mut TypeRegistry) -> Result<(), RegistryError> {
    register_component::<SaveCache>(registry)?;
    register_component::<UserSettings>(registry)
}

impl EngineModule for SavesModule {
    fn name(&self) -> &'static str {
        "saves"
    }

    fn register_types(&self, registry: &mut TypeRegistry) -> Result<(), RegistryError> {
        register_types(registry)
    }

    /// `save.write/read/list/delete` and `settings.get/set` (M19 19.6).
    fn methods(&self) -> Vec<MethodInfo> {
        crate::methods::methods()
    }

    fn engine_state(&self) -> Option<Box<dyn std::any::Any + Send>> {
        Some(Box::new(crate::methods::Saves(self.store.clone())))
    }

    /// The seeded save cache outlives a level (M21 21.35; Unreal's game instance holds the
    /// loaded save), so a travel never reads the folder again.
    fn carry_level(
        &self,
        _: &mut concordia_api::Engine,
        change: &mut LevelChange<'_>,
    ) -> Result<(), ApiError> {
        change.carry::<PlaySaveCache>();
        Ok(())
    }

    fn start_play(&self, world: &mut World) -> Result<PlaySetup, ApiError> {
        let saves = Arc::new(PlaySaves::new(self.store.clone()));
        world.insert_resource(SaveService(saves.clone()));
        world.insert_resource(PlaySaveCache::new());
        if world.resource::<ExternalInputs>().is_none() {
            world.insert_resource(ExternalInputs::default());
        }
        let mut schedule = Schedule::new();
        let seed = system(
            SEED_SYSTEM,
            move |world: &mut World, ctx: &SystemCtx<'_>| {
                saves.seed(world, ctx.tick.0);
            },
        );
        schedule.add_in(Phase::PrePhysics, seed);
        Ok(PlaySetup {
            schedule,
            state: None,
        })
    }
}
