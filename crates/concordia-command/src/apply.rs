//! Applying ops to a world, each atomically, returning its inverse.

use std::collections::BTreeMap;

use concordia_core::id::EntityId;
use concordia_reflect::{TypeDesc, TypeRegistry, migrate};
use concordia_terra::{
    DynamicQuery, EcsError, OpaqueTable, World, component_from_json, register_dynamic_component,
};
use serde_json::Value;

use crate::documents::Documents;
use crate::documents::{bytes_hash, text_hash};
use crate::error::{CommandError, DocumentConflict};
use crate::op::{AppliedOp, EditOp};

/// Why an op didn't apply.
#[derive(Debug)]
pub(crate) enum ApplyError {
    /// The world refused it.
    Ecs(EcsError),
    /// A document op failed.
    Document {
        /// The document.
        path: String,
        /// Why.
        reason: String,
        /// Set when the file no longer holds the expected text.
        conflict: Option<DocumentConflict>,
    },
}

impl From<EcsError> for ApplyError {
    fn from(e: EcsError) -> Self {
        Self::Ecs(e)
    }
}

impl ApplyError {
    /// As a failed op `index` (world errors keep their `OpFailed` shape).
    pub(crate) fn op_failed(self, index: usize) -> CommandError {
        match self {
            Self::Ecs(source) => CommandError::OpFailed { index, source },
            other => other.into(),
        }
    }

    /// As a failed rollback.
    pub(crate) fn inconsistent(self) -> CommandError {
        match self {
            Self::Ecs(e) => CommandError::Inconsistent(e),
            Self::Document { path, reason, .. } => CommandError::Document {
                path,
                reason: format!("rollback failed, the file and history may disagree: {reason}"),
                conflict: None,
            },
        }
    }
}

impl From<ApplyError> for CommandError {
    fn from(e: ApplyError) -> Self {
        match e {
            ApplyError::Ecs(e) => Self::Ecs(e),
            ApplyError::Document {
                path,
                reason,
                conflict,
            } => Self::Document {
                path,
                reason,
                conflict,
            },
        }
    }
}

/// Why a run of ops (an undo, redo or rollback) failed.
#[derive(Debug)]
pub(crate) enum RunError {
    /// An op was refused and everything the run had applied was put back.
    Refused(ApplyError),
    /// An op was refused and putting things back failed too.
    Broken(ApplyError),
}

impl From<RunError> for CommandError {
    fn from(e: RunError) -> Self {
        match e {
            RunError::Refused(e) => e.into(),
            RunError::Broken(e) => e.inconsistent(),
        }
    }
}

impl RunError {
    /// As a failed rollback of a rollback (the run's state can't be trusted either way).
    pub(crate) fn inconsistent(self) -> CommandError {
        match self {
            Self::Refused(e) | Self::Broken(e) => e.inconsistent(),
        }
    }
}

/// Where document ops go: a log's documents, none attached, or skipped (journal replay, when
/// files already hold their final text).
#[derive(Clone, Copy)]
pub(crate) enum Docs<'a> {
    /// Read and write here.
    Use(&'a dyn Documents),
    /// None attached: document ops fail.
    Missing,
    /// Skip them (the world is all that's rebuilt).
    Skip,
}

/// Applies `op`; on error the world (and any document) is unchanged.
pub(crate) fn apply(
    world: &mut World,
    reg: &mut TypeRegistry,
    docs: Docs<'_>,
    op: &EditOp,
) -> Result<Vec<EditOp>, ApplyError> {
    refuse_transient(op)?;
    Ok(match op {
        EditOp::Spawn { id, components } => spawn(world, reg, *id, components)?,
        EditOp::Despawn { id } => despawn(world, *id)?,
        EditOp::SetComponent {
            id,
            component,
            value,
        } => set(world, reg, *id, component, value.clone())?,
        EditOp::RemoveComponent { id, component } => remove(world, reg, *id, component)?,
        EditOp::MigrateType { component, to } => migrate_type(world, reg, component, to)?,
        EditOp::Document {
            path,
            before,
            after,
        } => document(docs, path, before.as_deref(), after.as_deref())?,
        EditOp::File {
            path,
            before,
            after,
        } => file(docs, path, before.as_deref(), after.as_deref())?,
        EditOp::Opaque {
            id,
            component,
            value,
        } => opaque(world, *id, component, value.clone())?,
    })
}

