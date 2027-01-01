//! Runtime navmesh generation (M21 21.46), the way Unreal's Navigation System does it with
//! runtime generation `Dynamic`: when navigation-relevant geometry changes during play (a static
//! collider added, removed or moved, an area mark, a volume added or resized), the tiles whose
//! input changed are marked dirty and rebuilt, at most `tiles_per_tick` a tick. A volume's new
//! navmesh replaces the old one only once all its dirty tiles are rebuilt, so queries keep the
//! last navmesh meanwhile. `RebuildNavigation` (Unreal's `UNavigationSystemV1::Build`) rebuilds
//! every tile. Everything runs in entity and (z, x) tile order, so results never depend on
//! threads or timing.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;
use std::sync::Arc;

use concordia_core::ddc::DdcKey;
use concordia_core::id::EntityId;
use concordia_physics::{BodyKind, Collider, RigidBody};
use concordia_scene::builtin::Transform;
use concordia_script_protocol::nav::RebuildNavigation;
use concordia_terra::{Phase, Schedule, SystemCtx, World, system};

use crate::build::{BuiltTile, Grid};
use crate::components::{NavArea, NavAreaGrid, NavMeshVolume};
use crate::error::NavError;
use crate::gather::NavInput;
use crate::module::NavMeshes;
use crate::navmesh::NavMesh;

/// `nav.rebuild`: finds dirty navmesh tiles and rebuilds them within the tile budget.
pub const REBUILD: &str = "nav.rebuild";

/// A tile's (z, x) position, so maps iterate in the build's order.
type TileAt = (i32, i32);

/// What makes an entity navigation-relevant, compared tick to tick: its pose and the last change
/// of its navigation components (conservative change ticks, never hashed).
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fingerprint {
    pose: [f32; 7],
    changed: u64,
}

/// One volume's runtime state.
#[derive(Debug, Clone, Default)]
struct VolumeState {
    /// The input last gathered.
    input: Option<Arc<NavInput>>,
    /// Each tile's digest in that input.
    current: BTreeMap<TileAt, DdcKey>,
    /// Each tile's digest when it was last built.
    built: BTreeMap<TileAt, DdcKey>,
    /// Built tiles' Detour data (empty tiles are absent).
    tiles: BTreeMap<TileAt, Vec<u8>>,
    /// Tiles to rebuild whatever their digest (`RebuildNavigation`).
    forced: BTreeSet<TileAt>,
    /// Tiles were rebuilt since the navmesh was last replaced.
    pending: bool,
}

impl VolumeState {
    /// Tiles whose input changed since they were built, or forced, in (z, x) order.
    fn dirty(&self) -> Vec<TileAt> {
        let changed = self
            .current
            .iter()
            .filter(|(at, key)| self.built.get(at) != Some(key))
            .map(|(at, _)| *at);
        let mut out: BTreeSet<TileAt> = changed.collect();
        out.extend(
            self.forced
                .iter()
                .filter(|at| self.current.contains_key(at)),
        );
        out.into_iter().collect()
    }
}

/// The play world's runtime navigation state (a resource; not hashed, derived from hashed
/// state).
#[derive(Debug, Clone)]
pub struct NavRuntime {
    tiles_per_tick: NonZeroU32,
    /// The world's change tick when it was last scanned.
    scanned: u64,
    /// Navigation-relevant entities as last seen.
    relevant: BTreeMap<EntityId, Fingerprint>,
    volumes: BTreeMap<EntityId, VolumeState>,
}

impl NavRuntime {
    /// State for `world`, whose navmeshes `meshes` were just built from it.
    pub(crate) fn start(world: &World, meshes: &NavMeshes, tiles_per_tick: NonZeroU32) -> Self {
        let mut runtime = Self {
            tiles_per_tick,
            scanned: world.change_tick(),
            relevant: relevant_entities(world),
            volumes: BTreeMap::new(),
        };
        for volume in crate::service::volumes(world) {
            let mut state = VolumeState::default();
            if refresh(world, volume, &mut state).is_ok()
                && let Some(mesh) = meshes.get(volume)
            {
                state.built = state.current.clone();
                state.tiles = mesh
                    .data()
                    .tiles
                    .iter()
                    .map(|([x, z], bytes)| ((*z, *x), bytes.clone()))
                    .collect();
            }
            runtime.volumes.insert(volume, state);
        }
        runtime
    }

    /// Tiles waiting to be rebuilt, over every volume.
    pub fn dirty_tiles(&self) -> usize {
        self.volumes.values().map(|v| v.dirty().len()).sum()
    }

    /// Forces every tile of `volume` (every volume when `None`) to rebuild.
    pub(crate) fn force(&mut self, world: &World, volume: Option<EntityId>) {
        let targets: Vec<EntityId> = match volume {
            Some(v) => vec![v],
            None => self.volumes.keys().copied().collect(),
        };
        for id in targets {
            if let Some(state) = self.volumes.get_mut(&id) {
                log_failure(id, refresh(world, id, state));
                state.forced = state.current.keys().copied().collect();
            }
        }
    }

