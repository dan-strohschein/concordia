//! The Jolt world beside a Terra world: sync in, step, sync out, events. Deterministic: entities are
//! always visited in `EntityId` order and events are sorted.

use std::collections::BTreeMap;
use std::num::NonZeroUsize;

use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Ray, Vec3};
use concordia_scene::builtin::{Parent, Transform, Velocity, world_transform};
use concordia_script_protocol::body::{BodyOp, BodyQueue, CollisionExceptions, Teleport};
use concordia_terra::{InactiveInHierarchy, World};
use jolt_sys as j;

use crate::components::{
    BodyKind, CharacterController, CharacterLaunch, CharacterMotion, CharacterState, Collider,
    ColliderShape, GroundState, RigidBody,
};
use crate::components::{ContactReports, Impulse, PhysicsDisabled, Sleep};
use crate::error::PhysicsError;
use crate::events::{ContactBegan, ContactEnded, ContactImpact};
use crate::jolt::{
    BodyId, CharacterContacts, Hit, JoltCharacter, JoltWorld, QueryFilter as RawFilter,
};
use crate::layers::{CollisionGroups, LayerMask};
use crate::query::{QueryFilter, QueryShape, Trace, ignored_users};
use crate::settings::PhysicsSettings;

/// What a tick could not simulate.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TickReport {
    /// Entities whose body or character was invalid, with the reason (they are skipped).
    pub rejected: Vec<(EntityId, String)>,
}

/// A raycast hit on an entity's body.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayHit {
    /// The entity hit.
    pub entity: EntityId,
    /// World-space hit point.
    pub point: Vec3,
    /// Surface normal at the hit.
    pub normal: Vec3,
    /// Distance from the ray origin.
    pub distance: f32,
}

/// A body whose bounds overlap a query box ([`PhysicsRuntime::bodies_in_box`]).
#[derive(Debug, Clone, PartialEq)]
pub struct NearbyBody {
    /// Its entity.
    pub entity: EntityId,
    /// Its collider.
    pub collider: Collider,
    /// Its position now.
    pub position: Vec3,
    /// Its rotation now.
    pub rotation: Quat,
}

/// blake3 of every body and character state, in `EntityId` order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StateHash(pub [u8; 32]);

impl std::fmt::Display for StateHash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}

/// Authoring data a body was built from; a change rebuilds the body.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Source {
    pub(crate) body: RigidBody,
    pub(crate) collider: Collider,
    /// Only for static bodies (dynamic ones own their transform; kinematic ones are moved).
    fixed_at: Option<(Vec3, Quat)>,
}

#[derive(Debug)]
struct Tracked {
    id: BodyId,
    user: u64,
    source: Source,
}

mod overlaps;
mod sleep;
mod teleport;

/// Jolt's world for one Terra world. Field order matters: characters drop before the world.
#[derive(Debug)]
pub struct PhysicsRuntime {
    characters: BTreeMap<EntityId, JoltCharacter>,
    /// Each character's inner-body user id.
    character_users: BTreeMap<EntityId, u64>,
    /// Launch speeds for the next character move, taken from `CharacterLaunch`.
    launches: BTreeMap<EntityId, f32>,
    bodies: BTreeMap<EntityId, Tracked>,
    users: BTreeMap<u64, EntityId>,
    next_user: u64,
    /// The body pairs Jolt was last told to ignore (M21 21.37).
    ignored: Vec<(BodyId, BodyId)>,
    /// Each layer's collide mask, from the settings (sensors' overlap queries, M21 21.38).
    collide: [u16; crate::layers::PhysicsLayer::COUNT as usize],
    threads: NonZeroUsize,
    jolt: JoltWorld,
    /// Each dynamic body's sleeping state after the last step (M21 21.91).
    asleep: BTreeMap<EntityId, bool>,
}

impl PhysicsRuntime {
    /// An empty physics world using up to `threads` threads per step.
    pub fn new(settings: PhysicsSettings, threads: NonZeroUsize) -> Result<Self, PhysicsError> {
        Ok(Self {
            characters: BTreeMap::new(),
            character_users: BTreeMap::new(),
            launches: BTreeMap::new(),
            bodies: BTreeMap::new(),
            users: BTreeMap::new(),
            next_user: 0,
            ignored: Vec::new(),
            collide: settings.matrix(),
            threads,
            jolt: JoltWorld::new(&settings, threads)?,
            asleep: BTreeMap::new(),
        })
    }

