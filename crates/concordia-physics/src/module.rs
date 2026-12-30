//! The physics engine module: components, a Jolt world per play session, and `physics.raycast` (ADR-0046).

use std::collections::BTreeSet;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex};

use concordia_api::{
    ApiError, ApiErrorKind, CallCtx, Engine, EngineModule, Method, MethodInfo, PlaySetup, WorldSel,
};
use concordia_core::id::EntityId;
use concordia_core::math::{Ray, Vec3};
use concordia_reflect::{Reflect, RegistryError, TypeRegistry};
use concordia_script_protocol::body::BodyQueue;
use concordia_terra::{
    NetRunRole, Phase, PredictedState, PredictedStates, SavedState, Schedule, SystemCtx, World,
    register_component, system,
};
use serde::{Deserialize, Serialize};

use crate::components::{CharacterController, CharacterMotion, Collider, RigidBody};
use crate::events::{ContactBegan, ContactEnded, ContactImpact};
use crate::layers::{LayerMask, PhysicsLayer};
use crate::runtime::PhysicsRuntime;
use crate::settings::PhysicsSettings;

/// Most threads a physics step uses (results are identical for any count).
const MAX_THREADS: usize = 8;

/// The play session's physics world, shared by the step system and `physics.raycast`.
#[derive(Debug, Clone)]
struct SharedRuntime(Arc<Mutex<PhysicsRuntime>>);

/// Read-only physics queries for processors (a play resource sharing the play session's runtime;
/// not hashed). Queries see the bodies as of the last physics step.
#[derive(Debug, Clone)]
pub struct PhysicsQueries(SharedRuntime);

impl PhysicsQueries {
    /// The most threads a physics step uses (none when the lock is poisoned: one).
    pub fn threads(&self) -> NonZeroUsize {
        self.0.0.lock().map_or(NonZeroUsize::MIN, |r| r.threads())
    }

    /// The nearest body hit within `max_distance` on `layers`.
    pub fn raycast(
        &self,
        ray: &Ray,
        max_distance: f32,
        layers: LayerMask,
    ) -> Option<crate::runtime::RayHit> {
        self.0.0.lock().ok()?.raycast(ray, max_distance, layers)
    }

    /// A trace's hits ([`PhysicsRuntime::trace`]). With `filter.seen_by`, as that player saw the
    /// world (M22 22.3c); [`Rewind`](crate::PhysicsError::Rewind) says why it can't.
    pub fn trace(&self, trace: &crate::Trace) -> Result<Vec<crate::RayHit>, crate::PhysicsError> {
        self.runtime()?.trace_as_seen(trace)
    }

    /// The entities a shape overlaps ([`PhysicsRuntime::overlap`]), with `filter.seen_by` as for
    /// [`trace`](Self::trace).
    pub fn overlap(
        &self,
        shape: crate::QueryShape,
        at: Vec3,
        rotation: concordia_core::math::Quat,
        filter: &crate::QueryFilter,
    ) -> Result<Vec<EntityId>, crate::PhysicsError> {
        self.runtime()?.overlap_as_seen(shape, at, rotation, filter)
    }

    /// The locked runtime; an error when the lock is poisoned.
    fn runtime(&self) -> Result<std::sync::MutexGuard<'_, PhysicsRuntime>, crate::PhysicsError> {
        self.0.0.lock().map_err(|_| {
            crate::PhysicsError::Invalid("the physics world's lock is poisoned".into())
        })
    }

    /// The solid bodies on `layers` overlapping the box from `min` to `max`
    /// ([`PhysicsRuntime::bodies_in_box`]).
    pub fn bodies_in_box(
        &self,
        min: Vec3,
        max: Vec3,
        layers: LayerMask,
    ) -> Result<Vec<crate::NearbyBody>, crate::PhysicsError> {
        self.runtime()?.bodies_in_box(min, max, layers)
    }
}

/// Moves, saves and restores single characters of the play session (a play resource, not hashed):
/// what a client's prediction re-runs (M22, ADR-0462). Clone it out of the world to use it.
#[derive(Debug, Clone)]
pub struct PhysicsCharacters(PhysicsQueries);

impl PhysicsCharacters {
    /// Moves one character ([`PhysicsRuntime::move_character`]).
    pub fn move_character(
        &self,
        world: &mut World,
        entity: EntityId,
        dt: f32,
    ) -> Result<(), crate::PhysicsError> {
        self.0.runtime()?.move_character(world, entity, dt)
    }

