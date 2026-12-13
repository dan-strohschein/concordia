//! `component.get`, `component.add`, `component.set`, `component.patch`, `component.remove`.

use concordia_command::{Actor, EditOp};
use concordia_core::id::EntityId;
use concordia_reflect::Reflect;
use concordia_terra::{EcsError, World};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{EntityRef, WorldSel, edit, opaque, require_component, resolve, world_of};
use crate::engine::Engine;
use crate::error::{ApiError, ApiErrorKind};
use crate::map;
use crate::method::{CallCtx, Method, MethodInfo};
use concordia_core::patch::merge_patch;

/// Read one component value as JSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ComponentGet;

/// `component.get` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ComponentGetParams {
    /// The entity.
    pub entity: EntityRef,
    /// Component name, e.g. "Transform".
    pub component: String,
    /// "edit" (default) or "play".
    pub world: Option<WorldSel>,
}

/// A component value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ValueResult {
    /// The value.
    pub value: Value,
}

/// Add a component with its default value (see the `components` list of schema.get for what is addable). With world "play", adds it in the running simulation (not undoable; the next tick sees it).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ComponentAdd;

/// `component.add` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ComponentAddParams {
    /// The entity (it must not have the component yet).
    pub entity: EntityRef,
    /// Component name, e.g. "PointLight".
    pub component: String,
    /// Actor (defaults to the session's).
    pub actor: Option<Actor>,
    /// "edit" (default, journaled) or "play" (the running simulation, not journaled).
    pub world: Option<WorldSel>,
}

/// Insert or replace a component (the whole value; use component.patch to change some fields). With world "play", writes the running simulation (not undoable; the next tick sees it).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ComponentSet;

/// `component.set` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ComponentSetParams {
    /// The entity.
    pub entity: EntityRef,
    /// Component name.
    pub component: String,
    /// The complete new value (see concordia://schema/component/{name}).
    pub value: Value,
    /// Actor (defaults to the session's).
    pub actor: Option<Actor>,
    /// "edit" (default, journaled) or "play" (the running simulation, not journaled).
    pub world: Option<WorldSel>,
}

/// `component.set` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct SetResult {
    /// The value before, if the entity had the component.
    pub previous: Option<Value>,
}

/// Change some fields of a component with an RFC 7396 merge patch, e.g. {"scale": [2, 2, 2]}. With world "play", patches the running simulation (not undoable; the next tick sees it).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ComponentPatch;

/// `component.patch` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ComponentPatchParams {
    /// The entity.
    pub entity: EntityRef,
    /// Component name (the entity must have it).
    pub component: String,
    /// Merge patch: objects merge, null deletes a field, anything else replaces.
    pub patch: Value,
    /// Actor (defaults to the session's).
    pub actor: Option<Actor>,
    /// "edit" (default, journaled) or "play" (the running simulation, not journaled).
    pub world: Option<WorldSel>,
}

/// Remove a component from an entity (undoable). With world "play", removes it from the running simulation (not undoable; the next tick sees it).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ComponentRemove;

/// `component.remove` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ComponentRemoveParams {
    /// The entity.
    pub entity: EntityRef,
    /// Component name.
    pub component: String,
    /// Actor (defaults to the session's).
    pub actor: Option<Actor>,
    /// "edit" (default, journaled) or "play" (the running simulation, not journaled).
    pub world: Option<WorldSel>,
}

/// `component.remove` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RemoveResult {
    /// The removed value.
    pub previous: Value,
}

impl Method for ComponentGet {
    const NAME: &'static str = "component.get";
    const MUTATES: bool = false;
    const PURE: bool = true;
    type Params = ComponentGetParams;
    type Result = ValueResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: ComponentGetParams,
    ) -> Result<ValueResult, ApiError> {
        if let Some(value) = opaque::view(engine, p.world, &p.entity, &p.component)? {
            return Ok(ValueResult { value });
        }
        require_component(engine, &p.component)?;
        let world = world_of(engine, p.world)?;
        let id = resolve(world, &p.entity)?;
        Ok(ValueResult {
            value: current(world, id, &p.component)?,
        })
    }
}