/// Refuses a component value naming a transient asset: those live only in a play world (M21
/// 21.8, ADR-0440), and an edit world is saved.
fn refuse_transient(op: &EditOp) -> Result<(), EcsError> {
    let values: Vec<(&str, &Value)> = match op {
        EditOp::Spawn { components, .. } => {
            components.iter().map(|(n, v)| (n.as_str(), v)).collect()
        }
        EditOp::SetComponent {
            component, value, ..
        } => vec![(component.as_str(), value)],
        _ => Vec::new(),
    };
    match values.into_iter().find_map(|(name, value)| {
        concordia_core::transient::find_transient(value).map(|(at, id)| (name, at, id))
    }) {
        Some((name, at, id)) => Err(EcsError::InvalidValue {
            what: "an edit-world component value",
            expected: "free of transient assets (they live only in the play world)",
            value: format!("{name}{at} = {id}"),
        }),
        None => Ok(()),
    }
}

/// Stores or clears an opaque value (ADR-0142); the inverse puts the previous one back. The
/// type may be registered (a plugin disabled live), but the entity must not hold it typed.
fn opaque(
    world: &mut World,
    id: EntityId,
    component: &str,
    value: Option<Value>,
) -> Result<Vec<EditOp>, EcsError> {
    if !world.contains(id) {
        return Err(EcsError::NoSuchEntity(id));
    }
    if world.get_json(id, component).is_ok() {
        return Err(EcsError::Dynamic {
            component: component.to_owned(),
            message: format!("entity {id} has {component} typed; it can't also be opaque"),
        });
    }
    let previous = match value.is_none() && world.resource::<OpaqueTable>().is_none() {
        true => None,
        false => OpaqueTable::in_world(world).set(id, component, value),
    };
    Ok(vec![EditOp::Opaque {
        id,
        component: component.to_owned(),
        value: previous,
    }])
}

/// Replaces a file's bytes if it still hashes to `before`; `after` comes from the blob store.
fn file(
    docs: Docs<'_>,
    path: &str,
    before: Option<&str>,
    after: Option<&str>,
) -> Result<Vec<EditOp>, ApplyError> {
    let fail = |reason: String| ApplyError::Document {
        path: path.to_owned(),
        reason,
        conflict: None,
    };
    let inverse = vec![EditOp::File {
        path: path.to_owned(),
        before: after.map(str::to_owned),
        after: before.map(str::to_owned),
    }];
    let docs = match docs {
        Docs::Skip => return Ok(inverse),
        Docs::Missing => return Err(fail("no documents are attached to this command log".into())),
        Docs::Use(docs) => docs,
    };
    let now = docs.read_bytes(path).map_err(&fail)?;
    let found = now.as_deref().map(bytes_hash);
    if found.as_deref() != before {
        return Err(ApplyError::Document {
            path: path.to_owned(),
            reason: "changed since it was read (another edit happened); read it again and retry"
                .into(),
            conflict: Some(DocumentConflict {
                expected: before.map(str::to_owned),
                found,
            }),
        });
    }
    let bytes = match after {
        None => None,
        Some(key) => Some(docs.get_blob(key).map_err(&fail)?.ok_or_else(|| {
            fail(format!(
                "its blob {key} is not in the blob store (.concordia/ddc was cleared?)"
            ))
        })?),
    };
    docs.write_bytes(path, bytes.as_deref()).map_err(fail)?;
    Ok(inverse)
}