    /// One character's simulation state ([`PhysicsRuntime::save_character`]).
    pub fn save(&self, entity: EntityId) -> Result<crate::SavedCharacter, crate::PhysicsError> {
        self.0.runtime()?.save_character(entity)
    }

    /// Puts a character back to a saved state ([`PhysicsRuntime::restore_character`]).
    pub fn restore(&self, saved: &crate::SavedCharacter) -> Result<(), crate::PhysicsError> {
        self.0.runtime()?.restore_character(saved)
    }

    /// Puts a character where its components say the server's is
    /// ([`PhysicsRuntime::correct_character`]).
    pub fn correct(&self, world: &World, entity: EntityId) -> Result<(), crate::PhysicsError> {
        self.0.runtime()?.correct_character(world, entity)
    }

    /// Puts bodies back where `world` says ([`PhysicsRuntime::follow_world`]), undoing the
    /// velocity that moved characters gave the bodies they pushed.
    pub fn follow_world(
        &self,
        world: &World,
        dt: f32,
    ) -> Result<crate::TickReport, crate::PhysicsError> {
        Ok(self.0.runtime()?.follow_world(world, dt))
    }
}

/// A client's prediction rewinds characters with their components (M22 22.3a, ADR-0462).
impl PredictedState for PhysicsCharacters {
    fn save(&self, _: &World, entity: EntityId) -> Option<SavedState> {
        let runtime = self.0.runtime().ok()?;
        let saved = runtime.save_character(entity).ok()?;
        Some(Arc::new(saved))
    }

    fn restore(&self, _: &World, _: EntityId, saved: &SavedState) -> Result<(), String> {
        let saved = saved
            .downcast_ref::<crate::SavedCharacter>()
            .ok_or("not a saved character")?;
        PhysicsCharacters::restore(self, saved).map_err(|e| e.to_string())
    }

    fn correct(&self, world: &World, entity: EntityId) -> Result<(), String> {
        if world.get::<CharacterController>(entity).is_none() {
            return Ok(());
        }
        PhysicsCharacters::correct(self, world, entity).map_err(|e| e.to_string())
    }

    fn settle(&self, world: &World, dt: f32) -> Result<(), String> {
        self.follow_world(world, dt)
            .map(drop)
            .map_err(|e| e.to_string())
    }
}

/// Registers physics components and steps Jolt in every play world.
#[derive(Debug, Clone, Default)]
pub struct PhysicsModule {
    settings: PhysicsSettings,
}

impl PhysicsModule {
    /// A module using `settings` for every play session.
    pub fn new(settings: PhysicsSettings) -> Self {
        Self { settings }
    }
}

impl EngineModule for PhysicsModule {
    fn name(&self) -> &'static str {
        "physics"
    }

    fn register_types(&self, registry: &mut TypeRegistry) -> Result<(), RegistryError> {
        register_component::<RigidBody>(registry)?;
        register_component::<Collider>(registry)?;
        register_component::<CharacterController>(registry)?;
        register_component::<CharacterMotion>(registry)?;
        register_component::<crate::CharacterLaunch>(registry)?;
        register_component::<crate::CharacterMover>(registry)?;
        register_component::<crate::MoveInput>(registry)?;
        register_component::<crate::CharacterState>(registry)?;
        // Signals, so gameplay modules can receive them by name (2.10c.1).
        register_component::<ContactBegan>(registry)?;
        register_component::<ContactImpact>(registry)?;
        register_component::<crate::ContactReports>(registry)?;
        register_component::<crate::Impulse>(registry)?;
        register_component::<crate::Sleep>(registry)?;
        register_component::<crate::PhysicsDisabled>(registry)?;
        register_component::<crate::CollisionExceptions>(registry)?;
        register_component::<crate::Teleport>(registry)?;
        register_component::<crate::OverlapEvents>(registry)?;
        register_component::<crate::OverlapBegan>(registry)?;
        register_component::<crate::OverlapEnded>(registry)?;
        register_component::<crate::SleepChanged>(registry)?;
        register_component::<crate::CursorOverEvents>(registry)?;
        register_component::<crate::CursorOver>(registry)?;
        register_component::<crate::CursorOut>(registry)?;
        register_component::<crate::NotPickable>(registry)?;
        register_component::<ContactEnded>(registry)
    }

    fn methods(&self) -> Vec<MethodInfo> {
        vec![MethodInfo::of::<PhysicsRaycast>()]
    }

    fn start_play_in(&self, engine: &mut Engine, world: &mut World) -> Result<PlaySetup, ApiError> {
        self.play_on(world, engine.threads())
    }
}