    /// The most threads a step uses.
    pub fn threads(&self) -> NonZeroUsize {
        self.threads
    }

    /// A physics world mirroring `world`'s bodies without stepping (e.g. to raycast the edit world).
    pub fn snapshot(
        world: &World,
        settings: PhysicsSettings,
    ) -> Result<(Self, TickReport), PhysicsError> {
        let mut runtime = Self::new(settings, NonZeroUsize::MIN)?;
        let rejected = runtime.sync_bodies(world, None);
        Ok((runtime, TickReport { rejected }))
    }

    /// One fixed step: bodies in, simulate, characters move, transforms and events out.
    pub fn tick(&mut self, world: &mut World, dt: f32) -> Result<TickReport, PhysicsError> {
        let mut rejected = self.sync_bodies(world, Some(dt));
        rejected.extend(self.sync_characters(world));
        self.apply_requests(world);
        self.apply_body_queue(world, dt);
        self.sync_exceptions(world);
        self.jolt.step(dt)?;
        self.move_characters(world, dt);
        self.write_back(world);
        self.carry_attached(world);
        self.raise_contacts(world);
        self.raise_overlaps(world);
        self.raise_sleep(world);
        Ok(TickReport { rejected })
    }

    /// Bodies in the Jolt world.
    pub fn body_count(&self) -> usize {
        self.bodies.len()
    }

    /// The nearest solid body hit within `max_distance` on `layers` (no sensors, no characters).
    pub fn raycast(&self, ray: &Ray, max_distance: f32, layers: LayerMask) -> Option<RayHit> {
        if !(max_distance.is_finite() && max_distance > 0.0) {
            return None;
        }
        let trace = Trace {
            filter: QueryFilter {
                layers,
                characters: false,
                ..QueryFilter::default()
            },
            ..Trace::line(ray.origin(), ray.origin() + ray.dir() * max_distance)
        };
        self.trace(&trace).ok()?.into_iter().next()
    }

    /// A trace's hits (M21 21.27): the nearest, or every body's nearest by distance then entity.
    /// A hit at distance 0 started inside the body.
    pub fn trace(&self, trace: &Trace) -> Result<Vec<RayHit>, PhysicsError> {
        let delta = trace.delta()?;
        let ignore = ignored_users(&trace.filter.ignore, |e| self.users_of(e));
        let filter = raw_filter(&trace.filter, &ignore);
        let hits = match trace.shape {
            QueryShape::Line => self.jolt.cast_ray(trace.from, delta, &filter, trace.multi),
            shape => {
                let posed = shape.posed(trace.from, trace.rotation)?;
                self.jolt.cast_shape(&posed, delta, &filter, trace.multi)
            }
        };
        let length = delta.length();
        let mut found: Vec<RayHit> = hits
            .into_iter()
            .filter_map(|h| self.ray_hit(h, length))
            .collect();
        found.sort_by(|a, b| {
            a.distance
                .total_cmp(&b.distance)
                .then(a.entity.cmp(&b.entity))
        });
        found.dedup_by_key(|h| h.entity);
        Ok(found)
    }

    /// The entities whose bodies `shape` overlaps at `at` turned by `rotation`, in entity order
    /// (M21 21.27; Unreal's `OverlapMultiByChannel`, Godot's `intersect_shape`).
    pub fn overlap(
        &self,
        shape: QueryShape,
        at: Vec3,
        rotation: Quat,
        filter: &QueryFilter,
    ) -> Result<Vec<EntityId>, PhysicsError> {
        let posed = shape.posed(at, rotation)?;
        let ignore = ignored_users(&filter.ignore, |e| self.users_of(e));
        let raw = raw_filter(filter, &ignore);
        let mut found: Vec<EntityId> = self
            .jolt
            .collide_shape(&posed, &raw)
            .into_iter()
            .filter_map(|user| self.users.get(&user).copied())
            .collect();
        found.sort_unstable();
        found.dedup();
        Ok(found)
    }

    /// A shim hit as a [`RayHit`] (none if its user is unknown).
    fn ray_hit(&self, hit: Hit, length: f32) -> Option<RayHit> {
        Some(RayHit {
            entity: *self.users.get(&hit.user)?,
            point: hit.point,
            normal: hit.normal,
            distance: hit.fraction * length,
        })
    }

