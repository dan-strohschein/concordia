//! Garments in play (M8 8.10a): at play start every worn garment's derived data, solver
//! constraints and body proxies are loaded (`load`); `cloth.step`, an exclusive system in the
//! Presentation phase (after animation has posed the tick), solves each from its wearer's skinning
//! and writes its `ClothRenderer` and `ClothStatus`. Both are presentation-only, so cloth never
//! changes the world hash (ADR-0183), and nothing in simulation reads them. Inactive wearers
//! (`InactiveInHierarchy`, ADR-0442) keep their cloth but aren't solved until active again.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use concordia_anim::{AnimLibrary, Pose, Skeleton, skin_vertices};
use concordia_api::{ApiError, Engine, PlaySetup};
use concordia_assets::{AssetDb, ClothBinding, ClothRenderer, MeshData, MeshRenderer, Skinned};
use concordia_core::ddc::Ddc;
use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, Vec3};
use concordia_physics::{LayerMask, PhysicsQueries};
use concordia_scene::builtin::{Parent, world_transform};
use concordia_terra::{
    InactiveInHierarchy, Phase, QueryFilter, Schedule, SystemCtx, Without, World, system,
};

use crate::{
    Backend, BackendChoice, BodyProxies, Cloth, ClothError, ClothState, ClothStatus, ClothWind,
    ColliderSource, EXTENSION, Garment, PROXIES_EXTENSION, Primitive, Simulation, Surroundings,
    Tether, Wind, WornGarment, derived,
};

/// How far around the cloth world colliders are looked for (m).
const REACH: f32 = 0.5;

/// What a GPU solver is built from.
#[cfg(feature = "gpu")]
#[derive(Clone, Default)]
pub(crate) struct GpuParts {
    pub(crate) factory: Option<concordia_rhi::DeviceFactory>,
    pub(crate) compiler: Option<Arc<dyn concordia_shaders::ShaderCompiler>>,
}

#[cfg(feature = "gpu")]
impl std::fmt::Debug for GpuParts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuParts")
            .field("device", &self.factory.is_some())
            .field("compiler", &self.compiler.is_some())
            .finish()
    }
}

/// The engine's cloth solvers: what a GPU one needs, and it once built (`Some(None)`: there is
/// none).
pub(crate) struct Solvers {
    #[cfg(feature = "gpu")]
    pub(crate) parts: GpuParts,
    pub(crate) gpu: Option<Option<Backend>>,
}

impl Solvers {
    /// The backend for `choice`; the GPU solver is built once per engine. A kernel a packaged
    /// game's shaders lack is an error naming it (D3), never a quiet fall back to the CPU.
    pub(crate) fn backend(&mut self, choice: BackendChoice) -> Result<Backend, ClothError> {
        if choice == BackendChoice::cpu {
            return Ok(Backend::Cpu);
        }
        if self.gpu.is_none() {
            self.gpu = Some(self.build()?);
        }
        Ok(match self.gpu.clone().flatten() {
            Some(gpu) => gpu,
            None => {
                if choice == BackendChoice::gpu {
                    tracing::warn!(target: "concordia::cloth", "no GPU can solve cloth here; solving on the CPU");
                }
                Backend::Cpu
            }
        })
    }

    #[cfg(not(feature = "gpu"))]
    fn build(&self) -> Result<Option<Backend>, ClothError> {
        Ok(None)
    }

    #[cfg(feature = "gpu")]
    fn build(&self) -> Result<Option<Backend>, ClothError> {
        let (Some(factory), Some(compiler)) =
            (self.parts.factory.as_ref(), self.parts.compiler.as_ref())
        else {
            return Ok(None);
        };
        let Ok(device) = factory() else {
            return Ok(None);
        };
        match crate::GpuSolver::new(Arc::from(device), compiler.as_ref()) {
            Ok(gpu) => Ok(Some(Backend::Gpu(Arc::new(gpu)))),
            Err(e @ ClothError::MissingShader(_)) => Err(e),
            Err(_) => Ok(None),
        }
    }
}

