//! Edit-world rigs (12.6b, R3, R5): the rigs the open scene uses, kept compiled for the
//! renderer's `PoseSource` (solved with no tick and no hash) and fingerprinted for replays.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use concordia_anim::{PoseSource, SourcedPose, load_skeleton};
use concordia_api::{Engine, Fingerprint, WorldSel};
use concordia_assets::{AssetDb, AssetRef, Skinned};
use concordia_core::id::EntityId;
use concordia_scene::builtin::Transform;
use concordia_terra::World;

use crate::engine::MODULE;
use crate::engine::instance::RigInstance;
use crate::engine::library::{BoundRig, RigLibrary, rig_pairs};
use crate::format::Value;
use crate::unit::UnitCatalog;

/// What the cache was built from: the edit world's rig pairs (with their Simulation flag) and
/// the asset database's revision.
#[derive(Debug, Clone, PartialEq, Default)]
struct Key {
    pairs: BTreeMap<(AssetRef, AssetRef), bool>,
    revision: u64,
}

#[derive(Debug, Default)]
struct State {
    key: Option<Key>,
    library: Arc<RigLibrary>,
    fingerprints: Vec<Fingerprint>,
    generation: u64,
}

/// The edit world's compiled rigs and Simulation rig fingerprints, shared by the module (which
/// refreshes them) and the renderer's pose source (which reads them).
#[derive(Debug, Default)]
pub struct EditRigs {
    state: Mutex<State>,
}

impl EditRigs {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Reloads the rigs when the edit world's rigs or the assets changed since the last refresh.
    pub fn refresh(&self, engine: &mut Engine, units: &dyn UnitCatalog) {
        let Ok(world) = engine.world(WorldSel::edit) else {
            return;
        };
        let pairs = rig_pairs(world);
        let (registry, db) = engine.registry_and_state_mut::<AssetDb>();
        let Some(db) = db else {
            return;
        };
        let key = Key {
            pairs,
            revision: db.revision(),
        };
        if self.lock().key.as_ref() == Some(&key) {
            return;
        }
        let wanted: BTreeSet<(AssetRef, AssetRef)> = key.pairs.keys().cloned().collect();
        let (library, problems) = RigLibrary::load(db, &wanted, units, &mut |db, skin| {
            load_skeleton(db, registry, skin)
                .map(Arc::new)
                .map_err(|e| e.to_string())
        });
        for problem in &problems {
            tracing::warn!(target: "concordia::rig", problem, "edit-world rig not shown");
        }
        let fingerprints = fingerprints(&library, &key.pairs, db);
        let mut state = self.lock();
        state.library = Arc::new(library);
        state.fingerprints = fingerprints;
        state.key = Some(key);
        state.generation = state.generation.wrapping_add(1);
    }

    /// One fingerprint per Simulation rig the edit world uses (sorted by name).
    pub fn fingerprints(&self) -> Vec<Fingerprint> {
        self.lock().fingerprints.clone()
    }

    /// The compiled rigs, as of the last refresh.
    pub fn library(&self) -> Arc<RigLibrary> {
        Arc::clone(&self.lock().library)
    }

    /// Edit-world `entity` solved from its rest pose with its `RigInstance`'s controls, after
    /// `overrides` (given the bound rig) replaced some of them; `None` without a loaded rig.
    pub(crate) fn pose(
        &self,
        world: &World,
        entity: EntityId,
        overrides: impl FnOnce(&BoundRig) -> Vec<(String, Value)>,
    ) -> Option<SourcedPose> {
        let instance = world.get::<RigInstance>(entity)?;
        let skinned = world.get::<Skinned>(entity)?;
        let library = self.library();
        let bound = library.get(&instance.rig, &skinned.skin)?;
        let at = world.get::<Transform>(entity).copied().unwrap_or_default();
        let overrides = overrides(bound);
        let solved = match overrides.is_empty() {
            true => bound.solve(&bound.skeleton().rest_pose(), &at, instance, None),
            false => {
                let mut instance = instance.clone();
                instance.controls.extend(overrides);
                bound.solve(&bound.skeleton().rest_pose(), &at, &instance, None)
            }
        };
        Some(SourcedPose {
            skeleton: Arc::clone(bound.skeleton()),
            pose: solved.ok()?,
        })
    }
}

/// One fingerprint per rig some Simulation instance runs: kind `rig`, named by its source path.
fn fingerprints(
    library: &RigLibrary,
    pairs: &BTreeMap<(AssetRef, AssetRef), bool>,
    db: &AssetDb,
) -> Vec<Fingerprint> {
    let mut by_name: BTreeMap<String, String> = BTreeMap::new();
    for ((rig, skin), simulation) in pairs {
        if !simulation {
            continue;
        }
        let hash = library
            .get(rig, skin)
            .map_or_else(|| "unloaded".to_owned(), |b| b.hash().to_owned());
        by_name.insert(rig_name(rig, db), hash);
    }
    by_name
        .into_iter()
        .map(|(name, hash)| Fingerprint {
            module: MODULE.into(),
            name,
            kind: "rig".into(),
            hash,
        })
        .collect()
}

/// A rig's source path, else its reference.
fn rig_name(rig: &AssetRef, db: &AssetDb) -> String {
    match rig {
        AssetRef::Asset { id, .. } => db.path_of(*id).map_or_else(
            || rig.to_string(),
            |p| p.to_string_lossy().replace('\\', "/"),
        ),
        AssetRef::Builtin { .. } | AssetRef::Transient(_) => rig.to_string(),
    }
}

/// Edit-world poses for the renderer (R3): each rigged character solved from its rest pose with
/// its `RigInstance`'s controls, at once, with no tick and nothing journaled or hashed.
#[derive(Debug, Clone)]
pub struct RigPoseSource {
    rigs: Arc<EditRigs>,
}

impl RigPoseSource {
    /// A source reading `rigs`.
    pub fn new(rigs: Arc<EditRigs>) -> Self {
        Self { rigs }
    }
}

impl PoseSource for RigPoseSource {
    fn pose(&self, world: &World, entity: EntityId) -> Option<SourcedPose> {
        self.rigs.pose(world, entity, |_| Vec::new())
    }

    fn generation(&self) -> u64 {
        self.rigs.lock().generation
    }
}
