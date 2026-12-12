//! The M0 methods and the helpers they share. The only path to the edit world is [`edit`].

mod component;
mod entity;
mod events;
mod file;
mod hierarchy;
mod log;
mod opaque;
mod project;
mod query;
mod resource;
pub(crate) mod scene;
pub(crate) mod schema;
mod session;
pub(crate) mod sim;
mod terra;
mod txn;

use std::sync::OnceLock;

use concordia_command::{Author, EditOp};
use concordia_core::id::{EntityId, TxnId};
use concordia_reflect::{Primitive, Reflect, Shape, TypeInfo};
use concordia_terra::World;
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::engine::{Engine, OpenScene};
use crate::error::{ApiError, ApiErrorKind};
use crate::map::{self, Hints};
use crate::method::{CallCtx, MethodInfo};

/// Every core method (M0, plus `events.*` from M1).
pub(crate) fn all() -> Vec<MethodInfo> {
    let mut methods = Vec::new();
    methods.extend(session::methods());
    methods.extend(scene::methods());
    methods.extend(project::methods());
    methods.extend(file::methods());
    methods.extend(entity::methods());
    methods.extend(hierarchy::methods());
    methods.extend(component::methods());
    methods.extend(query::methods());
    methods.extend(schema::methods());
    methods.extend(resource::methods());
    methods.extend(txn::methods());
    methods.extend(sim::methods());
    methods.extend(log::methods());
    methods.extend(events::methods());
    methods.extend(terra::methods());
    methods
}

/// An entity id given by a client (validated against the world when used).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EntityRef(pub String);

impl Reflect for EntityRef {
    fn type_info() -> &'static TypeInfo {
        static INFO: OnceLock<TypeInfo> = OnceLock::new();
        INFO.get_or_init(|| {
            let docs = "Entity id (UUID string). If you pass a name instead, the error suggests the matching id.";
            TypeInfo::named("EntityRef", "concordia_api::EntityRef", docs, Shape::Primitive(Primitive::Uuid))
        })
    }
}

/// Which world: the scene being edited or the running simulation.
#[allow(non_camel_case_types)]
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, concordia_reflect::Reflect,
)]
pub enum WorldSel {
    /// The scene being edited (default).
    #[default]
    edit,
    /// The running simulation (exists after sim.play or sim.step).
    play,
}

/// No params or no result.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, concordia_reflect::Reflect)]
#[serde(deny_unknown_fields)]
pub struct Empty {}

/// Resolves a client entity reference in `world`.
impl EntityRef {
    /// The entity this names in `world`, or `EntityNotFound` with suggestions.
    pub fn resolve(&self, world: &World) -> Result<EntityId, ApiError> {
        resolve(world, self)
    }
}

pub(crate) fn resolve(world: &World, given: &EntityRef) -> Result<EntityId, ApiError> {
    match given.0.parse::<EntityId>() {
        Ok(id) if world.contains(id) => Ok(id),
        _ => Err(map::entity_not_found(&given.0, Some(world))),
    }
}

/// The world a read targets.
pub(crate) fn world_of(engine: &Engine, which: Option<WorldSel>) -> Result<&World, ApiError> {
    match which.unwrap_or_default() {
        WorldSel::edit => Ok(&engine.scene()?.world),
        WorldSel::play => engine
            .play
            .as_ref()
            .map(|p| &p.world)
            .ok_or_else(|| ApiError::from_kind(ApiErrorKind::NotPlaying)),
    }
}

/// Fails if a component name is not a registered component.
pub(crate) fn require_component(engine: &Engine, name: &str) -> Result<(), ApiError> {
    match map::component_names(&engine.registry).contains(&name) {
        true => Ok(()),
        false => Err(map::component_not_registered(name, &engine.registry)),
    }
}

/// `TxnConflict` naming the holder, if another session holds the open transaction.
pub(crate) fn conflict(scene: &OpenScene, ctx: &CallCtx) -> Option<ApiError> {
    let hold = scene.hold?;
    let open = scene.log.open_txn()?;
    let holder = json!({
        "session": hold.session.to_string(),
        "actor": open.author.actor.to_string(),
        "label": open.label,
        "open_for_ms": u64::try_from(ctx.now.saturating_duration_since(hold.since).as_millis()).unwrap_or(u64::MAX),
    });
    let mine = hold.session == ctx.session;
    let message = match mine {
        true => format!(
            "your transaction {} ({:?}) is still open",
            open.id, open.label
        ),
        false => format!(
            "transaction {} ({:?}) by {} is open in another session",
            open.id, open.label, open.author.actor
        ),
    };
    Some(ApiError::new(ApiErrorKind::TxnConflict, message).with("holder", holder))
}

/// Applies one edit: inside the caller's open transaction, or as its own transaction.
pub(crate) fn edit(
    engine: &mut Engine,
    ctx: &CallCtx,
    label: &str,
    op: EditOp,
    component: Option<&str>,
) -> Result<(), ApiError> {
    edit_all(engine, ctx, label, vec![op], component)
}

