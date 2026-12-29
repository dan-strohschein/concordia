//! Concordia's renderer: a render graph with automatic barriers and transient aliasing, forward
//! PBR, cameras, headless capture and `capture.screenshot` (ADR-0040).

mod assets;
pub mod bloom;
mod budget;
mod cadence;
mod camera;
mod cloth;
pub mod cluster;
mod components;
mod cull;
mod cull_stats;
mod decals;
mod environment;
mod error;
pub mod exposure;
mod extract;
pub mod fog;
mod forward_pass;
mod frame;
mod frame_log;
pub mod gi;
mod gizmo;
mod gpu;
pub mod graph;
mod hzb;
pub mod ibl;
mod instance_params;
mod instanced;
pub mod inventory;
mod light_switch;
mod lighting;
#[cfg(test)]
mod lut_check;
mod material_rows;
mod mesh_lod;
mod meshlet;
mod meshlet_pass;
mod module;
mod motion;
mod orbit;
mod overlay;
pub mod pacing;
pub mod perf;
mod perf_frames;
mod pieces;
mod pipelines;
mod pointer;
mod post;
pub mod post_stats;
mod prepass;
pub mod preview;
mod programs;
mod quality;
mod readback;
mod render_targets;
mod renderer;
mod representation;
mod rig_overlay;
mod rig_views;
mod scan;
mod scene_cache;
pub mod shadow;
mod shadow_layer;
mod shadow_pass;
pub mod shadow_select;
mod shape;
mod skinning;
mod sky;
mod slang_material;
pub mod sparx;
mod sprites;
mod stats;
mod surface_state;
mod templates;
pub mod temporal;
#[cfg(test)]
mod test_gpu;
mod thread;
pub mod tonemap;
mod transient;
mod ui_pass;
mod view;
mod view_mode;
mod visibility;
pub mod vsm;
#[cfg(test)]
mod wrap_check;

pub use assets::{AssetSource, MemoryAssets, resolve};
pub use bloom::{BloomCompositePush, BloomPush};
pub use budget::{effective_closure_budget, platform_closure_budget};
pub use camera::view_matrix;
pub use cloth::{ClothDraw, ClothStats};
/// A fog volume (M21 21.17; the froxel volume on the GPU is `fog`'s own).
pub use components::FogVolume as FogVolumeComponent;
pub use components::{
    AmbientLight, AmbientSource, AutoExposure, Billboard, Bloom, Camera, Decal, DecalDistanceFade,
    DepthOfField, DirectionalLight, DofError, Environment, Exposure, ExposureMode, Facing, Fog,
    FogFalloff, FogShape, Grading, HeightFog, HorizontalAlign, Lens, LightScales, LodBias,
    Metering, MotionBlur, MotionBlurError, Msaa, NoDecals, PointLight, Projection, Sensor,
    SpotLight, TextRender, Tonemap,
};
pub use concordia_material::{ClosureBudget, ClosureReport};
pub use concordia_render_types::{DEFAULT_LOD_THRESHOLD, LodView};
pub use cull::{CullCode, CullView, Culling};
pub use cull_stats::CulledMeshlet;
pub use error::RenderError;
pub use exposure::ExposurePush;
pub use extract::{
    CameraView, DecalView, DrawItem, EntityItems, FogVolumeView, LightView, PoseView, PunctualKind,
    PunctualLight, RenderWorld, SkinView,
};
pub use frame::DrawPush;
pub use hzb::HzbPush;
pub use instanced::{
    CLUSTER_SIZE, DrawInstance, GROUP_SIZE, InstanceCluster, InstanceRows, InstancedItems,
    PlacedInstances,
};
pub use lighting::candela;
pub use meshlet::{CompactPush, CullPush, MeshletPush, TaskPush};
pub use module::{
    CaptureScreenshot, CaptureScreenshotParams, CaptureScreenshotResult, DeviceFactory,
    GAME_FRAMES_IN_FLIGHT, RenderModule, ViewportControl, ViewportNavigateParams, attach_surface,
    capture_view_png, detach_surface, display_settings, gpu_name, navigate, quality,
    set_display_refresh, set_frame_rate_limit, set_frames_in_flight, set_quality,
    set_resolution_scale, viewport_control,
};
pub use orbit::{OrbitCamera, Preset};
pub use overlay::{
    GizmoAxis, GizmoBasis, GizmoHandle, GizmoMode, GizmoOverlay, GizmoRing, Overlays, RigOverlay,
    RigPart, WORLD_BASIS, gizmo_handles, gizmo_hit, gizmo_pick, gizmo_pick_in, gizmo_rings,
    ring_hit,
};
pub use perf_frames::{
    PerfFrameResult, RenderPerfFrame, RenderPerfFrameParams, RenderPerfFrameResult,
    RenderPerfResults, RenderPerfResultsParams, RenderPerfResultsResult,
};
pub use pieces::PieceItems;
pub use pipelines::{include_dirs, shader_dir};
pub use pointer::{
    ViewportPointerRay, ViewportPointerRayParams, ViewportPointerRayResult, camera_ray,
    clip_from_world, scene_camera, world_ui_lens,
};
pub use post::dof::DofPush;
pub use post::grade::TonemapPostPush;
pub use post::motion_blur::MotionBlurPush;
pub use prepass::PrepassImage;
pub use quality::{Quality, QualityError};
pub use renderer::{
    FrameCallbacks, Image, MAX_SIZE, MotionImage, RenderRequest, RenderStats, Renderer,
};
pub use representation::Representation;
pub use scan::{ScanAddPush, ScanPush};
pub use scene_cache::{RenderScene, SceneCache, SceneDelta, SceneItems};
pub use shadow_pass::{ShadowMaterialPush, ShadowPush};
pub use slang_material::{SlangMaterialCompiler, slang_material_compiler};
pub use stats::{
    ClosureMergeStats, FrameStats, InstanceCounts, MaterialDowngrade, MergedOperator,
    MeshletCounts, RasterPath, RenderStatsGet, RenderStatsParams, RenderStatsResult, VfxFrameStats,
    VfxGpuTime,
};
pub use ui_pass::{
    UI_PUSH_SRGB, UI_QUAD_FLOATS, UI_STOP_FLOATS, UiPush, blend_mode, blend_runs, encode_ui,
};
pub use view::{Landing, Pick, View, axis_delta, landing, pick, rotate_angle, scale_factor};
pub use view_mode::ViewMode;

/// Registers the render components.
pub fn register_types(
    registry: &mut concordia_reflect::TypeRegistry,
) -> Result<(), concordia_reflect::RegistryError> {
    concordia_render_types::register_components(registry)?;
    concordia_terra::register_component::<Representation>(registry)
}
