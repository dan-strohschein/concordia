//! Built-in components every Concordia project has, and the default headless schedule.

use std::num::NonZeroUsize;

use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use concordia_reflect::{Reflect, RegistryError, TypeRegistry};
use concordia_terra::{
    InactiveInHierarchy, Phase, Schedule, SystemCtx, Without, World, lod_system,
    register_component, system,
};
use serde::{Deserialize, Serialize};

mod activity;
mod follow;
mod glide;
mod owned;
mod pause;
mod presented;

pub use activity::{
    ACTIVITY, Activity, is_drawn, is_self_or_ancestor, is_simulated, propagate_activity,
    set_parent, subtree,
};
pub use follow::{FOLLOW, Follow, follow_targets};
pub use glide::TELEPORT_SPEED;
pub use owned::{OWNED, OwnedBy, despawn_orphaned, despawn_owned, orphaned, owned_by};
pub use pause::{PauseMode, PauseTick, asleep, derive_pause};
pub use presented::{
    PresentedOffset, drawn_transform, drawn_world_transform, drawn_world_transforms,
};

/// Node metadata (M21 21.50): named values outside any typed component.
pub use concordia_script_protocol::meta::{self, NodeMeta};

/// Human-readable entity name. Not required to be unique.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Core", default = Name("Entity".into()))]
#[serde(transparent)]
pub struct Name(pub String);

/// Local transform relative to `Parent` (or to the world if there is no parent).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Core", default)]
pub struct Transform {
    /// Position in meters.
    #[reflect(replicated(tolerance = 0.01))]
    pub translation: Vec3,
    /// Orientation (unit quaternion).
    #[reflect(replicated(rotation(bits = 16)))]
    pub rotation: Quat,
    /// Per-axis scale factor.
    #[reflect(replicated)]
    pub scale: Vec3,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            translation: Vec3::ZERO,
            rotation: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
    }
}

/// Hierarchy link to the parent entity's stable id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[reflect(category = "Core")]
#[serde(transparent)]
pub struct Parent(pub EntityId);

/// Velocity integrated into `Transform` by `integrate_velocity` every fixed tick.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Core", default)]
pub struct Velocity {
    /// Meters per second.
    pub linear: Vec3,
    /// Rotation axis scaled by radians per second.
    pub angular: Vec3,
}

/// The tag an import gives an autoload's entity (one per game, written into every scene); a
/// scene spawned as a prefab leaves it out (M21 21.41).
pub const AUTOLOAD_TAG: &str = "concordia.autoload";

/// The tag an import gives a body it lifted out of its parent (engine bodies are roots); a scene
/// spawned as a prefab keeps it as a further top-level entity (M21 21.41).
pub const HOISTED_TAG: &str = "concordia.hoisted";

/// Words that label an entity for selectors (e.g. the playtest assertions' `tag("player")`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Core", default)]
#[serde(transparent)]
pub struct Tags(pub Vec<String>);

impl Tags {
    /// Whether `tag` is one of them.
    pub fn has(&self, tag: &str) -> bool {
        self.0.iter().any(|t| t == tag)
    }
}

/// Not drawn, with its subtree, but still simulated (Godot's `visible = false`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Core", default)]
#[serde(deny_unknown_fields)]
pub struct Hidden {}

/// Neither drawn nor simulated, with its subtree (Godot's disabled process mode).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Core", default)]
#[serde(deny_unknown_fields)]
pub struct Inactive {}

/// Where this entity's signals go (Godot's scene connections, Unreal's bound delegates): data
/// translated handlers read to route a delivered signal to their method; no system runs it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, Reflect)]
#[reflect(category = "Core", default)]
#[serde(default, deny_unknown_fields)]
pub struct SignalLinks {
    /// The links, in source order.
    pub links: Vec<SignalLink>,
}

/// One link: `signal` from this entity calls `method` on `target`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct SignalLink {
    /// The signal's source name, e.g. `pressed`.
    pub signal: String,
    /// The receiving entity.
    pub target: EntityId,
    /// The receiver's handler, e.g. `_on_button_pressed`.
    pub method: String,
    /// Extra arguments after the signal's own, as source-language literals.
    #[serde(default)]
    pub binds: Vec<String>,
    /// Unlinked after the first delivery.
    #[serde(default)]
    pub one_shot: bool,
    /// Delivered at the end of the frame.
    #[serde(default)]
    pub deferred: bool,
}