impl Method for ComponentAdd {
    const NAME: &'static str = "component.add";
    const MUTATES: bool = true;
    type Params = ComponentAddParams;
    type Result = ValueResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: ComponentAddParams,
    ) -> Result<ValueResult, ApiError> {
        opaque::refuse_write(engine, &p.component)?;
        opaque::refuse_beside_opaque(engine, p.world, &p.entity, &p.component)?;
        require_component(engine, &p.component)?;
        let value = default_of(engine, &p.component)?;
        if p.world == Some(WorldSel::play) {
            write_play(engine, ctx, Self::NAME, &p.entity, &p.component, |old| {
                old.map_or(Ok(PlayEdit::Set(value)), |_| Err(PlayRefusal::Present))
            })?;
            let world = world_of(engine, p.world)?;
            let id = resolve(world, &p.entity)?;
            return Ok(ValueResult {
                value: current(world, id, &p.component)?,
            });
        }
        let world = &engine.scene()?.world;
        let id = resolve(world, &p.entity)?;
        if world.get_json(id, &p.component).is_ok() {
            return Err(already_has(id, &p.component));
        }
        let op = EditOp::SetComponent {
            id,
            component: p.component.clone(),
            value,
        };
        edit(engine, ctx, Self::NAME, op, Some(&p.component))?;
        Ok(ValueResult {
            value: current(&engine.scene()?.world, id, &p.component)?,
        })
    }
}

impl Method for ComponentSet {
    const NAME: &'static str = "component.set";
    const MUTATES: bool = true;
    type Params = ComponentSetParams;
    type Result = SetResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: ComponentSetParams,
    ) -> Result<SetResult, ApiError> {
        opaque::refuse_write(engine, &p.component)?;
        opaque::refuse_beside_opaque(engine, p.world, &p.entity, &p.component)?;
        require_component(engine, &p.component)?;
        if p.world == Some(WorldSel::play) {
            let previous = write_play(engine, ctx, Self::NAME, &p.entity, &p.component, |_| {
                Ok(PlayEdit::Set(p.value))
            })?;
            return Ok(SetResult { previous });
        }
        let world = &engine.scene()?.world;
        let id = resolve(world, &p.entity)?;
        let previous = world.get_json(id, &p.component).ok();
        let op = EditOp::SetComponent {
            id,
            component: p.component.clone(),
            value: p.value,
        };
        edit(engine, ctx, Self::NAME, op, Some(&p.component))?;
        Ok(SetResult { previous })
    }
}

impl Method for ComponentPatch {
    const NAME: &'static str = "component.patch";
    const MUTATES: bool = true;
    type Params = ComponentPatchParams;
    type Result = ValueResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: ComponentPatchParams,
    ) -> Result<ValueResult, ApiError> {
        opaque::refuse_write(engine, &p.component)?;
        require_component(engine, &p.component)?;
        if p.world == Some(WorldSel::play) {
            let patch = |old: Option<Value>| {
                let mut value = old.ok_or(PlayRefusal::Missing)?;
                merge_patch(&mut value, &p.patch);
                Ok(PlayEdit::Set(value))
            };
            write_play(engine, ctx, Self::NAME, &p.entity, &p.component, patch)?;
            let world = world_of(engine, p.world)?;
            let id = resolve(world, &p.entity)?;
            return Ok(ValueResult {
                value: current(world, id, &p.component)?,
            });
        }
        let world = &engine.scene()?.world;
        let id = resolve(world, &p.entity)?;
        let mut value = current(world, id, &p.component)?;
        merge_patch(&mut value, &p.patch);
        let op = EditOp::SetComponent {
            id,
            component: p.component.clone(),
            value,
        };
        edit(engine, ctx, Self::NAME, op, Some(&p.component))?;
        Ok(ValueResult {
            value: current(&engine.scene()?.world, id, &p.component)?,
        })
    }
}

impl Method for ComponentRemove {
    const NAME: &'static str = "component.remove";
    const MUTATES: bool = true;
    type Params = ComponentRemoveParams;
    type Result = RemoveResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: ComponentRemoveParams,
    ) -> Result<RemoveResult, ApiError> {
        opaque::refuse_write(engine, &p.component)?;
        require_component(engine, &p.component)?;
        if p.world == Some(WorldSel::play) {
            let previous = write_play(engine, ctx, Self::NAME, &p.entity, &p.component, |old| {
                old.map(|_| PlayEdit::Remove).ok_or(PlayRefusal::Missing)
            })?;
            return Ok(RemoveResult {
                previous: previous.unwrap_or_default(),
            });
        }
        let world = &engine.scene()?.world;
        let id = resolve(world, &p.entity)?;
        let previous = current(world, id, &p.component)?;
        edit(
            engine,
            ctx,
            Self::NAME,
            EditOp::RemoveComponent {
                id,
                component: p.component,
            },
            None,
        )?;
        Ok(RemoveResult { previous })
    }
}

