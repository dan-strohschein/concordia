//! World queries during a run (M21 21.27): traces, sweeps and overlaps against the physics world
//! as of its last step, bone transforms from the last published pose, and the pause state.
//! Unreal's `LineTraceSingleByChannel`/`MultiByChannel`, `SweepSingleByChannel`,
//! `OverlapMultiByChannel`, `GetBoneTransform` and `SetGamePaused`. M21 21.29: an imported
//! texture's texels (Unreal's `FImage` source data, Godot's `Texture2D.get_image`). M21 21.34:
//! data documents (Unreal's data assets, Godot's custom `Resource`s). M21 21.36: the asset registry
//! by folder and class, and text assets. M21 21.39: soft paths resolved to asset references and
//! imported meshes' bounds, surfaces and streams.

use concordia_core::id::EntityId;
use concordia_core::math::{Quat, Vec3};
use concordia_script_protocol::Command;
use concordia_script_protocol::asset::values::{MaterialInfo, MaterialValues};
use concordia_script_protocol::asset::{MeshArrays, TextureImage};
use concordia_script_protocol::data::DataDoc;
use concordia_script_protocol::input::CursorMode;
use concordia_script_protocol::mesh::{MeshInfo, SkinInfo};
use concordia_script_protocol::query::{
    BonePose, BoneSpace, OverlapQuery, QueryFilter, QueryShape, TraceHit, TraceQuery,
};
use concordia_script_protocol::reference::AssetRef;
use concordia_script_protocol::registry::{AssetEntry, AssetQuery};

use super::RunCtx;