    /// The user ids `entity` has now: its body's and its character's.
    fn users_of(&self, entity: EntityId) -> Vec<u64> {
        let body = self.bodies.get(&entity).map(|t| t.user);
        body.into_iter()
            .chain(self.character_users.get(&entity).copied())
            .collect()
    }

    /// The solid bodies on `layers` whose bounds overlap the box from `min` to `max`, in entity
    /// order (Jolt's broad phase; sensors and characters' inner bodies are left out).
    pub fn bodies_in_box(
        &self,
        min: Vec3,
        max: Vec3,
        layers: LayerMask,
    ) -> Result<Vec<NearbyBody>, PhysicsError> {
        let finite = min.is_finite() && max.is_finite();
        if !finite || min.cmpgt(max).any() {
            return Err(PhysicsError::Invalid(format!(
                "the box must be finite with min at most max, got {min} to {max}"
            )));
        }
        let mut near: Vec<NearbyBody> = self
            .jolt
            .overlap_box(min, max, layers.0)
            .into_iter()
            .filter_map(|user| self.nearby(*self.users.get(&user)?))
            .collect();
        near.sort_by_key(|b| b.entity);
        Ok(near)
    }

    /// `entity`'s body as a [`NearbyBody`] (none for characters).
    fn nearby(&self, entity: EntityId) -> Option<NearbyBody> {
        let tracked = self.bodies.get(&entity)?;
        let state = self.jolt.state(tracked.id)?;
        Some(NearbyBody {
            entity,
            collider: tracked.source.collider.clone(),
            position: state.position,
            rotation: state.rotation,
        })
    }

    /// Hash of every body and character state, in `EntityId` order.
    pub fn state_hash(&self) -> StateHash {
        let mut hasher = blake3::Hasher::new();
        for (entity, tracked) in &self.bodies {
            hasher.update(entity.to_string().as_bytes());
            if let Some(s) = self.jolt.state(tracked.id) {
                let floats = [
                    s.position.to_array(),
                    s.linear.to_array(),
                    s.angular.to_array(),
                ];
                floats.iter().flatten().for_each(|x| {
                    hasher.update(&x.to_bits().to_le_bytes());
                });
                s.rotation.to_array().iter().for_each(|x| {
                    hasher.update(&x.to_bits().to_le_bytes());
                });
            }
        }
        for (entity, character) in &self.characters {
            hasher.update(entity.to_string().as_bytes());
            character.position().to_array().iter().for_each(|x| {
                hasher.update(&x.to_bits().to_le_bytes());
            });
        }
        StateHash(*hasher.finalize().as_bytes())
    }

    /// Jolt's body state, for restoring later with the same bodies.
    pub fn save_state(&self) -> Vec<u8> {
        self.jolt.save()
    }

    /// Restores [`save_state`](Self::save_state) output; the body set must be unchanged.
    pub fn restore_state(&mut self, data: &[u8]) -> Result<(), PhysicsError> {
        match self.jolt.restore(data) {
            true => Ok(()),
            false => Err(PhysicsError::Restore),
        }
    }

    /// Creates, rebuilds, moves and removes bodies to match the world.
    fn sync_bodies(&mut self, world: &World, dt: Option<f32>) -> Vec<(EntityId, String)> {
        let wanted: BTreeMap<EntityId, (Transform, Source)> = world
            .entity_ids_sorted()
            .into_iter()
            .filter_map(|id| source_of(world, id).map(|s| (id, s)))
            .collect();
        let gone: Vec<EntityId> = self
            .bodies
            .iter()
            .filter(|(id, t)| wanted.get(id).is_none_or(|(_, s)| *s != t.source))
            .map(|(id, _)| *id)
            .collect();
        for id in gone {
            if let Some(tracked) = self.bodies.remove(&id) {
                self.jolt.remove(tracked.id);
            }
        }
        let mut rejected = Vec::new();
        for (entity, (transform, source)) in wanted {
            match self.bodies.get(&entity) {
                Some(tracked) => {
                    let teleport = world.get::<Teleport>(entity).copied();
                    self.follow(tracked.id, &source, &transform, teleport, dt);
                }
                None => match self.create_body(world, entity, &transform, source) {
                    Ok(()) => {}
                    Err(reason) => rejected.push((entity, reason)),
                },
            }
        }
        rejected
    }

