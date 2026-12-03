//! The play world's rigs (12.9): loaded at play start and hot-reloaded while it plays. A rig
//! whose new version doesn't load or bind keeps its last good program running.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use concordia_assets::{AssetDb, AssetKind};

use crate::engine::library::{BoundRig, RigLibrary};
use crate::format::Rig;
use crate::unit::UnitCatalog;

#[derive(Debug, Default)]
struct State {
    library: Arc<RigLibrary>,
    revision: u64,
}

/// The play world's compiled rigs, shared by the processors (which read the current library each
/// tick) and the module (which swaps in reloaded rigs).
#[derive(Debug, Default)]
pub struct PlayRigs {
    state: Mutex<State>,
}

impl PlayRigs {
    /// `library`, loaded at asset revision `revision`.
    pub fn new(library: Arc<RigLibrary>, revision: u64) -> Self {
        Self {
            state: Mutex::new(State { library, revision }),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The rigs running now.
    pub fn current(&self) -> Arc<RigLibrary> {
        Arc::clone(&self.lock().library)
    }

    /// Rebinds every rig whose imported definition changed since the last load, when the asset
    /// database moved on; a rig that fails to load or bind keeps its last good program (logged
    /// under `rig`). Returns how many rigs were replaced.
    pub fn reload(&self, db: &mut AssetDb, units: &dyn UnitCatalog) -> usize {
        let revision = db.revision();
        let current = {
            let state = self.lock();
            if state.revision == revision {
                return 0;
            }
            Arc::clone(&state.library)
        };
        let mut next = RigLibrary::clone(&current);
        let mut replaced = 0;
        for (rig_ref, skin) in current.pairs() {
            let Some(bound) = current.get(rig_ref, skin) else {
                continue;
            };
            match rebind(db, rig_ref, bound, units) {
                Ok(Some(fresh)) => {
                    tracing::info!(target: "concordia::rig", rig = %rig_ref, skin = %skin, "rig reloaded");
                    next.insert(rig_ref.clone(), skin.clone(), fresh);
                    replaced += 1;
                }
                Ok(None) => {}
                Err(error) => tracing::warn!(
                    target: "concordia::rig",
                    rig = %rig_ref, skin = %skin, error,
                    "rig reload failed; the last good program keeps running"
                ),
            }
        }
        let mut state = self.lock();
        state.revision = db.revision();
        if replaced > 0 {
            state.library = Arc::new(next);
        }
        replaced
    }
}

/// `bound`'s rig compiled again from the database, or `None` when its text didn't change.
fn rebind(
    db: &mut AssetDb,
    rig_ref: &concordia_assets::AssetRef,
    bound: &BoundRig,
    units: &dyn UnitCatalog,
) -> Result<Option<BoundRig>, String> {
    let rig = db
        .load::<Rig>(rig_ref, AssetKind::Rig)
        .map_err(|e| e.to_string())?;
    if crate::engine::library::rig_hash(&rig) == bound.hash() {
        return Ok(None);
    }
    BoundRig::compile(&rig, Arc::clone(bound.skeleton()), units)
        .map(Some)
        .map_err(|e| e.to_string())
}