impl PhysicsModule {
    /// Gives `world` a Jolt world and its queries, stepping on up to `threads` (at most 8); the
    /// systems that run it are in the returned setup's schedule.
    pub fn play_on(&self, world: &mut World, threads: NonZeroUsize) -> Result<PlaySetup, ApiError> {
        let threads =
            NonZeroUsize::new(threads.get().min(MAX_THREADS)).unwrap_or(NonZeroUsize::MIN);
        let runtime = PhysicsRuntime::new(self.settings.clone(), threads)
            .map_err(|e| ApiError::new(ApiErrorKind::Internal, e.to_string()))?;
        let shared = SharedRuntime(Arc::new(Mutex::new(runtime)));
        world.insert_resource(PhysicsQueries(shared.clone()));
        let characters = PhysicsCharacters(PhysicsQueries(shared.clone()));
        PredictedStates::register(world, characters.clone());
        world.insert_resource(characters.clone());
        crate::script::serve(world, PhysicsQueries(shared.clone()));
        let mut schedule = Schedule::new();
        // Right before the step, which moves what it steers.
        schedule.add_in(Phase::Physics, crate::mover::mover_system(characters));
        schedule.add_in(Phase::Physics, step_system(shared.clone()));
        schedule.add_in(Phase::Physics, follow_system(shared.clone()));
        schedule.add_in(Phase::PrePhysics, crate::cursor::cursor_system());
        schedule.add_tick_end_system(poses_system(shared.clone()));
        Ok(PlaySetup {
            schedule,
            state: Some(Box::new(shared)),
        })
    }
}

/// The fixed-step system: sync, step, write back; invalid bodies are logged once each. Server-only
/// in a networked session.
fn step_system(shared: SharedRuntime) -> impl concordia_terra::System {
    let mut warned: BTreeSet<EntityId> = BTreeSet::new();
    system(
        "physics.step",
        move |world: &mut World, ctx: &SystemCtx<'_>| {
            // A paused game doesn't step physics (Unreal's paused world; M21 21.27).
            if concordia_terra::is_paused(world) {
                return;
            }
            let Ok(mut runtime) = shared.0.lock() else {
                return;
            };
            match runtime.tick(world, ctx.dt) {
                Ok(report) => warn_rejected(&mut warned, report),
                Err(e) => {
                    tracing::error!(target: "concordia::physics", error = %e, "physics step failed")
                }
            }
        },
    )
    // The server simulates; clients take transforms from snapshots (M22 22.2c).
    .server_only()
}

/// A client's counterpart of the step: bodies and characters follow their replicated poses, so
/// queries and predicted moves see the world. It does nothing standalone, where the step runs.
fn follow_system(shared: SharedRuntime) -> impl concordia_terra::System {
    let mut warned: BTreeSet<EntityId> = BTreeSet::new();
    system(
        "physics.follow",
        move |world: &mut World, ctx: &SystemCtx<'_>| {
            if ctx.role != NetRunRole::Client {
                return;
            }
            // Only the server's step applies scripts' body changes; here they would pile up.
            if let Some(queue) = world.resource_mut::<BodyQueue>() {
                queue.0.clear();
            }
            if let Ok(mut runtime) = shared.0.lock() {
                warn_rejected(&mut warned, runtime.follow_world(world, ctx.dt));
            }
        },
    )
    .client_only()
}

/// Keeps where moving bodies ended the tick, on a server that rewinds queries (M22 22.3c).
fn poses_system(shared: SharedRuntime) -> impl concordia_terra::System {
    system(
        "physics.poses",
        move |world: &mut World, ctx: &SystemCtx<'_>| {
            if let Ok(mut runtime) = shared.0.lock() {
                runtime.record_poses(world, ctx.dt);
            }
        },
    )
    .server_only()
}