    /// Scripts' queued body changes (M21 21.37), in the order they were made: impulses and
    /// forces (`force × dt`) on dynamic bodies, and collision exception edits.
    fn apply_body_queue(&mut self, world: &mut World, dt: f32) {
        let queued = match world.resource_mut::<BodyQueue>() {
            Some(queue) if !queue.0.is_empty() => std::mem::take(&mut queue.0),
            _ => return,
        };
        for op in queued {
            match op {
                BodyOp::Impulse {
                    entity,
                    linear,
                    angular,
                } => self.push(entity, linear, angular),
                BodyOp::Force {
                    entity,
                    force,
                    torque,
                } => self.push(entity, force * dt, torque * dt),
                BodyOp::Ignore {
                    entity,
                    other,
                    ignore,
                } => set_exception(world, entity, other, ignore),
            }
        }
    }

    /// An impulse on `entity`'s body if it is dynamic.
    fn push(&mut self, entity: EntityId, linear: Vec3, angular: Vec3) {
        if let Some(tracked) = self.bodies.get(&entity)
            && tracked.source.body.kind == BodyKind::Dynamic
        {
            self.jolt.add_impulse(tracked.id, linear, angular);
        }
    }

    /// Tells Jolt which body pairs `CollisionExceptions` keep apart, when that changed.
    fn sync_exceptions(&mut self, world: &World) {
        let mut pairs: Vec<(BodyId, BodyId)> = Vec::new();
        for (entity, exceptions) in world.iter::<CollisionExceptions>() {
            let Some(a) = self.body_of(entity) else {
                continue;
            };
            for other in &exceptions.ignore {
                if let Some(b) = self.body_of(*other) {
                    pairs.push((a.min(b), a.max(b)));
                }
            }
        }
        pairs.sort_unstable();
        pairs.dedup();
        if pairs != self.ignored {
            self.jolt.set_ignored(&pairs);
            self.ignored = pairs;
        }
    }

    /// `entity`'s Jolt body: its rigid body, or its character's inner body.
    fn body_of(&self, entity: EntityId) -> Option<BodyId> {
        self.bodies
            .get(&entity)
            .map(|t| t.id)
            .or_else(|| self.characters.get(&entity).map(JoltCharacter::inner_body))
    }

    /// One-shot `Impulse` and `Sleep` requests, in entity order; each is removed once seen.
    fn apply_requests(&mut self, world: &mut World) {
        for entity in world.entity_ids_sorted() {
            if let Some(impulse) = world.get::<Impulse>(entity).copied() {
                if let Some(tracked) = self.bodies.get(&entity)
                    && tracked.source.body.kind == BodyKind::Dynamic
                {
                    self.jolt
                        .add_impulse(tracked.id, impulse.linear, impulse.angular);
                }
                let _ = world.remove::<Impulse>(entity);
            }
            if let Some(launch) = world.get::<CharacterLaunch>(entity).copied() {
                if self.characters.contains_key(&entity)
                    && launch.speed.is_finite()
                    && launch.speed > 0.0
                {
                    self.launches.insert(entity, launch.speed);
                }
                let _ = world.remove::<CharacterLaunch>(entity);
            }
            if world.get::<Teleport>(entity).is_some() {
                let _ = world.remove::<Teleport>(entity);
            }
            if world.get::<Sleep>(entity).is_some() {
                if let Some(tracked) = self.bodies.get(&entity) {
                    self.jolt.set_active(tracked.id, false);
                }
                let _ = world.remove::<Sleep>(entity);
            }
        }
    }

    fn create_body(
        &mut self,
        world: &World,
        entity: EntityId,
        t: &Transform,
        source: Source,
    ) -> Result<(), String> {
        validate(&source, t)?;
        let user = self.next_user;
        let velocity = world.get::<Velocity>(entity).copied().unwrap_or_default();
        let geometry = Geometry::of(&source.collider.shape);
        let desc = body_desc(user, t, &source, &velocity, &geometry);
        let id = self
            .jolt
            .add(&desc)
            .ok_or_else(|| match geometry.points.is_empty() {
                true => "Jolt rejected the body (world full?)".to_owned(),
                false => "Jolt rejected the body (a hull with no volume, or the world is full)"
                    .to_owned(),
            })?;
        self.next_user += 1;
        self.users.insert(user, entity);
        self.bodies.insert(entity, Tracked { id, user, source });
        Ok(())
    }

