//! Script asset commands (M21 21.9, ADR-0440): the play world's queue of what script runs asked
//! for, applied in order through [`TransientSession::apply_as`] (the one path every transient
//! change takes), each as its script's actor, at its tick, recorded unless the script said not.

use std::collections::BTreeMap;

use concordia_command::Actor;
use concordia_core::id::EntityId;
use concordia_script_protocol::asset::{
    AssetOp, InstanceData, InstanceEdit, MeshArrays, MeshPatch, Param, ParamValue, PixelFormat,
    TextureImage, TexturePatch,
};
use concordia_script_protocol::{AssetQueue, QueuedAsset};
use concordia_terra::World;
use serde_json::Value;

use super::mesh::MeshRange;
use super::texture::TextureRegion;
use super::{
    MaterialInstance, MeshStreams, TransientAsset, TransientError, TransientOp, TransientSession,
    TransientUpdate,
};
use crate::data::{TextureData, TextureFormat};
use crate::source::AssetSource;
use crate::{InstancedMesh, MeshInstance};

/// A queued script asset command the assets refused (nothing changed for it).
#[derive(Debug, Clone, PartialEq)]
pub struct ScriptAssetRefusal {
    /// `script:<module>`.
    pub actor: String,
    /// The tick its run was in.
    pub tick: u64,
    /// Why.
    pub error: String,
}

/// Builds an effect artifact from a script's description (`.vfx.ron` text, M21 21.50), checked
/// as the effect importer checks a file; the vfx module provides it.
pub trait EffectBuilder: Send + Sync {
    /// The artifact bytes for `description`, or why it is refused.
    fn build(&self, description: &str) -> Result<Vec<u8>, String>;
}

/// The play world's effect builder (a resource the vfx module inserts; without one, scripts'
/// effects are refused).
#[derive(Clone)]
pub struct ScriptEffects(pub std::sync::Arc<dyn EffectBuilder>);

impl std::fmt::Debug for ScriptEffects {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ScriptEffects")
    }
}

/// Applies the world's queued script asset commands, oldest first, reading non-transient
/// parent materials from `parents`; returns (and logs) the ones refused. Does nothing without
/// a transient session (not a play world).
pub fn apply_script_assets(
    world: &mut World,
    parents: &mut dyn AssetSource,
) -> Vec<ScriptAssetRefusal> {
    let Some(queued) = world.resource_mut::<AssetQueue>().map(AssetQueue::take) else {
        return Vec::new();
    };
    if world.resource::<TransientSession>().is_none() {
        return Vec::new();
    }
    let refused = queued
        .into_iter()
        .filter_map(|q| apply_queued(world, q, parents).err())
        .inspect(|r| {
            tracing::warn!(target: "concordia::assets", actor = %r.actor, tick = r.tick, error = %r.error, "script asset command refused");
        })
        .collect();
    crate::script_materials::publish_materials(world);
    refused
}

/// Applies one queued command: an instance edit to its entity's `InstancedMesh` (M21 21.11),
/// anything else to the transient session.
fn apply_queued(
    world: &mut World,
    queued: QueuedAsset,
    parents: &mut dyn AssetSource,
) -> Result<(), ScriptAssetRefusal> {
    if let AssetOp::Instances { entity, edit } = &queued.command.op {
        return edit_instances(world, *entity, edit).map_err(|error| ScriptAssetRefusal {
            actor: queued.actor.clone(),
            tick: queued.tick,
            error,
        });
    }
    let stamp = match &queued.command.op {
        AssetOp::DrawMaterial { target, material } => Some((*target, None, material)),
        AssetOp::StampMaterial {
            target,
            material,
            at,
        } => Some((*target, Some(*at), material)),
        _ => None,
    };
    let drawn = match stamp {
        Some((target, at, material)) => {
            let drawn =
                super::draw::draw(world, (target, at), material, parents).map_err(|error| {
                    ScriptAssetRefusal {
                        actor: queued.actor.clone(),
                        tick: queued.tick,
                        error,
                    }
                })?;
            match drawn {
                super::draw::Drawn::Texels(update) => Some(TransientOp::Update {
                    id: target,
                    update: *update,
                }),
                // The renderer draws it; the registry is unchanged.
                super::draw::Drawn::Queued => return Ok(()),
            }
        }
        None => None,
    };
    let effects = world.resource::<ScriptEffects>().cloned();
    match world.resource_mut::<TransientSession>() {
        Some(session) => apply_one(session, queued, drawn, parents, effects.as_ref()),
        None => Ok(()),
    }
}

