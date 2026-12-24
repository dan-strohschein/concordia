//! The `concordia:game/assets` imports (M21 21.9): each call is converted to the protocol's
//! asset command, checked like the guest SDK checks it, named (creates) and kept with the run's
//! output; `concordia-script` stages it with the rest. Nothing touches the world here.

use concordia_core::id::EntityId;
use concordia_core::transient::TransientId;
use concordia_script::protocol::Command;
use concordia_script::protocol::asset::{
    AssetCommand, AssetOp, InstanceData, InstanceEdit, MeshArrays, MeshPatch, Param, ParamValue,
    PixelFormat, TextureImage, TexturePatch, mesh_items,
};

use crate::bindings::concordia::game::assets as w;

/// One run's asset commands and pauses (M21 21.27), in call order, and how many assets it
/// created.
#[derive(Debug, Default)]
pub(crate) struct RunAssets {
    /// The run's seed (names its creates).
    pub(crate) seed: u64,
    /// Creates so far.
    made: u32,
    /// The commands, as protocol commands.
    pub(crate) commands: Vec<Command>,
}

impl RunAssets {
    /// A run seeded `seed`.
    pub(crate) fn new(seed: u64) -> Self {
        Self {
            seed,
            ..Self::default()
        }
    }

    /// Checks and keeps `op`; a create returns its new id.
    fn push(&mut self, op: AssetOp, record: bool) -> Result<Option<TransientId>, String> {
        op.check()?;
        let id = op.creates().map(|kind| {
            let id = TransientId::scripted(kind, self.seed, self.made);
            self.made += 1;
            id
        });
        self.commands
            .push(Command::Asset(Box::new(AssetCommand { op, record })));
        Ok(id)
    }

    fn create(&mut self, op: Result<AssetOp, String>, record: bool) -> Result<String, String> {
        match self.push(op?, record)? {
            Some(id) => Ok(id.to_string()),
            None => Err("not a create".to_owned()),
        }
    }

    fn change(&mut self, op: Result<AssetOp, String>, record: bool) -> Result<(), String> {
        self.push(op?, record).map(drop)
    }
}

impl w::Host for crate::backend::RunState {
    fn create_mesh(&mut self, mesh: w::MeshArrays, record: bool) -> Result<String, String> {
        self.count_out();
        self.assets
            .create(mesh_arrays(mesh).map(AssetOp::CreateMesh), record)
    }

    fn replace_mesh(
        &mut self,
        id: String,
        mesh: w::MeshArrays,
        record: bool,
    ) -> Result<(), String> {
        self.count_out();
        let op = transient(&id).and_then(|id| Ok(AssetOp::ReplaceMesh(id, mesh_arrays(mesh)?)));
        self.assets.change(op, record)
    }

    fn patch_mesh(&mut self, id: String, patch: w::MeshPatch, record: bool) -> Result<(), String> {
        self.count_out();
        let op = transient(&id).and_then(|id| Ok(AssetOp::PatchMesh(id, mesh_patch(patch)?)));
        self.assets.change(op, record)
    }

    fn create_material(
        &mut self,
        parent: String,
        params: Vec<w::Param>,
        record: bool,
    ) -> Result<String, String> {
        self.count_out();
        let params = params.into_iter().map(param).collect();
        self.assets
            .create(Ok(AssetOp::CreateMaterial { parent, params }), record)
    }

    fn set_params(
        &mut self,
        id: String,
        params: Vec<w::Param>,
        record: bool,
    ) -> Result<(), String> {
        self.count_out();
        let params = params.into_iter().map(param).collect();
        let op = transient(&id).map(|id| AssetOp::SetParams(id, params));
        self.assets.change(op, record)
    }

    fn create_texture(&mut self, image: w::TextureImage, record: bool) -> Result<String, String> {
        self.count_out();
        let op = AssetOp::CreateTexture(TextureImage {
            width: image.width,
            height: image.height,
            format: format(image.format),
            bytes: image.bytes,
        });
        self.assets.create(Ok(op), record)
    }

    fn create_effect(&mut self, description: String, record: bool) -> Result<String, String> {
        self.count_out();
        self.assets
            .create(Ok(AssetOp::CreateEffect(description)), record)
    }

    fn create_texture_array(
        &mut self,
        layers: Vec<w::TextureImage>,
        record: bool,
    ) -> Result<String, String> {
        self.count_out();
        let layers = layers
            .into_iter()
            .map(|image| TextureImage {
                width: image.width,
                height: image.height,
                format: format(image.format),
                bytes: image.bytes,
            })
            .collect();
        self.assets
            .create(Ok(AssetOp::CreateTextureArray(layers)), record)
    }

    fn patch_texture(
        &mut self,
        id: String,
        patch: w::TexturePatch,
        record: bool,
    ) -> Result<(), String> {
        self.count_out();
        let patch = TexturePatch {
            x: patch.x,
            y: patch.y,
            width: patch.width,
            height: patch.height,
            bytes: patch.bytes,
        };
        let op = transient(&id).map(|id| AssetOp::PatchTexture(id, patch));
        self.assets.change(op, record)
    }

