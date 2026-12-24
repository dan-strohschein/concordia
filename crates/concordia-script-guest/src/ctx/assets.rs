//! Asset commands (M21 21.9, ADR-0440): meshes, material instances and textures made at run
//! time, and instance edits (M21 21.11). Each is checked here (errors reach the module's code), named at once
//! ([`TransientId::scripted`]), and applied after the run, in plan order.

use concordia_core::id::EntityId;
use concordia_core::transient::TransientId;
use concordia_script_protocol::AssetRef;
use concordia_script_protocol::Command;
use concordia_script_protocol::asset::array::ArrayLayout;
use concordia_script_protocol::asset::{
    AssetCommand, AssetOp, InstanceData, InstanceEdit, MeshArrays, MeshPatch, Param, ParamValue,
    TextureImage, TexturePatch,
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

    /// Builds a particle effect from `description`, `.vfx.ron` text (M21 21.50; Godot's
    /// `GPUParticles3D.new()` with a `ParticleProcessMaterial` and draw passes set in code,
    /// Niagara's system with user parameters). Play it with
    /// `spawn_effect(&VfxEffect::new(reference), at)` and change its user parameters with
    /// `set_effect_parameter`. The host checks the description as the effect importer does
    /// (built-in modules only); a refused one is logged and plays nothing.
    pub fn create_effect(&mut self, description: &str) -> Result<AssetRef, String> {
        self.create(AssetOp::CreateEffect(description.to_owned()))
            .map(AssetRef::Transient)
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

    /// Sets one named parameter of material instance `id` (M21 21.40; Unreal's
    /// `SetScalarParameterValue` / `SetVectorParameterValue`, Godot's `set_shader_parameter`):
    /// `name` is a parameter of the parent's Slang file or a `param.*` node of its graph (a
    /// translated `.gdshader`'s uniform keeps its name), and `value` is shaped by its kind.
    pub fn set_parameter(
        &mut self,
        id: TransientId,
        name: &str,
        value: ParamValue,
    ) -> Result<(), String> {
        self.set_params(id, vec![Param::new(name, value)])
    }

    /// Makes a texture array (M21 21.40; mips since 21.44; Unreal's `UTexture2DArray`, Godot's
    /// `Texture2DArray.create_from_images`) from layers of one size and format: the host packs
    /// them with a mip chain ([`ArrayLayout`]); bind it with
    /// [`RunCtx::set_texture_array_parameter`].
    pub fn create_texture_array(
        &mut self,
        layers: &[TextureImage],
    ) -> Result<TextureArrayRef, String> {
        let layout = ArrayLayout::of(layers)?;
        let id = self.create(AssetOp::CreateTextureArray(layers.to_vec()))?;
        Ok(TextureArrayRef { id, layout })
    }

    /// Binds volume texture `texture` (an imported `NoiseTexture3D`, packed as square slices) to
    /// material instance `id`'s volume parameter `name` (a translated `sampler3D`; M21 21.59,
    /// Unreal's `SetTextureParameterValue` with a volume texture): the texture and its layout,
    /// read from its size. Reads the texture once: bind at setup, not every frame.
    pub fn set_volume_texture_parameter(
        &mut self,
        id: TransientId,
        name: &str,
        texture: &str,
    ) -> Result<(), String> {
        let image = self.read_texture(texture)?;
        let layout = ArrayLayout::volume(image.width, image.height)?;
        self.set_params(id, layout.params(name, texture))
    }

    /// Binds texture array `array` to material instance `id`'s array parameter `name` (a
    /// translated `sampler2DArray` uniform): the texture and its layout.
    pub fn set_texture_array_parameter(
        &mut self,
        id: TransientId,
        name: &str,
        array: &TextureArrayRef,
    ) -> Result<(), String> {
        self.set_params(id, array.params(name))
    }

    /// Makes a single-mip texture.
    pub fn create_texture(&mut self, image: TextureImage) -> Result<TransientId, String> {
        self.create(AssetOp::CreateTexture(image))
    }

    /// Separate imported roughness and metallic maps, each read through its channel, packed as
    /// one texture for [`crate::material::metallic_roughness_texture`] (M21 21.66; Unreal's
    /// separate Roughness and Metallic texture parameters, Godot's `roughness_texture` and
    /// `metallic_texture`): see [`crate::material::pack_metallic_roughness`]. Reads the textures
    /// once: make it at setup, not every frame.
    pub fn create_metallic_roughness_texture(
        &mut self,
        roughness: Option<(&str, crate::material::TextureChannel)>,
        metallic: Option<(&str, crate::material::TextureChannel)>,
    ) -> Result<TransientId, String> {
        let read = |map: Option<(&str, crate::material::TextureChannel)>| {
            map.map(|(r, c)| self.texture_image(r).map(|image| (image, c)))
                .transpose()
        };
        let (roughness, metallic) = (read(roughness)?, read(metallic)?);
        let packed = crate::material::pack_metallic_roughness(
            roughness.as_ref().map(|(i, c)| (i, *c)),
            metallic.as_ref().map(|(i, c)| (i, *c)),
        )?;
        let texture = packed
            .to_texture(crate::image::ColorSpace::Linear)
            .map_err(|e| e.to_string())?;
        self.create_texture(texture)
    }

    /// Makes a render target (M21 21.49; Unreal's `UTextureRenderTarget2D`, made with
    /// `CreateRenderTarget2D`): a `width` × `height` sRGB RGBA8 texture, transparent black, for
    /// [`draw_material_to_render_target`](Self::draw_material_to_render_target) to fill and any
    /// material to sample (`set_texture_parameter`). At most
    /// [`MAX_RENDER_TARGET_SIZE`](concordia_script_protocol::asset::MAX_RENDER_TARGET_SIZE)
    /// (4096) texels a side.
    pub fn create_render_target(&mut self, width: u32, height: u32) -> Result<TransientId, String> {
        use concordia_script_protocol::asset::PixelFormat;
        self.create_render_target_with(width, height, PixelFormat::Rgba8Srgb)
    }

    /// [`create_render_target`](Self::create_render_target) in `format` (M21 21.62; Unreal's
    /// `ETextureRenderTargetFormat`): `Rgba8Srgb` (the default), `Rgba8Linear` or `Rgba16Float`
    /// (`RTF_RGBA16f`: half-float texels, so a feedback field keeps its precision).
    pub fn create_render_target_with(
        &mut self,
        width: u32,
        height: u32,
        format: concordia_script_protocol::asset::PixelFormat,
    ) -> Result<TransientId, String> {
        use concordia_script_protocol::asset::MAX_RENDER_TARGET_SIZE as MAX;
        if width == 0 || height == 0 || width > MAX || height > MAX {
            return Err(format!(
                "a render target is 1..={MAX} texels a side, got {width}×{height}"
            ));
        }
        if !format.is_render_target() {
            return Err(format!("a render target is RGBA, not {format:?}"));
        }
        let bytes = vec![0; width as usize * height as usize * format.bytes_per_pixel()];
        self.create_texture(TextureImage {
            width,
            height,
            format,
            bytes,
        })
    }

    /// Draws `Ui`-domain material `material` over the whole of render target `target`,
    /// replacing its texels, after this run (M21 21.49; Unreal's
    /// `UKismetRenderingLibrary::DrawMaterialToRenderTarget`): the material's `input.uv0` spans
    /// the target and `ui.size` is its size in texels. It may sample another render target, so
    /// two targets drawn in turn ping-pong (a feedback effect); draws apply in command order.
    /// Draw each tick with [`set_recording`](Self::set_recording) off: a replay draws again.
    pub fn draw_material_to_render_target(
        &mut self,
        target: TransientId,
        material: &str,
    ) -> Result<(), String> {
        self.change(AssetOp::DrawMaterial {
            target,
            material: material.to_owned(),
        })
    }

    /// Stamps `Ui`-domain material `material` into rectangle `at` of render target `target`,
    /// blended over the texels already there (alpha over) and keeping the rest, after this run
    /// (M21 21.111, ADR-0546; Unreal's `BeginDrawCanvasToRenderTarget` + `UCanvas::K2_DrawMaterial`
    /// with a translucent material): the material's `input.uv0` spans the stamp and `ui.size` is
    /// its size; a stamp past the edge is clipped. The target keeps its texels across runs, so
    /// stamps accumulate (a footprint or trail map); bind it with `set_texture_parameter`.
    /// Stamp with [`set_recording`](Self::set_recording) off when a replay stamps again.
    pub fn stamp_material_to_render_target(
        &mut self,
        target: TransientId,
        material: &str,
        at: concordia_script_protocol::asset::StampRect,
    ) -> Result<(), String> {
        self.change(AssetOp::StampMaterial {
            target,
            material: material.to_owned(),
            at,
        })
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
            .push(Command::Asset(Box::new(AssetCommand { op, record })));
    }
}

/// A texture array a module made: its transient texture and layout.
#[derive(Debug, Clone, PartialEq)]
pub struct TextureArrayRef {
    /// The packed texture.
    pub id: TransientId,
    /// How it is packed.
    pub layout: ArrayLayout,
}

impl TextureArrayRef {
    /// How many layers it has.
    pub fn layers(&self) -> u32 {
        self.layout.layers
    }

    /// The parameters binding it to array parameter `name`.
    pub fn params(&self, name: &str) -> Vec<Param> {
        self.layout.params(name, &self.id.to_string())
    }
}