/// One garment, ready to wear: its recipe, simulation mesh, maps and binding.
#[derive(Debug)]
pub(crate) struct Prepared {
    pub(crate) garment: Garment,
    pub(crate) sim: MeshData,
    /// Every map, one value per simulation vertex.
    pub(crate) maps: crate::VertexMaps,
    binding: Arc<ClothBinding>,
    anchors: u32,
    /// Each free vertex's tether (for the `cloth_tethers` layer).
    pub(crate) tethers: Vec<Tether>,
}

impl Prepared {
    /// Its constraints at the size it is worn: rest lengths from the skinned pose `worn` (the
    /// simulation mesh is in the bind mesh's space, which may be scaled from the world's).
    fn cloth(&self, worn: &[Vec3]) -> Result<Cloth, ClothError> {
        let sim = MeshData {
            positions: worn.iter().map(|p| p.to_array()).collect(),
            ..self.sim.clone()
        };
        Cloth::from_sim(
            &sim,
            &self.maps,
            &self.garment.solver,
            Some(self.garment.tethers),
        )
    }
}

/// Every garment and proxies file worn in play, loaded at play start.
#[derive(Debug, Default)]
pub(crate) struct Library {
    pub(crate) garments: BTreeMap<String, Arc<Prepared>>,
    pub(crate) proxies: BTreeMap<String, Arc<BodyProxies>>,
}

/// The play session's garments, for the debug layers (the module's play state).
pub(crate) struct PlayGarments(pub(crate) Arc<Library>);

impl Library {
    /// No garment is worn.
    pub(crate) fn is_empty(&self) -> bool {
        self.garments.is_empty()
    }
}

/// Loads the garments and proxies the play world's wearers name (failures are logged; those
/// wearers stay skinned).
pub(crate) fn load(engine: &mut Engine, world: &mut World) -> Arc<Library> {
    let mut library = Library::default();
    let (mut garments, mut proxies) = (BTreeSet::new(), BTreeSet::new());
    if let Ok(mut q) = world.query::<&WornGarment>() {
        q.for_each(world, |_, w| {
            garments.insert(w.garment.clone());
            proxies.extend(w.proxies.clone());
        });
    }
    for path in garments {
        match prepare(engine, &path) {
            Ok(p) => {
                library.garments.insert(path, Arc::new(p));
            }
            Err(e) => {
                tracing::warn!(target: "concordia::cloth", path, error = %e, "garment not worn")
            }
        }
    }
    for path in proxies {
        match read_proxies(engine, &path) {
            Ok(p) => {
                library.proxies.insert(path, Arc::new(p));
            }
            Err(e) => {
                tracing::warn!(target: "concordia::cloth", path, error = %e, "body proxies not loaded")
            }
        }
    }
    Arc::new(library)
}

/// The garment at `path`, its derived data and its constraints.
fn prepare(engine: &mut Engine, path: &str) -> Result<Prepared, String> {
    let text = engine
        .read_text(path, EXTENSION)
        .map_err(|e| e.message)?
        .ok_or_else(|| format!("no garment at {path}"))?;
    let garment: Garment = concordia_scene::read_document(&text).map_err(|e| e.to_string())?;
    let ddc = Ddc::new(engine.project().join(".concordia/ddc"));
    let db = engine
        .state_mut::<AssetDb>()
        .ok_or("cloth needs [assets]")?;
    let stored = derived(&garment, db, &ddc).map_err(|e| e.to_string())?;
    let sim = skinnable(stored.derived.sim);
    let n = sim.positions.len();
    garment.validate(n).map_err(|e| e.to_string())?;
    let maps = garment.maps.resolve(n).map_err(|e| e.to_string())?;
    let binding = ClothBinding::new(
        stored.key,
        sim.indices.clone(),
        n as u32,
        stored.derived.embedding,
    )
    .map_err(|e| e.to_string())?;
    let anchors = maps.max_distance.iter().filter(|&&d| d == 0.0).count() as u32;
    let tethers =
        crate::tethers(&sim, &maps.max_distance, garment.tethers).map_err(|e| e.to_string())?;
    Ok(Prepared {
        garment,
        sim,
        maps,
        binding: Arc::new(binding),
        anchors,
        tethers,
    })
}