    /// Finds what changed since the last scan and refreshes the affected volumes' digests.
    fn scan(&mut self, world: &World) {
        let candidates: Option<Vec<EntityId>> = world.changes_since(self.scanned).map(|c| {
            let mut ids = c.changed;
            ids.extend(c.despawned);
            ids
        });
        self.scanned = world.change_tick();
        let changed = match candidates {
            Some(ids) => self.update_relevant(world, ids),
            None => {
                let now = relevant_entities(world);
                let changed = now != self.relevant;
                self.relevant = now;
                changed
            }
        };
        let volumes = crate::service::volumes(world);
        let set_changed = volumes.iter().ne(self.volumes.keys());
        self.volumes.retain(|id, _| volumes.contains(id));
        for id in &volumes {
            self.volumes.entry(*id).or_default();
        }
        if changed || set_changed {
            for (id, state) in &mut self.volumes {
                log_failure(*id, refresh(world, *id, state));
            }
        }
    }

    /// Updates the relevant set from `ids` (changed or despawned); true if any relevant entity
    /// changed, appeared or went.
    fn update_relevant(&mut self, world: &World, ids: Vec<EntityId>) -> bool {
        let mut changed = false;
        // Most of what changes in a tick (a crowd that walks) never mattered.
        let could = could_matter(world);
        for id in ids {
            let now = match could.binary_search(&id) {
                Ok(_) => fingerprint(world, id),
                Err(_) => None,
            };
            let before = match now {
                Some(f) => self.relevant.insert(id, f),
                None => self.relevant.remove(&id),
            };
            changed |= before != now;
        }
        changed
    }

    /// Rebuilds at most `budget` dirty tiles (volumes by id, tiles in (z, x) order); returns the
    /// volumes whose navmesh is now complete and changed.
    fn rebuild(&mut self, budget: u32) -> Vec<(EntityId, Result<NavMesh, NavError>)> {
        let mut left = budget;
        let mut done = Vec::new();
        for (id, state) in &mut self.volumes {
            let Some(input) = state.input.clone() else {
                continue;
            };
            let grid = Grid::of(&input);
            let buckets = grid.bucket(&input);
            let coords = grid.coords();
            let dirty = state.dirty();
            for at in dirty.iter().take(left as usize) {
                let tile = [at.1, at.0];
                let index = coords.iter().position(|c| *c == tile).unwrap_or(0);
                match grid.build(&input, tile, &buckets[index]) {
                    Ok(Some((_, bytes))) => {
                        state.tiles.insert(*at, bytes);
                    }
                    Ok(None) => {
                        state.tiles.remove(at);
                    }
                    Err(e) => {
                        tracing::warn!(target: "concordia::nav", volume = %id, ?tile, error = %e, "navmesh tile not rebuilt");
                        state.tiles.remove(at);
                    }
                }
                if let Some(key) = state.current.get(at) {
                    state.built.insert(*at, *key);
                }
                state.forced.remove(at);
                state.pending = true;
                left -= 1;
            }
            if state.pending && state.dirty().is_empty() {
                state.pending = false;
                let tiles: Vec<BuiltTile> = state
                    .tiles
                    .iter()
                    .map(|((z, x), bytes)| ([*x, *z], bytes.clone()))
                    .collect();
                done.push((*id, NavMesh::from_data(grid.assemble(&input, tiles))));
            }
            if left == 0 {
                break;
            }
        }
        done
    }
}

/// Re-gathers `volume`'s input and its tiles' digests; a grid of other tiles (a resized volume
/// or new settings) starts over.
fn refresh(world: &World, volume: EntityId, state: &mut VolumeState) -> Result<(), NavError> {
    // A baked volume is static (M21 21.100): never rebuilt from its colliders.
    if world
        .get::<NavMeshVolume>(volume)
        .is_some_and(|v| v.baked.is_some())
    {
        *state = VolumeState::default();
        return Ok(());
    }
    let input = NavInput::gather(world, volume)?;
    let grid = Grid::of(&input);
    let buckets = grid.bucket(&input);
    let current: BTreeMap<TileAt, DdcKey> = grid
        .coords()
        .into_iter()
        .zip(&buckets)
        .map(|(tile, tris)| ((tile[1], tile[0]), grid.tile_key(&input, tile, tris)))
        .collect();
    if !current.keys().eq(state.built.keys()) {
        state.built.clear();
        state.tiles.clear();
        state.forced.clear();
    }
    state.current = current;
    state.input = Some(Arc::new(input));
    Ok(())
}

fn log_failure(volume: EntityId, result: Result<(), NavError>) {
    if let Err(e) = result {
        tracing::warn!(target: "concordia::nav", %volume, error = %e, "navmesh input not gathered; keeping the last navmesh");
    }
}

