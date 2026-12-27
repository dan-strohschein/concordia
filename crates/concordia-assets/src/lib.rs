//! Concordia assets: source files plus `<file>.import.ron` sidecars (stable ids), importers that
//! produce derived data in the content-addressed DDC (`.concordia/ddc`), built-in assets, hot
//! reload, and the `asset.import` / `asset.list` Engine API methods (ADR-0044).

mod anim_graph;
mod anim_graph_edit;
pub mod anim_graph_expr;
mod anim_graph_importer;
mod anim_graph_migrate;
mod asset_registry;
mod builtin;
mod cloth;
mod cube;
mod data;
mod data_doc;
mod db;
mod embedding;
mod error;
mod files;
mod image_importer;
mod importer;
mod instanced;
mod key;
mod lazy_db;
mod lut;
mod lut_importer;
mod material;
mod material_decal;
mod material_importer;
mod material_light;
mod material_m1;
mod material_method;
mod material_parameter;
mod material_params;
mod material_slang;
mod mesh_parts;
mod meshlet_stats;
mod mips;
mod module;
mod pack_source;
mod prefab_method;
mod primitive;
mod property_track;
mod script_data;
mod script_materials;
mod script_mesh_nodes;
mod script_meshes;
mod script_prefabs;
mod script_textures;
pub mod shapes;
mod sidecar;
mod source;
mod tangent;
pub mod transient;
mod unwrap_method;
mod uv_layout;
mod uv_provenance;
mod uv_settings;
mod uv_stats;
mod weld;