    fn sync_characters(&mut self, world: &World) -> Vec<(EntityId, String)> {
        type Wanted = (Vec3, CharacterController, Option<Teleport>);
        let wanted: BTreeMap<EntityId, Wanted> = world
            .entity_ids_sorted()
            .into_iter()
            .filter(|&id| in_physics(world, id))
            .filter_map(|id| {
                let t = world.get::<Transform>(id)?;
                let c = world.get::<CharacterController>(id)?;
                let teleport = world.get::<Teleport>(id).copied();
                Some((
                    id,
                    (t.translation + t.rotation * c.offset, c.clone(), teleport),
                ))
            })
            .collect();
        self.characters.retain(|id, _| wanted.contains_key(id));
        self.character_users.retain(|id, _| wanted.contains_key(id));
        let mut rejected = Vec::new();
        for (entity, (at, controller, teleport)) in wanted {
            if let Some(character) = self.characters.get_mut(&entity) {
                teleport::character(character, at, teleport);
                continue;
            }
            match self.create_character(entity, at, &controller) {
                Some(character) => {
                    self.characters.insert(entity, character);
                }
                None => rejected.push((
                    entity,
                    format!("invalid character controller {controller:?}"),
                )),
            }
        }
        rejected
    }

    /// A Jolt character whose inner body (seen only by sensors) reports contacts as `entity`.
    fn create_character(
        &mut self,
        entity: EntityId,
        at: Vec3,
        c: &CharacterController,
    ) -> Option<JoltCharacter> {
        let desc = j::CjCharacterDesc {
            height: c.height,
            radius: c.radius,
            max_slope_radians: c.max_slope_deg.to_radians(),
            step_height: c.step_height,
            position: at.to_array(),
            layer: c.layer.index()?,
            user: self.next_user,
            groups: raw_groups(c.groups),
        };
        let character = self.jolt.character(&desc)?;
        self.users.insert(self.next_user, entity);
        self.character_users.insert(entity, self.next_user);
        self.next_user += 1;
        Some(character)
    }

    fn move_characters(&mut self, world: &World, dt: f32) {
        let Self {
            characters,
            jolt,
            launches,
            ..
        } = self;
        let launches = std::mem::take(launches);
        for (entity, character) in characters.iter_mut() {
            let motion = world
                .get::<CharacterMotion>(*entity)
                .copied()
                .unwrap_or_default();
            let launch = launches.get(entity).copied().unwrap_or(0.0);
            jolt.move_character(character, motion.velocity, launch, dt);
        }
    }

    fn write_back(&self, world: &mut World) {
        let dynamic = self
            .bodies
            .iter()
            .filter(|(_, t)| t.source.body.kind == BodyKind::Dynamic)
            .map(|(entity, _)| *entity);
        // Characters' positions are Jolt's too: integrating a `Velocity` would read as a teleport.
        let driven = dynamic.chain(self.characters.keys().copied());
        world.insert_resource(concordia_scene::builtin::Driven::new(driven));
        for (entity, tracked) in &self.bodies {
            if tracked.source.body.kind != BodyKind::Dynamic {
                continue;
            }
            let Some(state) = self.jolt.state(tracked.id) else {
                continue;
            };
            if let Some(t) = world.get_mut::<Transform>(*entity) {
                t.translation = state.position;
                t.rotation = state.rotation;
            }
            let velocity = Velocity {
                linear: state.linear,
                angular: state.angular,
            };
            match world.get_mut::<Velocity>(*entity) {
                Some(v) => *v = velocity,
                None => {
                    let _ = world.insert(*entity, velocity);
                }
            }
        }
        for (entity, character) in &self.characters {
            let offset = world
                .get::<CharacterController>(*entity)
                .map_or(Vec3::ZERO, |c| c.offset);
            if let Some(t) = world.get_mut::<Transform>(*entity) {
                t.translation = character.position() - t.rotation * offset;
            }
            let state = self.character_state(character.contacts());
            match world.get_mut::<CharacterState>(*entity) {
                Some(s) => *s = state,
                None => {
                    let _ = world.insert(*entity, state);
                }
            }
        }
    }