/// Replaces a document if it still holds `before`; the inverse swaps the texts.
fn document(
    docs: Docs<'_>,
    path: &str,
    before: Option<&str>,
    after: Option<&str>,
) -> Result<Vec<EditOp>, ApplyError> {
    let fail = |reason: String| ApplyError::Document {
        path: path.to_owned(),
        reason,
        conflict: None,
    };
    let inverse = vec![EditOp::Document {
        path: path.to_owned(),
        before: after.map(str::to_owned),
        after: before.map(str::to_owned),
    }];
    let docs = match docs {
        Docs::Skip => return Ok(inverse),
        Docs::Missing => return Err(fail("no documents are attached to this command log".into())),
        Docs::Use(docs) => docs,
    };
    let now = docs.read(path).map_err(&fail)?;
    if now.as_deref() != before {
        return Err(ApplyError::Document {
            path: path.to_owned(),
            reason: "changed since it was read (another edit happened); read it again and retry"
                .into(),
            conflict: Some(DocumentConflict {
                expected: before.map(text_hash),
                found: now.as_deref().map(text_hash),
            }),
        });
    }
    docs.write(path, after).map_err(fail)?;
    Ok(inverse)
}

/// Reverts applied ops, newest first, all or nothing.
pub(crate) fn revert(
    world: &mut World,
    reg: &mut TypeRegistry,
    docs: Docs<'_>,
    ops: &[AppliedOp],
) -> Result<(), RunError> {
    run(world, reg, docs, ops.iter().rev().flat_map(|a| &a.inverse))
}

/// Re-applies ops in order, all or nothing.
pub(crate) fn reapply(
    world: &mut World,
    reg: &mut TypeRegistry,
    docs: Docs<'_>,
    ops: &[AppliedOp],
) -> Result<(), RunError> {
    run(world, reg, docs, ops.iter().map(|a| &a.op))
}

/// Applies `ops` in order; if one is refused, undoes the ones before it.
fn run<'o>(
    world: &mut World,
    reg: &mut TypeRegistry,
    docs: Docs<'_>,
    ops: impl IntoIterator<Item = &'o EditOp>,
) -> Result<(), RunError> {
    let mut done: Vec<Vec<EditOp>> = Vec::new();
    for op in ops {
        match apply(world, reg, docs, op) {
            Ok(inverse) => done.push(inverse),
            Err(refused) => {
                return Err(match unwind(world, reg, docs, &done) {
                    Ok(()) => RunError::Refused(refused),
                    Err(broken) => RunError::Broken(broken),
                });
            }
        }
    }
    Ok(())
}

/// Applies the inverses `done` collected, newest first.
fn unwind(
    world: &mut World,
    reg: &mut TypeRegistry,
    docs: Docs<'_>,
    done: &[Vec<EditOp>],
) -> Result<(), ApplyError> {
    done.iter()
        .rev()
        .flatten()
        .try_for_each(|op| apply(world, reg, docs, op).map(drop))
}

fn spawn(
    world: &mut World,
    reg: &mut TypeRegistry,
    id: EntityId,
    components: &BTreeMap<String, Value>,
) -> Result<Vec<EditOp>, EcsError> {
    let values = components
        .iter()
        .map(|(name, json)| component_from_json(reg, name, json.clone()))
        .collect::<Result<Vec<_>, _>>()?;
    world.spawn_with_id(id)?;
    for value in values {
        if let Err(e) = world.insert_dyn(id, value, reg) {
            world.despawn(id)?;
            return Err(e);
        }
    }
    Ok(vec![EditOp::Despawn { id }])
}

fn despawn(world: &mut World, id: EntityId) -> Result<Vec<EditOp>, EcsError> {
    let names = world
        .component_names(id)
        .ok_or(EcsError::NoSuchEntity(id))?;
    let components = names
        .into_iter()
        .map(|name| Ok((name.to_owned(), world.get_json(id, name)?)))
        .collect::<Result<BTreeMap<_, _>, EcsError>>()?;
    world.despawn(id)?;
    let opaque = world
        .resource_mut::<OpaqueTable>()
        .map(|t| t.take(id))
        .unwrap_or_default();
    let restore = opaque.into_iter().map(|(component, value)| EditOp::Opaque {
        id,
        component,
        value: Some(value),
    });
    Ok(std::iter::once(EditOp::Spawn { id, components })
        .chain(restore)
        .collect())
}