/// What a play-world write does to a component.
enum PlayEdit {
    /// Insert or replace it with this value.
    Set(Value),
    /// Remove it.
    Remove,
}

/// Why a play-world write can't apply to the entity's current component.
enum PlayRefusal {
    /// The entity lacks the component.
    Missing,
    /// The entity already has it.
    Present,
}

/// Changes `component` of `entity` in the play world (ADR-0075): `change` maps the current value
/// (if any) to the edit; logged with the actor, never journaled. Returns the previous value.
fn write_play(
    engine: &mut Engine,
    ctx: &CallCtx,
    method: &str,
    entity: &EntityRef,
    component: &str,
    change: impl FnOnce(Option<Value>) -> Result<PlayEdit, PlayRefusal>,
) -> Result<Option<Value>, ApiError> {
    let actor = ctx.actor()?.to_string();
    let (registry, play) = engine.registry_and_play_mut();
    let world = play.ok_or_else(|| ApiError::from_kind(ApiErrorKind::NotPlaying))?;
    let id = resolve(world, entity)?;
    let old = world.get_json(id, component).ok();
    let edit = change(old).map_err(|refusal| match refusal {
        PlayRefusal::Missing => missing(world, id, component),
        PlayRefusal::Present => already_has(id, component),
    })?;
    let previous = apply_play(world, id, component, edit, registry).map_err(|e| match e {
        EcsError::Reflect(r) => map::value_invalid(component, &r, registry),
        other => map::ecs(
            other,
            &map::Hints {
                registry,
                world: None,
            },
        ),
    })?;
    tracing::info!(target: "concordia::api", actor, method, entity = %id, component, "play world changed");
    Ok(previous)
}

/// Applies `edit` to `component` of `id`, returning the previous value.
fn apply_play(
    world: &mut World,
    id: EntityId,
    component: &str,
    edit: PlayEdit,
    registry: &concordia_reflect::TypeRegistry,
) -> Result<Option<Value>, EcsError> {
    match edit {
        PlayEdit::Set(value) => world.set_json(id, component, value, registry),
        PlayEdit::Remove => Ok(world
            .remove_dyn(id, component)?
            .map(|old| old.to_json())
            .transpose()?),
    }
}

/// The registered default of `component`, or an error saying how to add it with a value.
fn default_of(engine: &Engine, component: &str) -> Result<Value, ApiError> {
    let info = engine
        .registry
        .get_by_name(component)
        .map(|r| r.info())
        .ok_or_else(|| crate::engine::internal(format!("{component} vanished")))?;
    info.default.map(|default| default.get()).ok_or_else(|| {
        ApiError::new(
            ApiErrorKind::ValueInvalid,
            format!("{component} has no default value"),
        )
        .suggest([format!(
            "add it with component.set and a value; see schema.get {{\"name\": \"{component}\"}}"
        )])
        .see(format!("concordia://schema/component/{component}"))
    })
}

fn already_has(id: EntityId, component: &str) -> ApiError {
    ApiError::new(
        ApiErrorKind::ValueInvalid,
        format!("entity {id} already has a {component} component"),
    )
    .suggest(["change it with component.patch or replace it with component.set".to_owned()])
}

/// The component's current JSON value, or an error naming what the entity does have.
fn current(world: &World, id: EntityId, component: &str) -> Result<Value, ApiError> {
    world
        .get_json(id, component)
        .map_err(|_| missing(world, id, component))
}

/// The entity has no `component`: the error names what it does have.
fn missing(world: &World, id: EntityId, component: &str) -> ApiError {
    let has = world.component_names(id).unwrap_or_default().join(", ");
    ApiError::new(
        ApiErrorKind::ValueInvalid,
        format!("entity {id} has no {component} component"),
    )
    .suggest([format!("it has: {has}; add it with component.set")])
}

pub(crate) fn methods() -> Vec<MethodInfo> {
    vec![
        MethodInfo::of::<ComponentGet>(),
        MethodInfo::of::<ComponentAdd>(),
        MethodInfo::of::<ComponentSet>(),
        MethodInfo::of::<ComponentPatch>(),
        MethodInfo::of::<ComponentRemove>(),
    ]
}