/// Applies `edit` to `entity`'s instances.
fn edit_instances(world: &mut World, entity: EntityId, edit: &InstanceEdit) -> Result<(), String> {
    let Some(mesh) = world.get_mut::<InstancedMesh>(entity) else {
        return Err(format!("entity {entity} has no InstancedMesh"));
    };
    let result = match edit {
        InstanceEdit::Add(items) => mesh.add(&instances(items)).map(drop),
        InstanceEdit::Set {
            first,
            instances: items,
        } => mesh.set(*first, &instances(items)),
        InstanceEdit::Remove { first, count } => mesh.remove(*first, *count),
        InstanceEdit::Clear => {
            mesh.clear();
            Ok(())
        }
        InstanceEdit::Visible(n) => {
            mesh.set_visible(*n);
            Ok(())
        }
    };
    result.map_err(|e| e.to_string())
}

/// The protocol's instances as the component's.
fn instances(items: &[InstanceData]) -> Vec<MeshInstance> {
    items
        .iter()
        .map(|i| MeshInstance {
            transform: concordia_scene::builtin::Transform {
                translation: i.translation.into(),
                rotation: concordia_core::math::Quat::from_array(i.rotation),
                scale: i.scale.into(),
            },
            color: i.color,
            custom: i.custom,
        })
        .collect()
}

/// Applies `queued` (`drawn`: a material draw's texels, already painted).
fn apply_one(
    session: &mut TransientSession,
    queued: QueuedAsset,
    drawn: Option<TransientOp>,
    parents: &mut dyn AssetSource,
    effects: Option<&ScriptEffects>,
) -> Result<(), ScriptAssetRefusal> {
    let refuse = |error: String| ScriptAssetRefusal {
        actor: queued.actor.clone(),
        tick: queued.tick,
        error,
    };
    let actor: Actor = queued
        .actor
        .parse()
        .map_err(|e: concordia_command::ActorError| refuse(e.to_string()))?;
    let record = queued.command.record.into();
    let op = match drawn {
        Some(op) => op,
        None => transient_op(queued.command.op, queued.created, effects)
            .map_err(|e| refuse(e.to_string()))?,
    };
    let id = session
        .apply_as(op, &actor, queued.tick, parents, record)
        .map_err(|e| refuse(e.to_string()))?;
    if queued.created == Some(id) {
        session.assets.set_maker(id, &queued.processor);
    }
    Ok(())
}

