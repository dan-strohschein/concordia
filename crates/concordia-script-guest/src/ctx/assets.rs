//! Asset commands (M21 21.9, ADR-0440): meshes, material instances and textures made at run
//! time. Each is checked here (errors reach the module's code), named at once
//! ([`TransientId::scripted`]), and applied after the run, in plan order.

use concordia_core::transient::TransientId;
use concordia_script_protocol::Command;
use concordia_script_protocol::asset::{
    AssetCommand, AssetOp, MeshArrays, MeshPatch, Param, TextureImage, TexturePatch,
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