/// `sim` with the streams `skin_vertices` checks (it reads only positions and skin; the normals
/// and tangents it also moves are filled once, here).
pub(crate) fn skinnable(mut sim: MeshData) -> MeshData {
    let n = sim.positions.len();
    sim.normals = concordia_assets::vertex_normals(&sim.positions, &sim.indices);
    sim.tangents = vec![[1.0, 0.0, 0.0, 1.0]; n];
    sim.uv0 = vec![[0.0; 2]; n];
    sim
}

/// The body proxies at `path`.
fn read_proxies(engine: &Engine, path: &str) -> Result<BodyProxies, String> {
    let text = engine
        .read_text(path, PROXIES_EXTENSION)
        .map_err(|e| e.message)?
        .ok_or_else(|| format!("no proxies at {path}"))?;
    concordia_scene::read_document(&text).map_err(|e| e.to_string())
}

/// The play setup: `cloth.step` in the Presentation phase.
pub(crate) fn setup(library: Arc<Library>, backend: Backend) -> Result<PlaySetup, ApiError> {
    let mut stepper = Stepper {
        library: library.clone(),
        backend,
        live: BTreeMap::new(),
        warned: BTreeSet::new(),
    };
    let mut schedule = Schedule::new();
    schedule.add_in(
        Phase::Presentation,
        system(
            "cloth.step",
            move |world: &mut World, ctx: &SystemCtx<'_>| stepper.tick(world, ctx.dt),
        ),
    );
    Ok(PlaySetup {
        schedule,
        state: Some(Box::new(PlayGarments(library))),
    })
}

/// A worn garment being solved.
struct Live {
    prepared: Arc<Prepared>,
    simulation: Simulation,
    state: ClothState,
    ticks: u64,
    failed: Option<String>,
}

/// Where a wearer is this tick: its pose owner, its world matrix and its world-space palette.
pub(crate) struct Worn {
    pub(crate) owner: EntityId,
    pub(crate) world: Mat4,
    pub(crate) palette: Vec<Mat4>,
}

/// `cloth.step`'s state: the loaded garments, the backend and each wearer's live cloth.
struct Stepper {
    library: Arc<Library>,
    backend: Backend,
    live: BTreeMap<EntityId, Live>,
    warned: BTreeSet<EntityId>,
}

impl Stepper {
    fn tick(&mut self, world: &mut World, dt: f32) {
        if dt <= 0.0 {
            return;
        }
        let wearing = wearers::<()>(world);
        self.live
            .retain(|id, _| wearing.iter().any(|(w, _)| w == id));
        let wind = wind(world);
        for (id, worn) in wearers::<Without<InactiveInHierarchy>>(world) {
            if let Err(e) = self.wear(world, id, &worn, wind, dt)
                && self.warned.insert(id)
            {
                tracing::warn!(target: "concordia::cloth", entity = %id, garment = worn.garment, error = %e, "garment not solved; drawn skinned");
            }
        }
    }