impl SignalLink {
    /// A plain link of `signal` to `method` on `target`.
    pub fn new(signal: &str, target: EntityId, method: &str) -> Self {
        Self {
            signal: signal.to_owned(),
            target,
            method: method.to_owned(),
            binds: Vec::new(),
            one_shot: false,
            deferred: false,
        }
    }
}

/// Registers the built-in components.
pub fn register(registry: &mut TypeRegistry) -> Result<(), RegistryError> {
    register_component::<Name>(registry)?;
    register_component::<Tags>(registry)?;
    register_component::<Transform>(registry)?;
    register_component::<Parent>(registry)?;
    register_component::<OwnedBy>(registry)?;
    register_component::<NodeMeta>(registry)?;
    register_component::<Hidden>(registry)?;
    register_component::<Inactive>(registry)?;
    register_component::<InactiveInHierarchy>(registry)?;
    register_component::<PauseMode>(registry)?;
    register_component::<concordia_terra::TicksWhenPaused>(registry)?;
    register_component::<concordia_terra::TicksOnlyWhenPaused>(registry)?;
    register_component::<concordia_terra::TicksNever>(registry)?;
    register_component::<Velocity>(registry)?;
    register_component::<Follow>(registry)?;
    register_component::<concordia_terra::Timer>(registry)?;
    register_component::<SignalLinks>(registry)
}

const CHUNK: NonZeroUsize = NonZeroUsize::new(1024).unwrap();

/// Entities whose `Transform` a simulation moves (physics' dynamic bodies), so
/// `integrate_velocity` leaves them alone. A world resource, never hashed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Driven(std::collections::BTreeSet<EntityId>);

impl Driven {
    /// The set of `ids`.
    pub fn new(ids: impl IntoIterator<Item = EntityId>) -> Self {
        Self(ids.into_iter().collect())
    }

    /// Whether `id` is driven.
    pub fn contains(&self, id: EntityId) -> bool {
        self.0.contains(&id)
    }
}

/// Moves and rotates every entity with `Transform` and `Velocity` by one fixed step, except
/// those a simulation drives ([`Driven`]), inactive ones and paused ones.
pub fn integrate_velocity(world: &mut World, ctx: &SystemCtx<'_>) {
    let mut driven = world.resource::<Driven>().cloned().unwrap_or_default();
    driven.0.extend(asleep(world));
    let Ok(mut query) =
        world.query_filtered::<(&mut Transform, &Velocity), Without<InactiveInHierarchy>>()
    else {
        return;
    };
    let dt = ctx.dt;
    query.par_for_each(world, ctx.jobs, CHUNK, |id, (transform, velocity)| {
        if driven.contains(id) {
            return;
        }
        transform.translation += velocity.linear * dt;
        if velocity.angular != Vec3::ZERO {
            transform.rotation =
                (Quat::from_scaled_axis(velocity.angular * dt) * transform.rotation).normalize();
        }
    });
}

/// The default headless schedule: `scene.owned`, `scene.activity` and `terra.lod` (first in
/// `PrePhysics`, from world positions), `integrate_velocity`, and `scene.follow` in `FrameEnd`.
pub fn headless_schedule() -> Schedule {
    let mut schedule = Schedule::new();
    schedule.add_in(Phase::PrePhysics, system(OWNED, despawn_owned));
    schedule.add_in(Phase::PrePhysics, system(ACTIVITY, propagate_activity));
    schedule.add_in(Phase::PrePhysics, lod_system(lod_position));
    schedule.add(system("integrate_velocity", integrate_velocity).server_only());
    schedule.add_in(Phase::FrameEnd, system(FOLLOW, follow_targets));
    schedule
}

/// World-space transforms of every entity with a `Transform`, from the `Parent` chain.
#[derive(Debug, Clone, Default)]
pub struct WorldTransforms {
    transforms: std::collections::BTreeMap<EntityId, concordia_core::math::Mat4>,
    /// Entities whose parent is missing or part of a cycle (they are treated as roots).
    pub problems: Vec<(EntityId, String)>,
}

impl WorldTransforms {
    /// The entity's world matrix.
    pub fn get(&self, id: EntityId) -> Option<&concordia_core::math::Mat4> {
        self.transforms.get(&id)
    }