/// Logs each entity a tick skipped, once.
fn warn_rejected(warned: &mut BTreeSet<EntityId>, report: crate::TickReport) {
    for (entity, reason) in report.rejected {
        if warned.insert(entity) {
            tracing::warn!(target: "concordia::physics", %entity, reason, "body skipped");
        }
    }
}

/// Cast a ray against physics bodies (edit or play world) and return the nearest hit, if any.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PhysicsRaycast;

/// `physics.raycast` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct RaycastParams {
    /// Ray start, world space.
    pub origin: Vec3,
    /// Ray direction (any non-zero length).
    pub direction: Vec3,
    /// Longest hit distance in meters.
    #[reflect(range(min = 0.0, max = 1000000.0))]
    pub max_distance: f32,
    /// Layers to hit (default: all).
    pub layers: Option<Vec<u8>>,
    /// Which world (default edit; play uses the running simulation).
    pub world: Option<WorldSel>,
}

/// One hit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RaycastHit {
    /// Entity id hit.
    pub entity: String,
    /// World-space hit point.
    pub point: Vec3,
    /// Surface normal.
    pub normal: Vec3,
    /// Distance from the origin.
    pub distance: f32,
}

/// `physics.raycast` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RaycastResult {
    /// The nearest hit, or null.
    pub hit: Option<RaycastHit>,
}

impl Method for PhysicsRaycast {
    const NAME: &'static str = "physics.raycast";
    const MUTATES: bool = false;
    type Params = RaycastParams;
    type Result = RaycastResult;

    fn call(engine: &mut Engine, _: &CallCtx, p: RaycastParams) -> Result<RaycastResult, ApiError> {
        let ray =
            Ray::new(p.origin, p.direction).map_err(|e| invalid(&e.to_string(), "/direction"))?;
        let mask = mask(p.layers.as_deref())?;
        if !(p.max_distance.is_finite() && p.max_distance > 0.0) {
            return Err(invalid("max_distance must be positive", "/max_distance"));
        }
        let hit = match p.world.unwrap_or_default() {
            WorldSel::play => play_raycast(engine, &ray, p.max_distance, mask)?,
            WorldSel::edit => edit_raycast(engine, &ray, p.max_distance, mask)?,
        };
        Ok(RaycastResult {
            hit: hit.map(|h| RaycastHit {
                entity: h.entity.to_string(),
                point: h.point,
                normal: h.normal,
                distance: h.distance,
            }),
        })
    }
}

fn play_raycast(
    engine: &Engine,
    ray: &Ray,
    max: f32,
    mask: LayerMask,
) -> Result<Option<crate::runtime::RayHit>, ApiError> {
    engine.world(WorldSel::play)?;
    let shared = engine
        .play_state::<SharedRuntime>()
        .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "physics module not started"))?;
    let runtime = shared
        .0
        .lock()
        .map_err(|_| ApiError::new(ApiErrorKind::Internal, "physics runtime poisoned"))?;
    Ok(runtime.raycast(ray, max, mask))
}

fn edit_raycast(
    engine: &Engine,
    ray: &Ray,
    max: f32,
    mask: LayerMask,
) -> Result<Option<crate::runtime::RayHit>, ApiError> {
    let world = engine.world(WorldSel::edit)?;
    let mut settings = PhysicsSettings::default();
    settings.max_bodies = u32::try_from(world.len().max(1))
        .unwrap_or(u32::MAX)
        .min(65_536);
    let (runtime, _) = PhysicsRuntime::snapshot(world, settings)
        .map_err(|e| ApiError::new(ApiErrorKind::Internal, e.to_string()))?;
    Ok(runtime.raycast(ray, max, mask))
}

fn mask(layers: Option<&[u8]>) -> Result<LayerMask, ApiError> {
    let Some(layers) = layers else {
        return Ok(LayerMask::ALL);
    };
    layers
        .iter()
        .enumerate()
        .try_fold(LayerMask::NONE, |m, (i, l)| {
            PhysicsLayer::new(*l)
                .map(|layer| m.with(layer))
                .ok_or_else(|| {
                    invalid(
                        &format!("layer {l} is not in 0..=15"),
                        &format!("/layers/{i}"),
                    )
                })
        })
}

fn invalid(message: &str, pointer: &str) -> ApiError {
    ApiError::new(ApiErrorKind::InvalidParams, message.to_owned()).at(pointer.to_owned())
}