    /// Solves `id`'s garment one step and writes what it draws and reports.
    fn wear(
        &mut self,
        world: &mut World,
        id: EntityId,
        worn: &WornGarment,
        wind: Wind,
        dt: f32,
    ) -> Result<(), String> {
        let prepared = self
            .library
            .garments
            .get(&worn.garment)
            .cloned()
            .ok_or("the garment didn't load")?;
        let at = wearer(world, id)?;
        let skinned = skin(&prepared.sim, &at.palette)?;
        let proxies = worn
            .proxies
            .as_ref()
            .and_then(|p| self.library.proxies.get(p));
        let around = surroundings(world, proxies, &at.palette, &skinned, wind)?;
        let live = self.live_for(id, &prepared, &skinned)?;
        if live.failed.is_none() {
            let step = live.simulation.step_in(
                &mut live.state,
                &skinned,
                dt,
                &prepared.garment.solver,
                &around,
            );
            match step {
                Ok(()) => live.ticks += 1,
                Err(e) => live.failed = Some(e.to_string()),
            }
        }
        let status = status(live, &skinned, around.colliders.len());
        let drawn = drawn(world, id, &prepared, live, &at)?;
        world.insert(id, drawn).map_err(|e| e.to_string())?;
        world.insert(id, status).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// `id`'s live cloth, made on its first tick at the skinned pose.
    fn live_for(
        &mut self,
        id: EntityId,
        prepared: &Arc<Prepared>,
        skinned: &[Vec3],
    ) -> Result<&mut Live, String> {
        let stale = self
            .live
            .get(&id)
            .is_some_and(|l| !Arc::ptr_eq(&l.prepared, prepared));
        if stale {
            self.live.remove(&id);
        }
        if !self.live.contains_key(&id) {
            let simulation = self
                .backend
                .prepare(prepared.cloth(skinned).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
            let state = ClothState {
                positions: skinned.to_vec(),
                velocities: vec![Vec3::ZERO; skinned.len()],
                skinned: skinned.to_vec(),
            };
            self.live.insert(
                id,
                Live {
                    prepared: prepared.clone(),
                    simulation,
                    state,
                    ticks: 0,
                    failed: None,
                },
            );
        }
        self.live.get_mut(&id).ok_or_else(|| "no live cloth".into())
    }
}

/// Every wearer passing `F` and its garment, in id order.
fn wearers<F: QueryFilter>(world: &mut World) -> Vec<(EntityId, WornGarment)> {
    let mut out = Vec::new();
    if let Ok(mut q) = world.query_filtered::<&WornGarment, F>() {
        q.for_each(world, |id, w| out.push((id, w.clone())));
    }
    out.sort_by_key(|(id, _)| *id);
    out
}

/// The wind: the first `ClothWind` in entity order (none: still air).
fn wind(world: &World) -> Wind {
    world
        .sorted_with::<ClothWind>()
        .into_iter()
        .find_map(|id| world.get::<ClothWind>(id).copied())
        .map_or(Wind::default(), |w| Wind {
            velocity: w.velocity,
            drag: w.drag,
        })
}

/// Where `id`'s garment is worn: the entity whose pose skins it (itself, or the nearest ancestor
/// posed on the same skin), its world matrix and its palette moved into the world.
pub(crate) fn wearer(world: &World, id: EntityId) -> Result<Worn, String> {
    let skin = &world
        .get::<Skinned>(id)
        .ok_or("the wearer has no Skinned mesh")?
        .skin;
    let skeleton = world
        .resource::<Arc<AnimLibrary>>()
        .and_then(|l| l.shared_skeleton(skin))
        .ok_or("no skeleton for the wearer's skin (is [anim] on?)")?;
    let owner = pose_owner(world, id, skin);
    let rest = skeleton.rest_pose();
    let pose = world.get::<Pose>(owner).unwrap_or(&rest);
    let at = world_transform(world, owner).unwrap_or(Mat4::IDENTITY);
    Ok(Worn {
        owner,
        world: at,
        palette: world_palette(&skeleton, pose, at)?,
    })
}

/// The entity whose pose skins `id`: itself or its nearest ancestor on the skin `skin` with a
/// `Pose`; without one (a wearer that isn't animated, at its rest pose) the topmost entity of
/// that chain on the same skin (the bind mesh).
pub(crate) fn pose_owner(
    world: &World,
    id: EntityId,
    skin: &concordia_assets::AssetRef,
) -> EntityId {
    let mut seen = BTreeSet::new();
    let (mut at, mut top) = (Some(id), id);
    while let Some(e) = at.filter(|e| seen.insert(*e)) {
        if world.get::<Skinned>(e).is_none_or(|s| s.skin != *skin) {
            break;
        }
        if world.get::<Pose>(e).is_some() {
            return e;
        }
        top = e;
        at = world.get::<Parent>(e).map(|p| p.0);
    }
    top
}

/// The skinning palette of `pose`, each matrix moved by `at` into the world.
pub(crate) fn world_palette(
    skeleton: &Skeleton,
    pose: &Pose,
    at: Mat4,
) -> Result<Vec<Mat4>, String> {
    let palette = skeleton.palette(pose).map_err(|e| e.to_string())?;
    Ok(palette.into_iter().map(|m| at * m).collect())
}

/// The simulation mesh skinned by `palette` (world space).
pub(crate) fn skin(sim: &MeshData, palette: &[Mat4]) -> Result<Vec<Vec3>, String> {
    skin_vertices(sim, palette)
        .map(|s| s.positions)
        .map_err(|e| e.to_string())
}

/// What the cloth meets this step: its posed body proxies, the world's solid bodies around it,
/// and the wind.
fn surroundings(
    world: &World,
    proxies: Option<&Arc<BodyProxies>>,
    palette: &[Mat4],
    skinned: &[Vec3],
    wind: Wind,
) -> Result<Surroundings, String> {
    let mut colliders: Vec<Primitive> = match proxies {
        Some(p) => p.pose(palette).map_err(|e| e.to_string())?,
        None => Vec::new(),
    };
    if let Some(physics) = world.resource::<PhysicsQueries>() {
        let (lo, hi) = bounds(skinned);
        let reach = Vec3::splat(REACH);
        colliders.extend(
            QueryColliders(physics)
                .colliders_near(lo - reach, hi + reach)
                .map_err(|e| e.to_string())?,
        );
    }
    Ok(Surroundings {
        colliders,
        wind,
        ..Surroundings::default()
    })
}

/// The play world's bodies as colliders (every layer).
struct QueryColliders<'a>(&'a PhysicsQueries);

impl ColliderSource for QueryColliders<'_> {
    fn colliders_near(&self, min: Vec3, max: Vec3) -> Result<Vec<Primitive>, ClothError> {
        let bodies = self
            .0
            .bodies_in_box(min, max, LayerMask::ALL)
            .map_err(|e| ClothError::Invalid(e.to_string()))?;
        let mut out = Vec::new();
        for body in &bodies {
            out.extend(crate::world::primitives(body)?);
        }
        Ok(out)
    }
}