    /// Every (entity, world matrix), sorted by id.
    pub fn iter(&self) -> impl Iterator<Item = (&EntityId, &concordia_core::math::Mat4)> {
        self.transforms.iter()
    }
}

/// Computes world transforms in `EntityId` order (deterministic); bad parents become roots.
pub fn world_transforms(world: &World) -> WorldTransforms {
    world_transforms_with(world, &|id| world.get::<Transform>(id).copied())
}

/// [`world_transforms`] from a lookup of each entity's transform.
fn world_transforms_with(
    world: &World,
    transform: &impl Fn(EntityId) -> Option<Transform>,
) -> WorldTransforms {
    let mut out = WorldTransforms::default();
    for id in world.entity_ids_sorted() {
        let Some(t) = transform(id) else {
            continue;
        };
        if world.get::<Parent>(id).is_none() {
            out.transforms.insert(id, t.matrix());
        } else if !out.transforms.contains_key(&id) {
            resolve(world, id, transform, &mut out);
        }
    }
    out
}

impl Transform {
    /// Its matrix: scale, then rotation, then translation.
    pub fn matrix(&self) -> concordia_core::math::Mat4 {
        concordia_core::math::Mat4::from_scale_rotation_translation(
            self.scale,
            self.rotation,
            self.translation,
        )
    }
}

/// One entity's world matrix (`None` without a `Transform`); same rules as [`world_transforms`].
pub fn world_transform(world: &World, id: EntityId) -> Option<concordia_core::math::Mat4> {
    world_matrix_with(id, &|e| world.get::<Transform>(e).copied(), &|e| {
        world.get::<Parent>(e).map(|p| p.0)
    })
}

/// One entity's world matrix from lookups (a processor's `Transform` and `Parent` columns):
/// the same rules as [`world_transform`]; `None` without a `Transform`.
pub fn world_matrix_with(
    id: EntityId,
    transform: &dyn Fn(EntityId) -> Option<Transform>,
    parent: &dyn Fn(EntityId) -> Option<EntityId>,
) -> Option<concordia_core::math::Mat4> {
    let mut chain = vec![(id, transform(id)?)];
    let mut seen = std::collections::BTreeSet::from([id]);
    while let Some(up) = chain.last().and_then(|(e, _)| parent(*e)) {
        let Some(t) = transform(up) else { break };
        if !seen.insert(up) {
            break;
        }
        chain.push((up, t));
    }
    Some(
        chain
            .iter()
            .rev()
            .fold(concordia_core::math::Mat4::IDENTITY, |base, (_, t)| {
                base * t.matrix()
            }),
    )
}

/// Walks up to the first resolved ancestor (or a root), then composes back down.
fn resolve(
    world: &World,
    id: EntityId,
    transform: &impl Fn(EntityId) -> Option<Transform>,
    out: &mut WorldTransforms,
) {
    let mut chain = vec![id];
    let mut seen = std::collections::BTreeSet::from([id]);
    let mut base = concordia_core::math::Mat4::IDENTITY;
    while let Some(&Parent(parent)) = chain.last().and_then(|c| world.get::<Parent>(*c)) {
        let child = *chain.last().unwrap_or(&id);
        if let Some(resolved) = out.transforms.get(&parent) {
            base = *resolved;
            break;
        }
        if world.get::<Transform>(parent).is_none() {
            out.problems.push((
                child,
                format!("parent {parent} has no Transform or does not exist"),
            ));
            break;
        }
        if !seen.insert(parent) {
            out.problems
                .push((child, format!("parent {parent} is part of a cycle")));
            break;
        }
        chain.push(parent);
    }
    for entity in chain.into_iter().rev() {
        let t = transform(entity).unwrap_or_default();
        base *= t.matrix();
        out.transforms.insert(entity, base);
    }
}

/// An entity's world position for simulation LOD (`terra.lod`); `None` without a `Transform`.
pub fn lod_position(world: &World, id: EntityId) -> Option<[f32; 3]> {
    let local = world.get::<Transform>(id)?;
    if world.get::<Parent>(id).is_none() {
        return Some(local.translation.to_array());
    }
    world_transform(world, id).map(|m| m.w_axis.truncate().to_array())
}
