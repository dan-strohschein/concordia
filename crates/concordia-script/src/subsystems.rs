//! Subsystems in the play world (M21 21.32, ADR-0447): components declared as singletons. The
//! registry marks each with its [`SubsystemScope`] (type data, so every module's processors and
//! native systems see the declaration); [`spawn_subsystems`] keeps exactly one entity with each
//! when play starts.

use concordia_core::id::{EntityId, Uuid, name_based};
use concordia_reflect::TypeRegistry;
use concordia_script_protocol::SubsystemScope;
use concordia_terra::{DynamicQuery, ReflectComponent, World};
use serde_json::Value;

use crate::ScriptError;

/// The namespace of subsystem entity ids (one stable id per subsystem name).
const SUBSYSTEM_IDS: Uuid = Uuid::from_u128(0x3c0f_59a2_7d4e_5b81_a6c3_1e9d_4f20_b7e8);

fn refuse(name: &str, reason: impl Into<String>) -> ScriptError {
    ScriptError::Subsystem {
        name: name.to_owned(),
        reason: reason.into(),
    }
}

/// Marks registered component `name` as a subsystem with `scope` (script modules do this from
/// their description; native modules call it from `register_types`). Its value must build from
/// its default.
pub fn declare_subsystem(
    registry: &mut TypeRegistry,
    name: &str,
    scope: SubsystemScope,
) -> Result<(), ScriptError> {
    let registration = registry
        .get_by_name(name)
        .ok_or_else(|| refuse(name, "is not a registered type"))?;
    if registration.data::<ReflectComponent>().is_none() {
        return Err(refuse(name, "is not a component"));
    }
    registration
        .from_json(default_json(registry, name)?)
        .map_err(|e| {
            refuse(
                name,
                format!("its default doesn't build ({e}); give the type #[reflect(default)]"),
            )
        })?;
    if let Some(r) = registry.get_by_name_mut(name) {
        r.insert_data(scope);
    }
    Ok(())
}

/// Component `name`'s scope, if it is a subsystem.
pub fn subsystem_scope(registry: &TypeRegistry, name: &str) -> Option<SubsystemScope> {
    registry
        .get_by_name(name)?
        .data::<SubsystemScope>()
        .copied()
}

/// Every subsystem's name and scope, by name.
pub fn subsystems(registry: &TypeRegistry) -> Vec<(&'static str, SubsystemScope)> {
    let mut all: Vec<_> = registry
        .names()
        .filter_map(|n| Some((n, subsystem_scope(registry, n)?)))
        .collect();
    all.sort_unstable();
    all
}

/// The id subsystem `name`'s entity gets when the engine spawns it (the same every session).
pub fn subsystem_id(name: &str) -> Result<EntityId, ScriptError> {
    name_based(SUBSYSTEM_IDS, name.as_bytes()).map_err(|e| refuse(name, e.to_string()))
}

/// The entity holding subsystem `name` in `world`, if exactly one does.
pub fn subsystem_entity(
    world: &World,
    registry: &TypeRegistry,
    name: &str,
) -> Result<Option<EntityId>, ScriptError> {
    match holders(world, registry, name)?.as_slice() {
        [] => Ok(None),
        [id] => Ok(Some(*id)),
        many => Err(refuse(
            name,
            format!("{} entities hold it, not one", many.len()),
        )),
    }
}

/// Gives every subsystem exactly one entity in `world` (a play world, as play starts): one the
/// scene authored is kept, a missing one is spawned with its default value and
/// [`subsystem_id`]. Returns the entities, by subsystem name.
pub fn spawn_subsystems(
    world: &mut World,
    registry: &TypeRegistry,
) -> Result<Vec<EntityId>, ScriptError> {
    subsystems(registry)
        .into_iter()
        .map(|(name, _)| match subsystem_entity(world, registry, name)? {
            Some(id) => Ok(id),
            None => spawn_one(world, registry, name),
        })
        .collect()
}

/// Copies every game-instance subsystem's value from `from` (the old play world) into its
/// holder in `to` (the new one) during a level change (M21 21.35, ADR-0450): Unreal's
/// `UGameInstanceSubsystem` outlives a level, while world subsystems start again from the new
/// level's value. Returns how many were carried.
pub fn carry_subsystems(
    from: &World,
    to: &mut World,
    registry: &TypeRegistry,
) -> Result<usize, ScriptError> {
    let mut carried = 0;
    for (name, scope) in subsystems(registry) {
        if scope != SubsystemScope::GameInstance {
            continue;
        }
        let (Some(old), Some(new)) = (
            subsystem_entity(from, registry, name)?,
            subsystem_entity(to, registry, name)?,
        ) else {
            continue;
        };
        let fail = |e: concordia_terra::EcsError| refuse(name, e.to_string());
        let value = from.get_dyn(old, name).map_err(fail)?.clone_dyn();
        to.insert_dyn(new, value, registry).map_err(fail)?;
        carried += 1;
    }
    Ok(carried)
}

fn spawn_one(
    world: &mut World,
    registry: &TypeRegistry,
    name: &str,
) -> Result<EntityId, ScriptError> {
    let id = subsystem_id(name)?;
    let fail = |e: concordia_terra::EcsError| refuse(name, e.to_string());
    world.spawn_with_id(id).map_err(fail)?;
    world
        .set_json(id, name, default_json(registry, name)?, registry)
        .map_err(fail)?;
    Ok(id)
}

/// The type's default as JSON (`{}` when it has none).
fn default_json(registry: &TypeRegistry, name: &str) -> Result<Value, ScriptError> {
    let info = registry
        .get_by_name(name)
        .ok_or_else(|| refuse(name, "is not a registered type"))?
        .info();
    Ok(info
        .default
        .map_or_else(|| Value::Object(Default::default()), |d| d.get()))
}

fn holders(
    world: &World,
    registry: &TypeRegistry,
    name: &str,
) -> Result<Vec<EntityId>, ScriptError> {
    DynamicQuery {
        with: vec![name.to_owned()],
        without: Vec::new(),
    }
    .run(world, registry)
    .map_err(|e| refuse(name, e.to_string()))
}
