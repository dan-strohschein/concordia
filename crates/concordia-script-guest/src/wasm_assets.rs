//! Asset commands out through the gameplay world's `assets` imports (M21 21.9), after the run
//! recorded them; a create's returned name must be the one the SDK already gave the module.

use concordia_core::transient::TransientId;
use concordia_script_protocol::asset::{
    AssetCommand, AssetOp, InstanceData, InstanceEdit, MeshArrays, MeshPatch, Param, ParamValue,
    PixelFormat, TextureImage, mesh_items,
};

use crate::wasm::bindings::concordia::game::assets as w;

/// Sends `asset` (the run seeded `seed` has made `made` assets so far).
pub(crate) fn send(asset: AssetCommand, seed: u64, made: &mut u32) -> Result<(), String> {
    let record = asset.record;
    let expected = asset.op.creates().map(|kind| {
        let id = TransientId::scripted(kind, seed, *made);
        *made += 1;
        id
    });
    let created = match asset.op {
        AssetOp::CreateMesh(m) => Some(w::create_mesh(&mesh(m), record)?),
        AssetOp::ReplaceMesh(id, m) => none(w::replace_mesh(&id.to_string(), &mesh(m), record))?,
        AssetOp::PatchMesh(id, p) => none(w::patch_mesh(&id.to_string(), &patch(p), record))?,
        AssetOp::CreateMaterial { parent, params } => {
            Some(w::create_material(&parent, &list(params), record)?)
        }
        AssetOp::SetParams(id, params) => {
            none(w::set_params(&id.to_string(), &list(params), record))?
        }
        AssetOp::CreateTexture(t) => {
            let image = w::TextureImage {
                width: t.width,
                height: t.height,
                format: format(t.format),
                bytes: t.bytes,
            };
            Some(w::create_texture(&image, record)?)
        }
        AssetOp::CreateTextureArray(layers) => {
            let images: Vec<w::TextureImage> = layers
                .into_iter()
                .map(|t| w::TextureImage {
                    width: t.width,
                    height: t.height,
                    format: format(t.format),
                    bytes: t.bytes,
                })
                .collect();
            Some(w::create_texture_array(&images, record)?)
        }
        AssetOp::CreateEffect(text) => Some(w::create_effect(&text, record)?),
        AssetOp::PatchTexture(id, t) => {
            let patch = w::TexturePatch {
                x: t.x,
                y: t.y,
                width: t.width,
                height: t.height,
                bytes: t.bytes,
            };
            none(w::patch_texture(&id.to_string(), &patch, record))?
        }
        AssetOp::Release(id) => none(w::release(&id.to_string(), record))?,
        AssetOp::DrawMaterial { target, material } => {
            none(w::draw_material(&target.to_string(), &material, record))?
        }
        AssetOp::StampMaterial {
            target,
            material,
            at,
        } => {
            let at = w::StampRect {
                x: at.x,
                y: at.y,
                width: at.width,
                height: at.height,
            };
            none(w::stamp_material(
                &target.to_string(),
                &material,
                at,
                record,
            ))?
        }
        AssetOp::Instances { entity, edit } => none(w::edit_instances(
            entity_id(entity),
            &instance_edit(edit),
            record,
        ))?,
    };
    match (created, expected) {
        (Some(got), Some(want)) if got != want.to_string() => Err(format!(
            "the host named a created asset {got}, but the SDK named it {want}"
        )),
        _ => Ok(()),
    }
}

fn entity_id(id: concordia_core::id::EntityId) -> w::EntityId {
    let n = id.as_uuid().as_u128();
    w::EntityId {
        hi: (n >> 64) as u64,
        lo: n as u64,
    }
}

fn instance_edit(e: InstanceEdit) -> w::InstanceEdit {
    match e {
        InstanceEdit::Add(v) => w::InstanceEdit::Add(InstanceData::flatten(&v)),
        InstanceEdit::Set { first, instances } => {
            w::InstanceEdit::Set((first, InstanceData::flatten(&instances)))
        }
        InstanceEdit::Remove { first, count } => w::InstanceEdit::Remove((first, count)),
        InstanceEdit::Clear => w::InstanceEdit::Clear,
        InstanceEdit::Visible(n) => w::InstanceEdit::Visible(n),
    }
}

fn none(result: Result<(), String>) -> Result<Option<String>, String> {
    result.map(|()| None)
}