impl RunCtx<'_> {
    /// The nearest hit of a line from `start` to `end`.
    pub fn line_trace(
        &self,
        start: Vec3,
        end: Vec3,
        filter: &QueryFilter,
    ) -> Result<Option<TraceHit>, String> {
        self.sweep(QueryShape::Line, start, end, Quat::IDENTITY, filter)
    }

    /// Every body's nearest hit along a line, by distance then entity.
    pub fn line_trace_multi(
        &self,
        start: Vec3,
        end: Vec3,
        filter: &QueryFilter,
    ) -> Result<Vec<TraceHit>, String> {
        self.sweep_multi(QueryShape::Line, start, end, Quat::IDENTITY, filter)
    }

    /// The nearest hit of `shape`, turned by `rotation`, swept from `start` to `end`.
    pub fn sweep(
        &self,
        shape: QueryShape,
        start: Vec3,
        end: Vec3,
        rotation: Quat,
        filter: &QueryFilter,
    ) -> Result<Option<TraceHit>, String> {
        let hits = self.trace(&query(shape, start, end, rotation, filter, false))?;
        Ok(hits.into_iter().next())
    }

    /// Every body's nearest hit of a sweep, by distance then entity.
    pub fn sweep_multi(
        &self,
        shape: QueryShape,
        start: Vec3,
        end: Vec3,
        rotation: Quat,
        filter: &QueryFilter,
    ) -> Result<Vec<TraceHit>, String> {
        self.trace(&query(shape, start, end, rotation, filter, true))
    }

    /// Any trace.
    pub fn trace(&self, query: &TraceQuery) -> Result<Vec<TraceHit>, String> {
        self.world.trace(query)
    }

    /// The entities `shape` at `at`, turned by `rotation`, overlaps, in entity order.
    pub fn overlap(
        &self,
        shape: QueryShape,
        at: Vec3,
        rotation: Quat,
        filter: &QueryFilter,
    ) -> Result<Vec<EntityId>, String> {
        self.world.overlap(&OverlapQuery {
            shape,
            at,
            rotation,
            filter: filter.clone(),
        })
    }

    /// Bone `bone` of posed entity `entity` in `space`, as of the last published pose.
    pub fn bone_transform(
        &self,
        entity: EntityId,
        bone: &str,
        space: BoneSpace,
    ) -> Result<BonePose, String> {
        self.world.bone(entity, bone, space)
    }

    /// Whether the game is paused.
    pub fn is_paused(&self) -> bool {
        self.world.paused()
    }

    /// Mip 0 of imported texture `reference` (`asset:…` or `builtin:…`), as imported. Read it
    /// once per run and keep what the run needs: every call crosses to the host.
    pub fn read_texture(&self, reference: &str) -> Result<TextureImage, String> {
        self.world.texture(reference)
    }

    /// Imported texture `reference` as a CPU [`Image`](crate::image::Image) (Godot's
    /// `Texture2D.get_image`).
    pub fn texture_image(&self, reference: &str) -> Result<crate::image::Image, String> {
        crate::image::Image::from_texture(&self.read_texture(reference)?).map_err(|e| e.to_string())
    }

    /// Data document `reference` (Unreal's data asset loaded through `UAssetManager`; Godot's
    /// `load("res://….tres")` of a custom `Resource`): its project path
    /// (`port/data/sword.data.ron`) or the path it was imported from (`res://items/sword.tres`).
    /// Read it once per run and keep what the run needs: every call crosses to the host.
    pub fn load_data(&self, reference: &str) -> Result<DataDoc, String> {
        self.world.data(reference)
    }

    /// Data document `reference`'s fields as `T` (a `Deserialize` struct naming the fields it
    /// needs; see [`DataDoc::decode`]).
    pub fn load_data_as<T: serde::de::DeserializeOwned>(
        &self,
        reference: &str,
    ) -> Result<T, String> {
        self.load_data(reference)?
            .decode()
            .map_err(|e| e.to_string())
    }

    /// The registered assets `query` lists, sorted by source (Unreal's `GetAssetsByPath` and
    /// `GetAssetsByClass`; Godot's `DirAccess` listing a `res://` folder): what each was
    /// imported from, the project file it became and its class. One source may have several
    /// entries (a `.tres` that is both a material and a data document); filter by class.
    pub fn list_assets(&self, query: &AssetQuery) -> Result<Vec<AssetEntry>, String> {
        self.world.assets(query)
    }

    /// Text asset `reference` (a game's own text file, imported as is; Godot's
    /// `FileAccess.get_file_as_string("res://…")`, Unreal's `FFileHelper::LoadFileToString`
    /// over project content): the path it was imported from or its project path. Project
    /// content only.
    pub fn load_text(&self, reference: &str) -> Result<String, String> {
        self.world.text(reference)
    }

    /// The asset reference of what `reference` names (M21 21.39; Unreal's `FSoftObjectPath`
    /// resolved to a `TSoftObjectPtr`, Godot's `load("res://…")` of a texture, mesh, material,
    /// sound or scene): the path it was imported from (`res://ui/icon.png`, optionally with a
    /// `#sub-asset` such as `#mesh/Body`) or its project path. Put the result in a component
    /// (`UiImage`, `MeshRenderer`, `AudioEmitter`, ...).
    pub fn asset_ref(&self, reference: &str) -> Result<AssetRef, String> {
        self.world.asset_ref(reference)
    }

    /// An imported mesh's bounds and surfaces with their materials (M21 21.39; Unreal's
    /// `GetBounds`, `GetNumSections`, `GetMaterial`; Godot's `get_aabb`, `get_surface_count`,
    /// `surface_get_material`): a model, one of its meshes (`#mesh/<name>`) or one surface.
    pub fn mesh_info(&self, mesh: &AssetRef) -> Result<MeshInfo, String> {
        self.world.mesh(mesh)
    }

    /// One mesh surface's vertex streams and indices (Godot's `surface_get_arrays`). Read it once
    /// per run: every call copies the whole surface across.
    pub fn mesh_arrays(&self, surface: &AssetRef) -> Result<MeshArrays, String> {
        self.world.mesh_arrays(surface)
    }

    /// Material `material`'s parameters with their current values (M21 21.49; Unreal's
    /// `GetScalarParameterValue`, `GetVectorParameterValue`, `GetTextureParameterValue`; Godot's
    /// `get_shader_parameter`, `albedo_color`, `albedo_texture`): an imported or built-in
    /// material, or an instance this module made (`transient:material/…`) as of the asset
    /// commands applied before this tick (a value set this run reads next tick). Names are the
    /// named parameters (a translated `.gdshader`'s uniforms) and `<node>.<field>`
    /// (`surface.base_color`, `surface.base_color_texture`).
    pub fn material_values(&self, material: &AssetRef) -> Result<MaterialValues, String> {
        self.world.material_values(material)
    }

    /// What material `material` instances (M21 21.61; Unreal's `UMaterialInstance::Parent` and
    /// `GetBaseMaterial`, Godot's `material is ShaderMaterial` and `shader.resource_path`): its
    /// parent (a script-made instance's, or an imported instance's shader or parent by source
    /// path) and the chain's end.
    pub fn material_info(&self, material: &AssetRef) -> Result<MaterialInfo, String> {
        self.world.material_info(material)
    }

    /// The parameters of the material `entity` draws with (its `MeshRenderer`'s, the effective
    /// instance a script gave it included); declare `looks_up::<MeshRenderer>()`.
    pub fn entity_material_values(&self, entity: EntityId) -> Result<MaterialValues, String> {
        let renderer = self
            .find_component::<crate::scene::MeshRenderer>(entity)?
            .ok_or_else(|| format!("{entity} has no MeshRenderer"))?;
        let material: AssetRef = renderer.material.parse().map_err(|e| format!("{e}"))?;
        self.material_values(&material)
    }

    /// A skin's binds, in the joint order of its mesh's `joints` stream (M21 21.50; Godot's
    /// `Skin.get_bind_count` / `get_bind_name` / `get_bind_pose`, Unreal's reference pose):
    /// `reference` is a `Skinned` entity's `skin`.
    pub fn mesh_skin(&self, reference: &AssetRef) -> Result<SkinInfo, String> {
        self.world.skin(reference)
    }

    /// Each bind's posed bone transform on `entity` in `space`, in bind order (M21 21.50;
    /// Unreal's `GetBoneTransform` per bone, Godot's `get_bone_global_pose` per bind), as of the
    /// last published pose. With the binds' `bind_pose()` this is a skinning palette.
    pub fn skin_pose(
        &self,
        entity: EntityId,
        skin: &SkinInfo,
        space: BoneSpace,
    ) -> Result<Vec<BonePose>, String> {
        skin.binds
            .iter()
            .map(|b| self.bone_transform(entity, &b.name, space))
            .collect()
    }

    /// Pauses or resumes the game at the end of the phase.
    pub fn set_paused(&mut self, paused: bool) {
        self.out.commands.push(Command::SetPaused(paused));
    }

    /// Whether entity `id` is in the play world as the phase began (M21 21.109; Godot's
    /// `is_instance_valid`, Unreal's `IsValid`): a despawn queued this phase still reads true
    /// until the phase ends, as Godot's `queue_free` does until the frame ends.
    pub fn entity_exists(&self, id: EntityId) -> Result<bool, String> {
        self.world
            .entity_exists(id)
            .ok_or_else(|| "entity queries need a backend that carries them".to_owned())
    }

    /// Sets how the OS cursor behaves over the window, at the end of the phase (M21 21.109;
    /// Godot's `Input.mouse_mode = …`, Unreal's `SetShowMouseCursor` and mouse lock).
    pub fn set_cursor_mode(&mut self, mode: CursorMode) {
        self.out.commands.push(Command::SetCursorMode(mode));
    }
}

fn query(
    shape: QueryShape,
    start: Vec3,
    end: Vec3,
    rotation: Quat,
    filter: &QueryFilter,
    multi: bool,
) -> TraceQuery {
    TraceQuery {
        shape,
        start,
        end,
        rotation,
        filter: filter.clone(),
        multi,
    }
}
