//! Asset commands (M21 21.9, ADR-0440): meshes, material instances and textures made at run
//! time, and instance edits (M21 21.11). Each is checked here (errors reach the module's code), named at once
//! ([`TransientId::scripted`]), and applied after the run, in plan order.

use concordia_core::id::EntityId;
use concordia_core::transient::TransientId;
use concordia_script_protocol::Command;
use concordia_script_protocol::asset::{
    AssetCommand, AssetOp, InstanceData, InstanceEdit, MeshArrays, MeshPatch, Param, TextureImage,
    TexturePatch,
};

use super::RunCtx;

impl RunCtx<'_> {
    /// Whether this run's later asset commands are recorded in the play session's log (the
    /// default). Turn it off for content the module makes again each tick (a replay re-runs the
    /// module and makes it alike).
    pub fn set_recording(&mut self, on: bool) {
        self.recording = on;
    }

    /// Makes a mesh; returns its reference, usable at once in component values.
    pub fn create_mesh(&mut self, mesh: MeshArrays) -> Result<TransientId, String> {
        self.create(AssetOp::CreateMesh(mesh))
    }

    /// Replaces mesh `id` whole.
    pub fn replace_mesh(&mut self, id: TransientId, mesh: MeshArrays) -> Result<(), String> {
        self.change(AssetOp::ReplaceMesh(id, mesh))
    }

    /// Replaces part of mesh `id`'s vertex streams or indices.
    pub fn patch_mesh(&mut self, id: TransientId, patch: MeshPatch) -> Result<(), String> {
        self.change(AssetOp::PatchMesh(id, patch))
    }

    /// Makes a material instance (Unreal's Dynamic Material Instance) of `parent`: a material
    /// asset, a built-in or another instance (`transient:material/…`).
    pub fn create_material(
        &mut self,
        parent: &str,
        params: Vec<Param>,
    ) -> Result<TransientId, String> {
        self.create(AssetOp::CreateMaterial {
            parent: parent.to_owned(),
            params,
        })
    }

    /// Sets (or, with `ParamValue::Clear`, drops) material instance `id`'s parameters.
    pub fn set_params(&mut self, id: TransientId, params: Vec<Param>) -> Result<(), String> {
        self.change(AssetOp::SetParams(id, params))
    }

    /// Sets one texture parameter of a material instance (M21 21.37; Unreal's Dynamic Material
    /// Instance `SetTextureParameterValue`): `name` is `<node>.<field>`
    /// (`surface.normal_texture`; see [`crate::material`]) and `texture` any texture reference.
    pub fn set_texture_parameter(
        &mut self,
        id: TransientId,
        name: &str,
        texture: &str,
    ) -> Result<(), String> {
        self.set_params(id, vec![Param::texture(name, texture)])
    }

    /// Makes a single-mip texture.
    pub fn create_texture(&mut self, image: TextureImage) -> Result<TransientId, String> {
        self.create(AssetOp::CreateTexture(image))
    }

    /// Writes a rectangle of texture `id`.
    pub fn patch_texture(&mut self, id: TransientId, patch: TexturePatch) -> Result<(), String> {
        self.change(AssetOp::PatchTexture(id, patch))
    }

    /// Releases asset `id` (stop referencing it first).
    pub fn release(&mut self, id: TransientId) -> Result<(), String> {
        self.change(AssetOp::Release(id))
    }

    /// Appends instances to `entity`'s `InstancedMesh` (M21 21.11; Unreal's AddInstances).
    pub fn add_instances(
        &mut self,
        entity: EntityId,
        instances: Vec<InstanceData>,
    ) -> Result<(), String> {
        self.edit_instances(entity, InstanceEdit::Add(instances))
    }

    /// Replaces `entity`'s instances from `first` (Unreal's BatchUpdateInstancesTransforms,
    /// Godot's `set_instance_transform`/`_color`/`_custom_data`); only this range is re-sent.
    pub fn set_instances(
        &mut self,
        entity: EntityId,
        first: u32,
        instances: Vec<InstanceData>,
    ) -> Result<(), String> {
        self.edit_instances(entity, InstanceEdit::Set { first, instances })
    }

    /// Removes `count` of `entity`'s instances from `first`.
    pub fn remove_instances(
        &mut self,
        entity: EntityId,
        first: u32,
        count: u32,
    ) -> Result<(), String> {
        self.edit_instances(entity, InstanceEdit::Remove { first, count })
    }

    /// Removes every instance of `entity` (Unreal's ClearInstances).
    pub fn clear_instances(&mut self, entity: EntityId) -> Result<(), String> {
        self.edit_instances(entity, InstanceEdit::Clear)
    }

    /// Draws only `entity`'s first `n` instances (none: all; Godot's `visible_instance_count`).
    pub fn set_visible_instances(
        &mut self,
        entity: EntityId,
        n: Option<u32>,
    ) -> Result<(), String> {
        self.edit_instances(entity, InstanceEdit::Visible(n))
    }

    fn edit_instances(&mut self, entity: EntityId, edit: InstanceEdit) -> Result<(), String> {
        self.change(AssetOp::Instances { entity, edit })
    }

    fn create(&mut self, op: AssetOp) -> Result<TransientId, String> {
        let kind = op.creates().ok_or("not a create")?;
        op.check()?;
        let id = TransientId::scripted(kind, self.tick.seed, self.made);
        self.made += 1;
        self.push_asset(op);
        Ok(id)
    }

    fn change(&mut self, op: AssetOp) -> Result<(), String> {
        op.check()?;
        self.push_asset(op);
        Ok(())
    }

    fn push_asset(&mut self, op: AssetOp) {
        let record = self.recording;
        self.out
            .commands
            .push(Command::Asset(AssetCommand { op, record }));
    }
}