    /// The shim's contact state as a [`CharacterState`].
    fn character_state(&self, c: CharacterContacts) -> CharacterState {
        let ground = match c.ground {
            j::CjGround_CJ_GROUND_ON_GROUND => GroundState::OnGround,
            j::CjGround_CJ_GROUND_ON_STEEP => GroundState::OnSteepGround,
            j::CjGround_CJ_GROUND_NOT_SUPPORTED => GroundState::NotSupported,
            _ => GroundState::InAir,
        };
        let floor = (ground != GroundState::InAir)
            .then(|| self.users.get(&c.ground_user).copied())
            .flatten();
        CharacterState {
            ground,
            on_floor: ground == GroundState::OnGround,
            floor_normal: c.ground_normal,
            floor,
            on_wall: c.wall_normal.is_some(),
            wall_normal: c.wall_normal.unwrap_or(Vec3::ZERO),
            on_ceiling: c.on_ceiling,
            velocity: c.velocity,
        }
    }

    /// Raises this step's contact changes as signals on both entities, in `(a, b)` id order.
    fn raise_contacts(&mut self, world: &mut World) {
        let mut contacts: Vec<Contact> = self
            .jolt
            .drain_events()
            .into_iter()
            .filter_map(|e| {
                let (x, y) = (*self.users.get(&e.a)?, *self.users.get(&e.b)?);
                let point = Vec3::from_array(e.point);
                // Jolt's normal pushes its `b`; here it pushes the higher entity id.
                let normal = Vec3::from_array(e.normal) * if x < y { 1.0 } else { -1.0 };
                let (started, sensor, strength) = (e.started, e.sensor, e.strength);
                Some((x.min(y), x.max(y), started, sensor, strength, point, normal))
            })
            .collect();
        contacts.sort_by_key(|c| (c.0, c.1, c.2, c.3));
        for (a, b, started, sensor, strength, point, normal) in contacts {
            for (on, other, normal) in [(a, b, -normal), (b, a, normal)] {
                if !started {
                    world.signal(on, ContactEnded { other, sensor });
                    continue;
                }
                world.signal(on, ContactBegan { other, sensor });
                let reports = world.get::<ContactReports>(on).copied();
                if reports.is_some_and(|r| !sensor && strength >= r.min_strength) {
                    world.signal(
                        on,
                        ContactImpact {
                            other,
                            strength,
                            point,
                            normal,
                        },
                    );
                }
            }
        }
    }
}

/// A contact change: the pair in id order, started, sensor, strength, point, and the normal that
/// pushes the higher id.
type Contact = (EntityId, EntityId, bool, bool, f32, Vec3, Vec3);

/// The shim's filter for `filter`, with `ignore` its ignored user ids.
fn raw_filter<'a>(filter: &QueryFilter, ignore: &'a [u64]) -> RawFilter<'a> {
    RawFilter {
        mask: filter.layers.0,
        groups: filter.groups,
        solids: filter.solids,
        sensors: filter.sensors,
        characters: filter.characters,
        ignore,
    }
}

/// Whether `id` takes part in physics: not `PhysicsDisabled` and not inactive (ADR-0442).
fn in_physics(world: &World, id: EntityId) -> bool {
    world.get::<PhysicsDisabled>(id).is_none() && world.get::<InactiveInHierarchy>(id).is_none()
}

pub(crate) fn source_of(world: &World, id: EntityId) -> Option<(Transform, Source)> {
    if !in_physics(world, id) {
        return None;
    }
    let local = *world.get::<Transform>(id)?;
    let body = world.get::<RigidBody>(id)?.clone();
    let t = match body.kind != BodyKind::Dynamic && world.get::<Parent>(id).is_some() {
        true => world_pose(world, id).unwrap_or(local),
        false => local,
    };
    let collider = world.get::<Collider>(id)?.clone();
    let fixed_at = (body.kind == BodyKind::Static).then_some((t.translation, t.rotation));
    Some((
        t,
        Source {
            body,
            collider,
            fixed_at,
        },
    ))
}

/// A child's pose in the world (M21 21.95): a static or kinematic body under a parent follows it,
/// as Unreal's attached components and Godot's bodies under a moving node do.
pub(crate) fn world_pose(world: &World, id: EntityId) -> Option<Transform> {
    let (scale, rotation, translation) =
        world_transform(world, id)?.to_scale_rotation_translation();
    Some(Transform {
        translation,
        rotation: rotation.normalize(),
        scale,
    })
}