    fn release(&mut self, id: String, record: bool) -> Result<(), String> {
        self.count_out();
        self.assets
            .change(transient(&id).map(AssetOp::Release), record)
    }

    fn draw_material(
        &mut self,
        target: String,
        material: String,
        record: bool,
    ) -> Result<(), String> {
        self.count_out();
        let op = transient(&target).map(|target| AssetOp::DrawMaterial { target, material });
        self.assets.change(op, record)
    }

    fn stamp_material(
        &mut self,
        target: String,
        material: String,
        at: w::StampRect,
        record: bool,
    ) -> Result<(), String> {
        self.count_out();
        let at = concordia_script_protocol::asset::StampRect {
            x: at.x,
            y: at.y,
            width: at.width,
            height: at.height,
        };
        let op = transient(&target).map(|target| AssetOp::StampMaterial {
            target,
            material,
            at,
        });
        self.assets.change(op, record)
    }

    fn edit_instances(
        &mut self,
        entity: w::EntityId,
        edit: w::InstanceEdit,
        record: bool,
    ) -> Result<(), String> {
        self.count_out();
        let op = entity_id(entity).and_then(|entity| {
            Ok(AssetOp::Instances {
                entity,
                edit: instance_edit(edit)?,
            })
        });
        self.assets.change(op, record)
    }
}

pub(crate) fn entity_id(id: w::EntityId) -> Result<EntityId, String> {
    let uuid = uuid::Uuid::from_u128((u128::from(id.hi) << 64) | u128::from(id.lo));
    EntityId::try_from(uuid).map_err(|e| format!("entity {uuid}: {e}"))
}

fn instance_edit(e: w::InstanceEdit) -> Result<InstanceEdit, String> {
    Ok(match e {
        w::InstanceEdit::Add(v) => InstanceEdit::Add(InstanceData::from_flat(&v)?),
        w::InstanceEdit::Set((first, v)) => InstanceEdit::Set {
            first,
            instances: InstanceData::from_flat(&v)?,
        },
        w::InstanceEdit::Remove((first, count)) => InstanceEdit::Remove { first, count },
        w::InstanceEdit::Clear => InstanceEdit::Clear,
        w::InstanceEdit::Visible(n) => InstanceEdit::Visible(n),
    })
}

fn transient(text: &str) -> Result<TransientId, String> {
    text.parse().map_err(|e| format!("{e}"))
}

fn mesh_arrays(m: w::MeshArrays) -> Result<MeshArrays, String> {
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

fn mesh_patch(p: w::MeshPatch) -> Result<MeshPatch, String> {
    Ok(MeshPatch {
        first_vertex: p.first_vertex,
        positions: mesh_items(p.positions, "positions")?,
        normals: mesh_items(p.normals, "normals")?,
        tangents: mesh_items(p.tangents, "tangents")?,
        uv0: mesh_items(p.uv0, "uv0")?,
        uv1: mesh_items(p.uv1, "uv1")?,
        colors: mesh_items(p.colors, "colors")?,
        first_index: p.first_index,
        indices: p.indices,
    })
}

fn param(p: w::Param) -> Param {
    let value = match p.value {
        w::ParamValue::Scalar(v) => ParamValue::Scalar(v),
        w::ParamValue::Vector(v) => ParamValue::Vector(v),
        w::ParamValue::Texture(t) => ParamValue::Texture(t),
        w::ParamValue::Json(j) => ParamValue::Json(j),
        w::ParamValue::Clear => ParamValue::Clear,
    };
    Param::new(p.name, value)
}

/// Parameters back to the guest (M21 21.49's material values).
pub(crate) fn wit_params(params: Vec<Param>) -> Vec<w::Param> {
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

fn format(f: w::PixelFormat) -> PixelFormat {
    match f {
        w::PixelFormat::Rgba8Srgb => PixelFormat::Rgba8Srgb,
        w::PixelFormat::Rgba8Linear => PixelFormat::Rgba8Linear,
        w::PixelFormat::Rgba16Float => PixelFormat::Rgba16Float,
        w::PixelFormat::R8 => PixelFormat::R8,
    }
}

/// A mesh's arrays as the WIT record, flattened (M21 21.39's `queries.mesh-arrays` answer).
pub(crate) fn wit_mesh_arrays(m: MeshArrays) -> w::MeshArrays {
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

/// A texture as the WIT record (M21 21.29's `queries.texture` answer).
pub(crate) fn wit_texture(t: TextureImage) -> w::TextureImage {
    w::TextureImage {
        width: t.width,
        height: t.height,
        format: match t.format {
            PixelFormat::Rgba8Srgb => w::PixelFormat::Rgba8Srgb,
            PixelFormat::Rgba8Linear => w::PixelFormat::Rgba8Linear,
            PixelFormat::Rgba16Float => w::PixelFormat::Rgba16Float,
            PixelFormat::R8 => w::PixelFormat::R8,
        },
        bytes: t.bytes,
    }
}