pub use anim_graph::{
    ANIMGRAPH_VERSION, AdvanceMode, AnimGraph, AnimGraphDiagnostic, AnimGraphError, AnimNode,
    CurvePoint, FadeCurve, MixMode, Parameter, StateTransition, SwitchMode, TransitionInput,
    one_shot_active, read_animgraph, read_animgraph_shape, state_key, write_animgraph,
    write_animgraph_shape,
};
pub use anim_graph_edit::{AnimGraphEdit, GraphEditError, apply_graph_edits};
pub use anim_graph_importer::AnimGraphImporter;
pub use asset_registry::{
    AssetEntry, AssetQuery, AssetRegistryDoc, REGISTRY_FILE, REGISTRY_VERSION, TEXT_CLASS,
    read_registry, source_key, write_registry,
};
pub use builtin::{Builtin, BuiltinAsset, NO_MESH, is_no_mesh};
pub use cloth::{ClothBinding, ClothRenderer};
pub use concordia_reflect::TypeInfo;
pub use concordia_script_protocol::overlay::MaterialOverlay;
pub use concordia_script_protocol::reference::{AssetRef, AssetRefError};
pub use cube::{CubeError, parse_cube};
pub use data::{
    AlphaMode, CameraData, Channel, ChannelPath, ClipData, ClipEvent, DepthWrite, FaceCull,
    Interpolation, LightData, MeshData, MeshLod, MeshRenderer, Mobility, NotifyLayout,
    PREPASS_ALPHA, PieceRenderer, SkinData, Skinned, TextureData, TextureFormat, srgb_encode,
    validate_events,
};
pub use data_doc::{
    DATA_DOC_VERSION, DataDoc, DataDocError, DataObject, DataValue, read_data_doc, write_data_doc,
};
pub use db::{
    AssetDb, AssetInfo, FileChanges, ImportReport, PACKED_IMPORTER, companion_path, prefab_doc,
    prefab_doc_with,
};
pub use embedding::{
    Deformed, Embedded, Embedding, corners as triangle_corners, triangle_normal, vertex_normals,
};
pub use error::AssetError;
pub use files::{FileKind, ProjectFile, ProjectFiles, project_paths};
pub use image_importer::{
    ChannelMap, ChannelSource, ColorSpace, ImageImporter, ImageSettings, decode as decode_image,
};
pub use importer::{
    Artifact, AssetKind, DerivedCache, ImportInput, ImportOutput, Importer, NoDerivedCache, SubIds,
    decode, encode, import_jobs,
};
pub use instanced::{
    InstanceEdits, InstanceError, InstanceStamp, InstancedMesh, MAX_INSTANCES, MeshInstance,
    instance_seed, instance_trs,
};
pub use key::{PLATFORM, import_key};
pub use lazy_db::PlayAssetDb;
pub use lut::{IDENTITY_LUT_SIZE, LUT_SIZES, LutData, LutError};
pub use lut_importer::LutImporter;
pub use material::{
    BlendableLocation, FOG_TARGETS, Fuzz, Haze, Material, MaterialDomain, MaterialError,
    MaterialFormat, MaterialNode, NormalBlend, ProjectionSpace, SKY_TARGETS, SLAB_TARGETS, SURFACE,
    Slab, Subsurface, TextureFilter, TextureUv, ThinFilm, Triplanar, UI_TARGETS, UvSet,
    read_material, read_material_with_format, write_material,
};
pub use material_decal::{DECAL_ALBEDO, DECAL_TEXTURES};
pub use material_importer::MaterialImporter;
pub use material_light::{LightDiffuse, LightModel, LightSpecular, Rim};
pub use material_method::{
    MaterialEdit, MaterialEditParams, MaterialGet, MaterialGetParams, MaterialGetResult,
    MaterialListNodes, MaterialListNodesParams, MaterialListNodesResult, MaterialSet,
    MaterialSetParams, MaterialSetResult,
};
pub use material_params::{MaterialParams, MaterialParamsError, ParamValue, instance_block};
pub use material_slang::{SlangMaterial, read_slang_module};
pub use meshlet_stats::{
    AssetMeshletStats, AssetMeshletStatsParams, AssetMeshletStatsResult, MeshMeshlets,
};
pub use module::{
    AssetImport, AssetImportParams, AssetImportResult, AssetList, AssetsModule, WatchFactory,
};
pub use pack_source::{
    ASSET_INDEX_ENTRY, PackEntries, PackSource, PackedAsset, PackedAssets, artifact_entry,
    file_entry,
};
pub use prefab_method::{PrefabInstantiate, load_prefab, prefab_skins};
pub use primitive::{MAX_PRIMITIVE_VERTICES, PlaneFacing, Primitive, PrimitiveError, flip_faces};
pub use property_track::{
    EulerAxis, EulerOrder, Interp, PropertyKey, PropertyTrack, PropertyTrackError, Tangent,
    TrackKind, TrackValue,
};
pub use script_data::{MAX_TEXT_BYTES, ScriptData};
pub use script_materials::ScriptMaterials;
pub use script_prefabs::ScriptPrefabs;
pub use script_textures::ScriptTextures;
pub use sidecar::{Provenance, Sidecar};
pub use source::AssetSource;
pub use tangent::generate_tangents;
pub use transient::{
    EffectBuilder, GpuDraws, MAX_DRAW_SIZE, MaterialDraw, MaterialInstance, MaterialPainter,
    MeshRange, Painter, ScriptAssetRefusal, ScriptEffects, TextureRegion, TransientAssets,
    TransientError, TransientOp, TransientRef, TransientSession, apply_queued_script_assets,
    check_draw_size, check_drawable,
};
pub use unwrap_method::{AssetUnwrap, AssetUnwrapParams, AssetUnwrapResult};
pub use uv_layout::{
    AssetUvLayout, AssetUvLayoutParams, AssetUvLayoutResult, LAYOUT_COVERED, LAYOUT_PADDING,
    LayoutSize, UV_LAYOUT_DIR, UvChart, UvLayout, UvLayoutError,
};
pub use uv_provenance::{UvGeneration, UvProvenance};
pub use uv_settings::{Uv1Mode, UvEdit, UvResolution, UvsMode};
pub use uv_stats::{
    AssetUvStats, AssetUvStatsParams, AssetUvStatsResult, MeshUvs, UvSetStats, UvWarning,
};
pub use weld::{Welded, weld_positions};

/// Registers the asset components (`MeshRenderer`, `Skinned`, `PieceRenderer`, `ClothRenderer`,
/// `MaterialParams`, `MaterialOverlay`, `InstancedMesh`) and the `Material`, `AnimGraph` and `DataDoc` types (for `schema.get`).
pub fn register_types(
    registry: &mut concordia_reflect::TypeRegistry,
) -> Result<(), concordia_reflect::RegistryError> {
    concordia_terra::register_component::<MeshRenderer>(registry)?;
    concordia_terra::register_component::<Skinned>(registry)?;
    concordia_terra::register_component::<PieceRenderer>(registry)?;
    concordia_terra::register_component::<ClothRenderer>(registry)?;
    concordia_terra::register_component::<MaterialParams>(registry)?;
    concordia_terra::register_component::<MaterialOverlay>(registry)?;
    concordia_terra::register_component::<InstancedMesh>(registry)?;
    registry.register::<Material>()?;
    registry.register::<DataDoc>()?;
    registry.register::<AnimGraph>().map(|_| ())
}