/// The shim's groups of `groups` (none: ungrouped).
fn raw_groups(groups: Option<CollisionGroups>) -> j::CjGroups {
    let g = groups.unwrap_or(CollisionGroups::ALL);
    j::CjGroups {
        grouped: groups.is_some(),
        member: g.member,
        mask: g.mask,
    }
}

/// Points that can make a hull: at least 4, all finite (Jolt rejects flat ones).
fn hull(name: &str, points: &[Vec3]) -> Result<(), String> {
    match points.len() >= 4 && points.iter().all(|p| p.is_finite()) {
        true => Ok(()),
        false => Err(format!(
            "{name} needs at least 4 finite points, got {}",
            points.len()
        )),
    }
}

/// A collider's points flattened for the shim (kept alive while Jolt reads them).
#[derive(Default)]
struct Geometry {
    points: Vec<f32>,
    part_ends: Vec<u32>,
}

impl Geometry {
    fn of(shape: &ColliderShape) -> Self {
        let mut g = Self::default();
        let parts: &[Vec<Vec3>] = match shape {
            ColliderShape::ConvexHull { points } => std::slice::from_ref(points),
            ColliderShape::Compound { parts } => parts,
            ColliderShape::TriMesh {
                vertices,
                triangles,
            } => {
                g.mesh(vertices, triangles);
                return g;
            }
            ColliderShape::HeightField {
                width,
                depth,
                cell_size,
                heights,
            } => {
                let (vertices, triangles) =
                    crate::components::height_field_mesh(*width, *depth, *cell_size, heights);
                g.mesh(&vertices, &triangles);
                return g;
            }
            _ => &[],
        };
        for part in parts {
            g.points.extend(part.iter().flat_map(|p| p.to_array()));
            g.part_ends.push((g.points.len() / 3) as u32);
        }
        g
    }

    /// A triangle mesh: its vertices, and its indices as the parts list.
    fn mesh(&mut self, vertices: &[Vec3], triangles: &[[u32; 3]]) {
        self.points = vertices.iter().flat_map(|p| p.to_array()).collect();
        self.part_ends = triangles.iter().flatten().copied().collect();
    }
}

pub(crate) fn validate(source: &Source, t: &Transform) -> Result<(), String> {
    let positive = |name: &str, x: f32| match x.is_finite() && x > 0.0 {
        true => Ok(()),
        false => Err(format!("{name} must be a positive number, got {x}")),
    };
    match &source.collider.shape {
        ColliderShape::Box { half_extents } => half_extents
            .to_array()
            .iter()
            .try_for_each(|x| positive("box half_extents", *x)),
        ColliderShape::Sphere { radius } => positive("sphere radius", *radius),
        ColliderShape::Capsule {
            half_height,
            radius,
        }
        | ColliderShape::Cylinder {
            half_height,
            radius,
        } => positive("half_height", *half_height).and(positive("radius", *radius)),
        ColliderShape::ConvexHull { points } => hull("convex hull", points),
        ColliderShape::Compound { parts } if parts.is_empty() => {
            Err("a compound needs at least one part".to_owned())
        }
        ColliderShape::Compound { parts } => parts
            .iter()
            .enumerate()
            .try_for_each(|(i, p)| hull(&format!("compound part {i}"), p)),
        ColliderShape::TriMesh {
            vertices,
            triangles,
        } => crate::components::check_triangle_mesh(vertices, triangles, source.body.kind)
            .map_err(|e| e.to_string()),
        ColliderShape::HeightField {
            width,
            depth,
            cell_size,
            heights,
        } => crate::components::check_height_field(
            *width,
            *depth,
            *cell_size,
            heights,
            source.body.kind,
        )
        .map_err(|e| e.to_string()),
    }?;
    if source.collider.layer.index().is_none() {
        return Err(format!(
            "collider layer {} is not in 0..=15",
            source.collider.layer.0
        ));
    }
    if !t.translation.is_finite() || !t.rotation.is_finite() {
        return Err("transform is not finite".to_owned());
    }
    if !source.collider.rotation.is_finite() || source.collider.rotation.length() < 1e-6 {
        return Err("collider rotation must be a finite, non-zero quaternion".to_owned());
    }
    if source.body.inertia.is_some_and(|i| !i.is_finite()) {
        return Err("inertia must be finite".to_owned());
    }
    if source.body.kind == BodyKind::Dynamic && source.body.locks.bits() == 0x3f {
        return Err(
            "a dynamic body needs a free axis; make a body locked on every axis static \
                    or kinematic"
                .to_owned(),
        );
    }
    Ok(())
}