/// `id`'s fingerprint if it is navigation-relevant: a static collider, an area mark or a volume.
fn fingerprint(world: &World, id: EntityId) -> Option<Fingerprint> {
    let solid = world
        .get::<RigidBody>(id)
        .is_some_and(|b| b.kind == BodyKind::Static)
        && world.get::<Collider>(id).is_some();
    let marked = world.get::<NavArea>(id).is_some()
        || world.get::<NavAreaGrid>(id).is_some()
        || world.get::<NavMeshVolume>(id).is_some();
    if !(solid || marked) {
        return None;
    }
    let pose = world.get::<Transform>(id).map_or([0.0; 7], |t| {
        let (p, r) = (t.translation, t.rotation);
        [p.x, p.y, p.z, r.x, r.y, r.z, r.w]
    });
    let changed = [
        "RigidBody",
        "Collider",
        "NavArea",
        "NavAreaGrid",
        "NavMeshVolume",
    ]
    .iter()
    .filter_map(|name| world.component_change_tick(id, name))
    .max()
    .unwrap_or(0);
    Some(Fingerprint { pose, changed })
}

/// The entities with a component navigation reads, by id; the rest have no fingerprint.
fn could_matter(world: &World) -> Vec<EntityId> {
    let colliders = world.entities_with::<Collider>();
    let areas = world.entities_with::<NavArea>();
    let grids = world.entities_with::<NavAreaGrid>();
    let volumes = world.entities_with::<NavMeshVolume>();
    concordia_terra::sorted_ids(colliders.chain(areas).chain(grids).chain(volumes))
}

/// Every navigation-relevant entity's fingerprint.
fn relevant_entities(world: &World) -> BTreeMap<EntityId, Fingerprint> {
    could_matter(world)
        .into_iter()
        .filter_map(|id| fingerprint(world, id).map(|f| (id, f)))
        .collect()
}

/// One tick of runtime generation: requests, the scan, then the budgeted rebuild; completed
/// navmeshes replace the old ones.
pub(crate) fn step(world: &mut World) {
    let Some(mut runtime) = world.remove_resource::<NavRuntime>() else {
        return;
    };
    for target in requests(world) {
        runtime.force(world, target);
    }
    runtime.scan(world);
    let budget = runtime.tiles_per_tick.get();
    let done = runtime.rebuild(budget);
    let live: BTreeSet<EntityId> = runtime.volumes.keys().copied().collect();
    world.insert_resource(runtime);
    replace(world, done, &live);
}

/// Rebuilds every dirty or forced tile at once (the Engine API's `nav.rebuild`).
pub(crate) fn rebuild_now(world: &mut World, volume: Option<EntityId>) -> Result<(), NavError> {
    let mut runtime = world
        .remove_resource::<NavRuntime>()
        .ok_or_else(|| NavError::Data("navigation isn't running in this world".into()))?;
    runtime.scan(world);
    runtime.force(world, volume);
    let done = runtime.rebuild(u32::MAX);
    let live: BTreeSet<EntityId> = runtime.volumes.keys().copied().collect();
    world.insert_resource(runtime);
    replace(world, done, &live);
    Ok(())
}

/// The volumes `RebuildNavigation` asks for, in delivery order (`None`: every volume).
fn requests(world: &World) -> Vec<Option<EntityId>> {
    let mut out: Vec<Option<EntityId>> = world
        .signals::<RebuildNavigation>()
        .iter()
        .map(|(target, _)| world.get::<NavMeshVolume>(*target).map(|_| *target))
        .collect();
    out.dedup();
    out
}

/// Puts completed navmeshes in place, drops those of volumes that went, and serves scripts the
/// result.
fn replace(
    world: &mut World,
    done: Vec<(EntityId, Result<NavMesh, NavError>)>,
    live: &BTreeSet<EntityId>,
) {
    let old = world.resource::<NavMeshes>().cloned().unwrap_or_default();
    let mut meshes: BTreeMap<EntityId, Arc<NavMesh>> = old
        .iter()
        .filter(|(id, _)| live.contains(id))
        .map(|(id, m)| (id, m.clone()))
        .collect();
    let mut changed = meshes.len() != old.len();
    for (volume, mesh) in done {
        match mesh {
            Ok(mesh) => {
                meshes.insert(volume, Arc::new(mesh));
                changed = true;
            }
            Err(e) => {
                tracing::warn!(target: "concordia::nav", %volume, error = %e, "rebuilt navmesh unreadable; keeping the last one")
            }
        }
    }
    if changed {
        let meshes = NavMeshes::new(meshes);
        crate::script::serve(world, meshes.clone());
        world.insert_resource(meshes);
    }
}

/// Adds `nav.rebuild` to `PrePhysics`, before agents plan, so they plan on the new navmesh.
pub(crate) fn add_rebuild_system(schedule: &mut Schedule) {
    schedule.add_in(
        Phase::PrePhysics,
        system(REBUILD, |world: &mut World, _: &SystemCtx<'_>| step(world))
            .before_if_present(crate::PLAN)
            .server_only(),
    );
}