/// The transient op for a script's asset op (`created`: the id a create was named).
fn transient_op(
    op: AssetOp,
    created: Option<concordia_core::transient::TransientId>,
    effects: Option<&ScriptEffects>,
) -> Result<TransientOp, TransientError> {
    let create = |asset| match created {
        Some(id) => Ok(TransientOp::CreateNamed { id, asset }),
        None => Err(TransientError::material("id", "a create without a name")),
    };
    let update = |id, update| Ok(TransientOp::Update { id, update });
    match op {
        AssetOp::CreateMesh(m) => create(TransientAsset::Mesh(streams(m).into_mesh())),
        AssetOp::ReplaceMesh(id, m) => {
            update(id, TransientUpdate::Mesh(Box::new(streams(m).into_mesh())))
        }
        AssetOp::PatchMesh(id, p) => update(id, TransientUpdate::MeshRange(range(p))),
        AssetOp::CreateMaterial { parent, params } => {
            let parent = parent.parse().map_err(|e: crate::AssetRefError| {
                TransientError::material("parent", e.to_string())
            })?;
            let parameters = overrides(params, false)?;
            create(TransientAsset::Material(MaterialInstance {
                parent,
                parameters,
            }))
        }
        AssetOp::SetParams(id, params) => {
            update(id, TransientUpdate::Material(overrides(params, true)?))
        }
        AssetOp::CreateTexture(t) => create(TransientAsset::Texture(texture(t))),
        AssetOp::CreateTextureArray(layers) => create(TransientAsset::Texture(array(&layers)?)),
        AssetOp::PatchTexture(id, p) => update(id, TransientUpdate::TextureRegion(region(p))),
        AssetOp::CreateEffect(text) => {
            let builder = effects.ok_or_else(|| {
                TransientError::effect("effects need the vfx module in the play world")
            })?;
            let bytes = builder.0.build(&text).map_err(TransientError::effect)?;
            create(TransientAsset::Effect(bytes))
        }
        AssetOp::Release(id) => Ok(TransientOp::Release { id }),
        AssetOp::Instances { .. } => Err(TransientError::material(
            "op",
            "instance edits change entities",
        )),
        AssetOp::DrawMaterial { .. } | AssetOp::StampMaterial { .. } => Err(
            TransientError::material("op", "a material draw is painted before it applies"),
        ),
    }
}

/// The API's mesh streams (missing normals, tangents and UVs are filled the same way).
fn streams(m: MeshArrays) -> MeshStreams {
    MeshStreams {
        positions: m.positions,
        normals: m.normals,
        tangents: m.tangents,
        uv0: m.uv0,
        uv1: m.uv1,
        colors: m.colors,
        indices: m.indices,
        custom0: m.custom0,
        custom1: m.custom1,
        custom2: m.custom2,
        custom3: m.custom3,
    }
}

fn range(p: MeshPatch) -> MeshRange {
    MeshRange {
        first_vertex: p.first_vertex,
        positions: p.positions,
        normals: p.normals,
        tangents: p.tangents,
        uv0: p.uv0,
        uv1: p.uv1,
        colors: p.colors,
        first_index: p.first_index,
        indices: p.indices,
    }
}

/// Parameters as overrides; `Clear` is a `null` (removes one) in an update, and nothing in a
/// create.
fn overrides(params: Vec<Param>, update: bool) -> Result<BTreeMap<String, Value>, TransientError> {
    let mut out = BTreeMap::new();
    for Param { name, value } in params {
        let json = match value {
            ParamValue::Scalar(v) => Value::from(v),
            ParamValue::Vector(v) => Value::from(v),
            ParamValue::Texture(t) => Value::String(t),
            ParamValue::Json(text) => serde_json::from_str(&text)
                .map_err(|e| TransientError::material(name.clone(), format!("not JSON: {e}")))?,
            ParamValue::Clear if update => Value::Null,
            ParamValue::Clear => continue,
        };
        out.insert(name, json);
    }
    Ok(out)
}

fn texture(t: TextureImage) -> TextureData {
    TextureData {
        width: t.width,
        height: t.height,
        format: match t.format {
            PixelFormat::Rgba8Srgb => TextureFormat::Rgba8Srgb,
            PixelFormat::Rgba8Linear => TextureFormat::Rgba8Linear,
            PixelFormat::Rgba16Float => TextureFormat::Rgba16Float,
            PixelFormat::R8 => TextureFormat::R8,
        },
        mips: vec![t.bytes],
    }
}

/// A texture array packed with its mip chain (M21 21.44; `TextureArray`'s layout keeps every
/// layer whole down the chain).
fn array(layers: &[TextureImage]) -> Result<TextureData, TransientError> {
    let packed = concordia_script_protocol::asset::array::TextureArray::pack(layers)
        .map_err(|e| TransientError::texture("layers", e))?;
    Ok(crate::mips::with_mips(
        texture(packed.image),
        packed.layout.mips,
    ))
}

fn region(p: TexturePatch) -> TextureRegion {
    TextureRegion {
        x: p.x,
        y: p.y,
        width: p.width,
        height: p.height,
        bytes: p.bytes,
    }
}