fn body_desc(user: u64, t: &Transform, s: &Source, v: &Velocity, g: &Geometry) -> j::CjBodyDesc {
    let (shape, dims) = match &s.collider.shape {
        ColliderShape::Box { half_extents } => {
            (j::CjShapeKind::CJ_SHAPE_BOX, half_extents.to_array())
        }
        ColliderShape::Sphere { radius } => (j::CjShapeKind::CJ_SHAPE_SPHERE, [*radius, 0.0, 0.0]),
        ColliderShape::ConvexHull { .. } => (j::CjShapeKind::CJ_SHAPE_CONVEX_HULL, [0.0; 3]),
        ColliderShape::Compound { .. } => (j::CjShapeKind::CJ_SHAPE_COMPOUND, [0.0; 3]),
        ColliderShape::TriMesh { .. } | ColliderShape::HeightField { .. } => {
            (j::CjShapeKind::CJ_SHAPE_MESH, [0.0; 3])
        }
        ColliderShape::Capsule {
            half_height,
            radius,
        } => (
            j::CjShapeKind::CJ_SHAPE_CAPSULE,
            [*half_height, *radius, 0.0],
        ),
        ColliderShape::Cylinder {
            half_height,
            radius,
        } => (
            j::CjShapeKind::CJ_SHAPE_CYLINDER,
            [*half_height, *radius, 0.0],
        ),
    };
    let ptr = |v: &[f32]| {
        if v.is_empty() {
            std::ptr::null()
        } else {
            v.as_ptr()
        }
    };
    let motion = match s.body.kind {
        BodyKind::Static => j::CjMotion::CJ_MOTION_STATIC,
        BodyKind::Kinematic => j::CjMotion::CJ_MOTION_KINEMATIC,
        BodyKind::Dynamic => j::CjMotion::CJ_MOTION_DYNAMIC,
    };
    j::CjBodyDesc {
        user,
        shape,
        dims,
        offset: s.collider.offset.to_array(),
        position: t.translation.to_array(),
        rotation: t.rotation.to_array(),
        linear_velocity: v.linear.to_array(),
        angular_velocity: v.angular.to_array(),
        motion,
        layer: s.collider.layer.0,
        sensor: s.collider.is_sensor,
        ccd: s.body.ccd,
        mass: s.body.mass.unwrap_or(0.0),
        friction: s.body.friction,
        restitution: s.body.restitution,
        linear_damping: s.body.linear_damping,
        angular_damping: s.body.angular_damping,
        gravity_scale: s.body.gravity_scale,
        points: ptr(&g.points),
        point_count: (g.points.len() / 3) as u32,
        part_ends: match &s.collider.shape {
            ColliderShape::Compound { .. }
            | ColliderShape::TriMesh { .. }
            | ColliderShape::HeightField { .. } => g.part_ends.as_ptr(),
            _ => std::ptr::null(),
        },
        part_count: match &s.collider.shape {
            ColliderShape::Compound { .. }
            | ColliderShape::TriMesh { .. }
            | ColliderShape::HeightField { .. } => g.part_ends.len() as u32,
            _ => 0,
        },
        offset_rotation: s.collider.rotation.to_array(),
        inertia: s.body.inertia.map_or([0.0; 3], |i| i.to_array()),
        locked_dofs: s.body.locks.bits(),
        groups: raw_groups(s.collider.groups),
    }
}

/// Adds or removes `other` in `entity`'s `CollisionExceptions` (a missing entity or a full list is
/// logged and skipped).
fn set_exception(world: &mut World, entity: EntityId, other: EntityId, ignore: bool) {
    if !world.contains(entity) {
        return;
    }
    let mut exceptions = world
        .get::<CollisionExceptions>(entity)
        .cloned()
        .unwrap_or_default();
    match exceptions.set(other, ignore) {
        Ok(true) => {
            let _ = world.insert(entity, exceptions);
        }
        Ok(false) => {}
        Err(reason) => {
            tracing::warn!(target: "concordia::physics", %entity, %reason, "collision exception skipped");
        }
    }
}