fn bounds(points: &[Vec3]) -> (Vec3, Vec3) {
    points.iter().fold(
        (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
        |(lo, hi), p| (lo.min(*p), hi.max(*p)),
    )
}

/// The garment's `ClothRenderer`: its positions in its wearer's space, drawn with the entity's
/// own mesh and material.
fn drawn(
    world: &World,
    id: EntityId,
    prepared: &Prepared,
    live: &Live,
    at: &Worn,
) -> Result<ClothRenderer, String> {
    let mesh = world
        .get::<MeshRenderer>(id)
        .cloned()
        .unwrap_or_else(|| MeshRenderer {
            mesh: prepared
                .garment
                .source
                .parse()
                .unwrap_or_else(|_| MeshRenderer::default().mesh),
            ..MeshRenderer::default()
        });
    let to_space = at.world.inverse();
    Ok(ClothRenderer {
        mesh,
        space: Some(at.owner),
        positions: live
            .state
            .positions
            .iter()
            .map(|p| to_space.transform_point3(*p))
            .collect(),
        binding: prepared.binding.clone(),
    })
}

/// The garment's summary this tick.
fn status(live: &Live, skinned: &[Vec3], colliders: usize) -> ClothStatus {
    let s = &live.state;
    let backend = if live.simulation.on_gpu() {
        "gpu"
    } else {
        "cpu"
    };
    ClothStatus {
        backend: backend.to_owned(),
        vertices: s.positions.len() as u32,
        anchors: live.prepared.anchors,
        ticks: live.ticks,
        colliders: colliders as u32,
        max_speed: s.velocities.iter().map(|v| v.length()).fold(0.0, f32::max),
        max_from_skin: s
            .positions
            .iter()
            .zip(skinned)
            .map(|(p, k)| p.distance(*k))
            .fold(0.0, f32::max),
        error: live.failed.clone(),
        gpu_ms: live.simulation.gpu_ms(),
    }
}