fn mesh(m: MeshArrays) -> w::MeshArrays {
    w::MeshArrays {
        positions: m.positions.into_flattened(),
        normals: m.normals.into_flattened(),
        tangents: m.tangents.into_flattened(),
        uv0: m.uv0.into_flattened(),
        uv1: m.uv1.into_flattened(),
        colors: m.colors.into_flattened(),
        indices: m.indices,
        custom0: m.custom0.into_flattened(),
        custom1: m.custom1.into_flattened(),
        custom2: m.custom2.into_flattened(),
        custom3: m.custom3.into_flattened(),
        joints: m.joints.into_flattened(),
        weights: m.weights.into_flattened(),
    }
}

fn patch(p: MeshPatch) -> w::MeshPatch {
    w::MeshPatch {
        first_vertex: p.first_vertex,
        positions: p.positions.into_flattened(),
        normals: p.normals.into_flattened(),
        tangents: p.tangents.into_flattened(),
        uv0: p.uv0.into_flattened(),
        uv1: p.uv1.into_flattened(),
        colors: p.colors.into_flattened(),
        first_index: p.first_index,
        indices: p.indices,
    }
}

/// Parameters the host sent (M21 21.49's material values).
pub(crate) fn from_list(params: Vec<w::Param>) -> Vec<Param> {
    params
        .into_iter()
        .map(|p| {
            let value = match p.value {
                w::ParamValue::Scalar(v) => ParamValue::Scalar(v),
                w::ParamValue::Vector(v) => ParamValue::Vector(v),
                w::ParamValue::Texture(t) => ParamValue::Texture(t),
                w::ParamValue::Json(j) => ParamValue::Json(j),
                w::ParamValue::Clear => ParamValue::Clear,
            };
            Param::new(p.name, value)
        })
        .collect()
}

fn list(params: Vec<Param>) -> Vec<w::Param> {
    params
        .into_iter()
        .map(|p| w::Param {
            name: p.name,
            value: match p.value {
                ParamValue::Scalar(v) => w::ParamValue::Scalar(v),
                ParamValue::Vector(v) => w::ParamValue::Vector(v),
                ParamValue::Texture(t) => w::ParamValue::Texture(t),
                ParamValue::Json(j) => w::ParamValue::Json(j),
                ParamValue::Clear => w::ParamValue::Clear,
            },
        })
        .collect()
}

fn format(f: PixelFormat) -> w::PixelFormat {
    match f {
        PixelFormat::Rgba8Srgb => w::PixelFormat::Rgba8Srgb,
        PixelFormat::Rgba8Linear => w::PixelFormat::Rgba8Linear,
        PixelFormat::Rgba16Float => w::PixelFormat::Rgba16Float,
        PixelFormat::R8 => w::PixelFormat::R8,
    }
}

/// A mesh's arrays from the WIT record (M21 21.39's `queries.mesh-arrays` answer).
pub(crate) fn mesh_arrays(m: w::MeshArrays) -> Result<MeshArrays, String> {
    Ok(MeshArrays {
        positions: mesh_items(m.positions, "positions")?,
        normals: mesh_items(m.normals, "normals")?,
        tangents: mesh_items(m.tangents, "tangents")?,
        uv0: mesh_items(m.uv0, "uv0")?,
        uv1: mesh_items(m.uv1, "uv1")?,
        colors: mesh_items(m.colors, "colors")?,
        indices: m.indices,
        custom0: mesh_items(m.custom0, "custom0")?,
        custom1: mesh_items(m.custom1, "custom1")?,
        custom2: mesh_items(m.custom2, "custom2")?,
        custom3: mesh_items(m.custom3, "custom3")?,
        joints: mesh_items(m.joints, "joints")?,
        weights: mesh_items(m.weights, "weights")?,
    })
}

/// A texture from the WIT record (M21 21.29's `queries.texture` answer).
pub(crate) fn texture(t: w::TextureImage) -> TextureImage {
    TextureImage {
        width: t.width,
        height: t.height,
        format: match t.format {
            w::PixelFormat::Rgba8Srgb => PixelFormat::Rgba8Srgb,
            w::PixelFormat::Rgba8Linear => PixelFormat::Rgba8Linear,
            w::PixelFormat::Rgba16Float => PixelFormat::Rgba16Float,
            w::PixelFormat::R8 => PixelFormat::R8,
        },
        bytes: t.bytes,
    }
}
