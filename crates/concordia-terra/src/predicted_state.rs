//! State outside components that a client's prediction rewinds (M22 22.3a, ADR-0462). Its owner (the
//! physics module, for characters) registers it with the play world; the network module saves,
//! restores and corrects it without knowing what it is.

use std::any::Any;
use std::sync::Arc;

use concordia_core::id::EntityId;

use crate::world::World;

/// One entity's saved state; only the [`PredictedState`] that made it reads it.
pub type SavedState = Arc<dyn Any + Send + Sync>;

/// Per-entity simulation state no component holds.
pub trait PredictedState: Send + Sync {
    /// `entity`'s state now; `None` if it has none here.
    fn save(&self, world: &World, entity: EntityId) -> Option<SavedState>;
    /// Puts back what [`save`](Self::save) returned; its components are already back.
    fn restore(&self, world: &World, entity: EntityId, saved: &SavedState) -> Result<(), String>;
    /// Makes the state agree with `entity`'s components, which now hold the server's values.
    fn correct(&self, world: &World, entity: EntityId) -> Result<(), String>;
    /// After each re-run tick of `dt` seconds: undoes what predicted entities did to others.
    fn settle(&self, world: &World, dt: f32) -> Result<(), String>;
}

/// Every [`PredictedState`] of a play world (a resource, never hashed).
#[derive(Clone, Default)]
pub struct PredictedStates(Vec<Arc<dyn PredictedState>>);

impl std::fmt::Debug for PredictedStates {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("PredictedStates")
            .field(&self.0.len())
            .finish()
    }
}

impl PredictedStates {
    /// Adds `state` to `world`'s.
    pub fn register(world: &mut World, state: impl PredictedState + 'static) {
        let mut states = world.remove_resource::<Self>().unwrap_or_default();
        states.0.push(Arc::new(state));
        world.insert_resource(states);
    }

    /// Each one, in the order registered.
    pub fn iter(&self) -> impl Iterator<Item = &dyn PredictedState> {
        self.0.iter().map(|s| s.as_ref())
    }
}