/// Applies edits inside the caller's open transaction, or as one new transaction (one undo step).
pub(crate) fn edit_all(
    engine: &mut Engine,
    ctx: &CallCtx,
    label: &str,
    ops: Vec<EditOp>,
    component: Option<&str>,
) -> Result<(), ApiError> {
    let author = Author {
        actor: ctx.actor()?.clone(),
        session: Some(ctx.session),
    };
    let Engine {
        scene,
        registry,
        ids,
        ..
    } = engine;
    let scene = scene
        .as_mut()
        .ok_or_else(|| ApiError::from_kind(ApiErrorKind::NoSceneOpen))?;
    let mine = match scene.hold {
        Some(hold) if hold.session == ctx.session => true,
        Some(_) => {
            return Err(conflict(scene, ctx)
                .unwrap_or_else(|| ApiError::from_kind(ApiErrorKind::TxnConflict)));
        }
        None => false,
    };
    let result = match (mine, ops.len()) {
        (_, 0) => Ok(()),
        (true, _) => apply_each(scene, registry, ops, Some(&author.actor)),
        (false, 1) => {
            let op = ops.into_iter().next().expect("one op");
            scene
                .log
                .apply_one(&mut scene.world, registry, author, label, op, ids)
                .map(|_| ())
        }
        (false, _) => scene
            .log
            .begin(&scene.world, author, label, ids)
            .and_then(|_| apply_each(scene, registry, ops, None))
            .and_then(|()| scene.log.commit(&mut scene.world, registry).map(|_| ())),
    };
    if let Err(e) = result {
        let kept = keep_refused(scene, ctx);
        if mine && !kept {
            scene.hold = None;
        }
        let err = map::command(
            e,
            component,
            &Hints {
                registry,
                world: Some(&scene.world),
            },
        );
        let note = match (kept, mine) {
            (true, _) => Some(
                "the rollback was refused, so your transaction is still open: restore the file, then txn.abort".to_owned(),
            ),
            (false, true) => Some("your open transaction was rolled back; begin a new one".to_owned()),
            (false, false) => None,
        };
        return Err(err.suggest(note));
    }
    scene.dirty = true;
    Ok(())
}

/// Applies `ops` as one transaction by `actor` with no session (see
/// [`Engine::commit_edits_as`]).
pub(crate) fn commit_as(
    engine: &mut Engine,
    actor: concordia_command::Actor,
    label: &str,
    ops: Vec<EditOp>,
) -> Result<Option<TxnId>, ApiError> {
    if ops.is_empty() {
        return Ok(None);
    }
    let Engine {
        scene,
        registry,
        ids,
        ..
    } = engine;
    let scene = scene
        .as_mut()
        .ok_or_else(|| ApiError::from_kind(ApiErrorKind::NoSceneOpen))?;
    if let Some(open) = scene.log.open_txn() {
        return Err(ApiError::new(
            ApiErrorKind::TxnConflict,
            format!(
                "{actor} can't edit while {} has transaction {:?} open; commit or abort it first",
                open.author.actor, open.label
            ),
        ));
    }
    let author = Author {
        actor,
        session: None,
    };
    let result = scene
        .log
        .begin(&scene.world, author, label, ids)
        .and_then(|_| apply_each(scene, registry, ops, None))
        .and_then(|()| scene.log.commit(&mut scene.world, registry));
    let txn = result.map_err(|e| {
        map::command(
            e,
            None,
            &Hints {
                registry,
                world: Some(&scene.world),
            },
        )
    })?;
    scene.dirty = true;
    Ok(Some(txn))
}

/// Undoes `txn` (the latest commit) by `actor` with no session.
pub(crate) fn undo_as(
    engine: &mut Engine,
    actor: concordia_command::Actor,
    txn: TxnId,
) -> Result<(), ApiError> {
    let Engine {
        scene, registry, ..
    } = engine;
    let scene = scene
        .as_mut()
        .ok_or_else(|| ApiError::from_kind(ApiErrorKind::NoSceneOpen))?;
    if scene.log.done().last().map(|t| t.id) != Some(txn) {
        return Err(ApiError::new(
            ApiErrorKind::TxnNotFound,
            format!("{txn} is not the latest transaction"),
        ));
    }
    let author = Author {
        actor,
        session: None,
    };
    scene
        .log
        .undo(&mut scene.world, registry, author)
        .map_err(|e| {
            map::command(
                e,
                None,
                &Hints {
                    registry,
                    world: Some(&scene.world),
                },
            )
        })?;
    scene.dirty = true;
    Ok(())
}

/// After a failed edit: if the log refused the rollback (the transaction is still open and
/// whole), the calling session holds it, so it can abort it once the file is restored.
fn keep_refused(scene: &mut OpenScene, ctx: &CallCtx) -> bool {
    let Some(open) = scene.log.open_txn() else {
        return false;
    };
    scene.hold = Some(crate::engine::TxnHold {
        session: ctx.session,
        txn: open.id,
        since: ctx.now,
    });
    true
}

/// Applies ops inside the open transaction (the log rolls it back on the first failure), by
/// `actor` (`None`: the transaction's author).
fn apply_each(
    scene: &mut OpenScene,
    registry: &mut concordia_reflect::TypeRegistry,
    ops: Vec<EditOp>,
    actor: Option<&concordia_command::Actor>,
) -> Result<(), concordia_command::CommandError> {
    ops.into_iter()
        .try_for_each(|op| scene.log.apply_as(&mut scene.world, registry, op, actor))
}

/// Parses a txn id given by a client.
pub(crate) fn txn_id(text: &str) -> Result<TxnId, ApiError> {
    text.parse()
        .map_err(|_| ApiError::from_kind(ApiErrorKind::TxnNotFound).at("/txn"))
}