fn set(
    world: &mut World,
    reg: &mut TypeRegistry,
    id: EntityId,
    component: &str,
    value: Value,
) -> Result<Vec<EditOp>, EcsError> {
    let inverse = match world.set_json(id, component, value, reg)? {
        Some(old) => EditOp::SetComponent {
            id,
            component: component.to_owned(),
            value: old,
        },
        None => EditOp::RemoveComponent {
            id,
            component: component.to_owned(),
        },
    };
    Ok(vec![inverse])
}

fn remove(
    world: &mut World,
    reg: &mut TypeRegistry,
    id: EntityId,
    component: &str,
) -> Result<Vec<EditOp>, EcsError> {
    let old = world
        .remove_dyn(id, component)?
        .ok_or_else(|| EcsError::ComponentMissing {
            entity: id,
            component: component.to_owned(),
        })?;
    match old.to_json() {
        Ok(value) => Ok(vec![EditOp::SetComponent {
            id,
            component: component.to_owned(),
            value,
        }]),
        Err(e) => {
            world.insert_dyn(id, old, reg)?;
            Err(e.into())
        }
    }
}

/// Moves component type `component` to the version `to` describes; the inverse restores the
/// previous version (exactly: the registry keeps versions) and every previous value exactly.
fn migrate_type(
    world: &mut World,
    reg: &mut TypeRegistry,
    component: &str,
    to: &Value,
) -> Result<Vec<EditOp>, EcsError> {
    let fail = |message: String| EcsError::Dynamic {
        component: component.to_owned(),
        message,
    };
    let desc: TypeDesc = serde_json::from_value(to.clone())
        .map_err(|e| fail(format!("`to` is not a type description: {e}")))?;
    if desc.name != component {
        return Err(fail(format!(
            "the description is for {}, not {component}",
            desc.name
        )));
    }
    let old = current_description(reg, component)?;
    let ids = DynamicQuery {
        with: vec![component.to_owned()],
        without: Vec::new(),
    }
    .run(world, reg)?;
    let before = ids
        .iter()
        .map(|&id| Ok((id, world.get_json(id, component)?)))
        .collect::<Result<Vec<_>, EcsError>>()?;
    let info = register_dynamic_component(reg, &desc).map_err(|e| fail(e.to_string()))?;
    let migrated = world.migrate_dynamic(info, |v| migrate(v, info).map(|(new, _)| new));
    if let Err(e) = migrated {
        register_dynamic_component(reg, &old).map_err(|e| fail(e.to_string()))?;
        return Err(e);
    }
    let back = serde_json::to_value(&old).map_err(|e| fail(e.to_string()))?;
    Ok(restore_ops(component, back, before))
}

/// Undoes a migration without converting back (which can't invent removed fields): remove the
/// component, return the type to its old version with nothing stored, then set every old value.
fn restore_ops(component: &str, old: Value, before: Vec<(EntityId, Value)>) -> Vec<EditOp> {
    let removes: Vec<EditOp> = before
        .iter()
        .map(|(id, _)| EditOp::RemoveComponent {
            id: *id,
            component: component.to_owned(),
        })
        .collect();
    let back = EditOp::MigrateType {
        component: component.to_owned(),
        to: old,
    };
    let sets = before.into_iter().map(|(id, value)| EditOp::SetComponent {
        id,
        component: component.to_owned(),
        value,
    });
    removes
        .into_iter()
        .chain(std::iter::once(back))
        .chain(sets)
        .collect()
}

/// The description of script component `component`'s current version.
fn current_description(reg: &TypeRegistry, component: &str) -> Result<TypeDesc, EcsError> {
    let registration =
        reg.get_by_name(component)
            .ok_or_else(|| EcsError::ComponentNotRegistered {
                name: component.to_owned(),
            })?;
    if registration
        .data::<concordia_terra::ReflectComponent>()
        .is_none()
    {
        return Err(EcsError::NotAComponent {
            name: component.to_owned(),
        });
    }
    registration
        .desc()
        .cloned()
        .ok_or_else(|| EcsError::Dynamic {
            component: component.to_owned(),
            message: format!("{component} is a Rust type; only script types can be migrated"),
        })
}
