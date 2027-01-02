//! The renderer: forward PBR into HDR, tonemapping into sRGB, readback, scheduled by the graph.

use std::collections::BTreeMap;
use std::num::{NonZeroU32, NonZeroU64};
use std::sync::Arc;

use concordia_assets::{AssetRef, Material};
use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, Vec3, Vec4};
use concordia_material::{ClosureBudget, ClosureReport};
use concordia_rhi::{
    Access, AccessFlags, Buffer, BufferDesc, BufferUsage, ColorAttachment, Command, CommandList,
    DepthResolve, Device, HeapDesc, Layout, LoadOp, MemoryLocation, Pipeline, QueueKind,
    RenderPassDesc, SampleCount, Stages, StoreOp, Submit, Surface, SurfaceTarget, Texture,
    TextureDesc, TextureUsage,
};
use concordia_shaders::ShaderCompiler;

use crate::assets::{AssetSource, MemoryAssets};
use crate::camera::{eye, view_matrix};
use crate::cluster::{ClusterBuffers, ClusterCuller, ClusterGrid, ClusterSettings};
use crate::environment::EnvironmentCache;
use crate::forward_pass::{Draw, add_forward};
use crate::frame::{DrawPush, FrameParams, IblParams, frame_block};
use crate::gpu::{GpuAssets, GpuMesh, SharedPool, Uploads};
use crate::graph::{GraphTexture, PassContext, RenderGraph, Use};
use crate::kinds::{Kinds, MeshId, PerKind};
use crate::lighting::punctual_lights;
use crate::meshlet_pass::{BucketKey, FrameTables, MeshletJob, RoutePipelines};
use crate::pipelines::{Geometry, MaskPass, OUTPUT, Pipelines};
use crate::post::grade::{TonemapFeatures, TonemapPostPush};
use crate::programs::Programs;
use crate::readback::finished_before;
use crate::shadow::{Cascade, CascadeSettings, fit_cascades};
use crate::shadow_layer::CasterKind;
use crate::shadow_pass::{
    CasterMaterial, ShadowDraw, ShadowJob, ShadowMaps, ShadowPush, add_shadow_passes, extents,
    or_unit,
};
use crate::shape::{ProgramShape, ShaderShape};
use crate::skinning::{Placement, SkinFrame};
use crate::surface_state::SurfaceState;
use crate::{CameraView, Msaa, RenderError, RenderWorld, Tonemap};

/// The largest capture side.
pub const MAX_SIZE: u32 = 8192;

/// A view's temporal history is freed after this many renderer frames without it.
const HISTORY_IDLE_FRAMES: u64 = 120;

/// The offscreen view still captures settle in (`render_settled`).
pub(crate) const CAPTURE_VIEW: u64 = u64::MAX;

/// A frame's temporal resolve: the view's textures and this frame's parameters (M4 4.6).
struct TemporalJob {
    /// The backend that runs (`own` or `metalfx`; never `off`).
    backend: crate::temporal::TemporalBackend,
    /// MetalFX's scaler, for `metalfx`.
    scaler: Option<concordia_rhi::TemporalScaler>,
    textures: crate::temporal::history::HistoryTextures,
    has_history: bool,
    /// Frames since the history started.
    phase: u64,
    internal: (NonZeroU32, NonZeroU32),
    output: (NonZeroU32, NonZeroU32),
    /// In input pixels.
    jitter: [f32; 2],
    mip_bias: f32,
    exposure: crate::temporal::FrameExposure,
    max_count: f32,
    depth_terms: [f32; 4],
}

/// What to render.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderRequest {
    /// Camera entity, or the highest-priority camera.
    pub camera: Option<EntityId>,
    /// Render from this viewpoint instead (the editor's camera); exposure, tonemap and clear
    /// color still come from the scene's camera when there is one.
    pub view: Option<crate::View>,
    /// Width in pixels (1..=8192).
    pub width: u32,
    /// Height in pixels (1..=8192).
    pub height: u32,
    /// Editor overlays to draw over the image (none for game views).
    pub overlays: Option<crate::Overlays>,
    /// The lit image or a debug view.
    pub view_mode: crate::ViewMode,
    /// Debug layers' world-space geometry, drawn over the image under the editor overlays.
    pub debug: Vec<concordia_api::DebugGeometry>,
    /// Rig views for the overlays' rig layer and control gizmo (M12 12.13a; empty otherwise).
    pub rigs: Vec<concordia_anim::RigView>,
    /// The in-game UI, drawn after tonemapping (ADR-0060).
    pub ui: concordia_api::UiDrawList,
}

/// A frame's motion vectors: per pixel, where its surface is now minus where it was last frame, in
/// UV units (the image is 1 × 1, y down), rows top to bottom (M4 4.3b2).
#[derive(Debug, Clone, PartialEq)]
pub struct MotionImage {
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
    /// Motion per pixel.
    pub uv: Vec<[f32; 2]>,
}

impl MotionImage {
    /// The motion at pixel (`x`, `y`), in pixels.
    pub fn pixels(&self, x: u32, y: u32) -> [f32; 2] {
        let [u, v] = self.uv[(y * self.width + x) as usize];
        [u * self.width as f32, v * self.height as f32]
    }
}

/// A rendered image: sRGB-encoded RGBA8, rows top to bottom.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    /// Width.
    pub width: u32,
    /// Height.
    pub height: u32,
    /// Pixels.
    pub rgba: Vec<u8>,
}

/// A transient mesh's range update waiting for the next frame's uploads.
#[derive(Debug)]
struct MeshPatch {
    reference: AssetRef,
    range: concordia_assets::MeshRange,
    aabb: ([f32; 3], [f32; 3]),
}

/// Renders `RenderWorld`s offscreen on one device; meshes and textures stay cached between frames.
pub struct Renderer {
    /// The last frame's camera post settings (`render.stats` `post`, M16 16.7a).
    post_settings: crate::post_stats::PostSettings,
    device: Arc<dyn Device>,
    pipelines: Pipelines,
    culler: ClusterCuller,
    surfaces: Vec<Surface>,
    /// Called when the frame being rendered reaches the display (set by `present_with`).
    callbacks: FrameCallbacks,
    perf_mode: bool,
    /// Perf mode times particle draw spans where the device can (a test hook turns it off).
    draw_timers: bool,
    /// Replay the particle draws in perf mode even where they're timed in place (M7 7.0b2's
    /// check; `[render] draw_replay`).
    draw_replay: bool,
    /// Last frame's transforms, for motion vectors (4.3b2).
    motion: crate::motion::MotionHistory,
    /// Frames since lighting could last have changed (gates still rejection; M10 10.5).
    stillness: crate::temporal::stillness::Stillness,
    /// Read each readback frame's motion vectors (`set_motion_readback`).
    motion_readback: bool,
    /// Draw and read each readback frame's prepass normals (`set_prepass_readback`; M9 9.0b4).
    prepass_readback: bool,
    last_prepass: Option<crate::prepass::PrepassImage>,
    /// The last one read.
    last_motion: Option<MotionImage>,
    /// Draw static meshes with meshlets through the meshlet path (ADR-0100).
    meshlets: bool,
    /// The meshlet path's GPU culling tests (M4 4.4).
    culling: crate::Culling,
    /// Pixels of error a mesh's level of detail may show at bias 1 (0: always in full; 21.89).
    lod_threshold: f32,
    /// The fewest pixels across an object is drawn at (0: every size).
    min_object_pixels: f32,
    /// A fixed sub-pixel offset and mip bias instead of the temporal sequence (M4 4.6).
    subpixel: Option<crate::temporal::SubpixelOverride>,
    /// The temporal resolve and its ratio (`[render] temporal`, `upscale`).
    temporal: crate::temporal::Temporal,
    /// The player's resolution scale (M21 21.33).
    resolution_scale: crate::temporal::ResolutionScale,
    /// Parts of the own resolve that are on (both, unless a test switches one off).
    temporal_switches: crate::temporal::TemporalSwitches,
    /// Each view's temporal state and motion history (M4 4.6 plan Q6).
    histories: Vec<crate::temporal::history::ViewHistory>,
    /// The view the frame being rendered belongs to (taken from `histories`).
    current: Option<crate::temporal::history::ViewHistory>,
    /// The offscreen view `render` draws into (`select_history`).
    offscreen: u64,
    /// The MetalFX fallback was logged.
    metalfx_noted: bool,
    /// Keep each read-back frame's per-meshlet cull records (`set_cull_readback`).
    cull_readback: bool,
    /// The last ones kept.
    last_culling: Option<Vec<crate::CulledMeshlet>>,
    /// The visibility runs of meshlet-path instances (two-pass occlusion, M4 4.4b).
    visibility: crate::visibility::Visibility<crate::visibility::VisKey>,
    mesh_ids: crate::kinds::MeshIds,
    /// The last frame's world as its camera drew it.
    represented: crate::representation::KeptWorld,
    /// The GPU buffer they live in.
    visibility_buffer: crate::visibility::VisibilityBuffer,
    /// A surface image acquired ahead of its frame (`acquire_ahead`), with its size.
    ahead: Option<(Surface, Texture, (u32, u32))>,
    environments: EnvironmentCache,
    /// The sky material's captures (M21 21.17).
    sky: crate::sky::SkyCaptures,
    shadow_maps: ShadowMaps,
    /// The cascades' transmittance layers, while a blended caster casts (M10 10.3).
    cascade_layers: crate::shadow_layer::CascadeLayers,
    clusters: ClusterSettings,
    stats: RenderStats,
    assets: GpuAssets,
    /// Garments' kernels and bindings (M8 8.10a).
    garments: crate::cloth::Garments,
    /// The in-game UI's textures (images and glyph atlas pages).
    ui_textures: crate::ui_pass::UiTextures,
    frames: u64,
    /// Signalled with a frame's number when the GPU finishes a presented frame.
    timeline: Option<concordia_rhi::Timeline>,
    in_flight: std::collections::VecDeque<InFlight>,
    frames_in_flight: usize,
    /// How long the last frame waited for the GPU to finish earlier ones.
    gpu_wait: std::time::Duration,
    /// The least time each presented frame stays on screen (`set_min_display`).
    min_display: Option<std::time::Duration>,
    /// Transient heaps of retired frames, reused by later ones.
    recycle: Recycler,
    /// What the shadow maps currently hold (see `shadow_key`).
    shadow_key: Option<u64>,
    /// The sun's shadow technique as asked for (M4 4.7; `csm` by default).
    shadow_technique: crate::vsm::ShadowTechnique,
    /// Diffuse GI (M4 4.8).
    gi: crate::gi::GiState,
    /// `[render.fog]` (M9 9.8a2).
    fog_settings: crate::fog::FogSettings,
    /// The fog's froxel volume, kept between frames.
    fog: crate::fog::FogVolume,
    /// `[render.vsm]`.
    vsm_settings: crate::vsm::VsmSettings,
    /// The pool, the page store, the depth range and the cache's key, kept between frames.
    vsm_res: crate::vsm::VsmResources,
    vsm_room: crate::vsm::PairRoom,
    /// Materials fitted to the closure budget, as programs.
    programs: Programs,
    /// GPU copies of forgotten assets; the next frame takes them and frees them when it retires,
    /// after every earlier frame that may still read them.
    retired: FrameResources,
    /// Transient meshes' range updates the next frame copies into their buffers (M21 21.8).
    patches: Vec<MeshPatch>,
    /// Transient textures' region updates the next frame copies into their textures (M21 21.8).
    texture_patches: Vec<(AssetRef, concordia_assets::TextureRegion)>,
    /// Sparx's effects: simulation, definitions, queued particle steps (M11 11.8).
    particles: crate::sparx::effects::Particles,
    /// Render-target draws waiting for a frame, and the targets uploaded (M21 21.57).
    render_targets: crate::render_targets::RenderTargets,
    /// Frames numbered below this are known finished on the GPU (the readback rings' clock).
    finished_frames: u64,
    /// The EV100 auto-exposure gave the last frame (M16 16.2).
    adapted_ev100: Option<f32>,
    /// Skinned meshes already reported as drawn at their bind pose.
    unskinnable: std::collections::BTreeSet<AssetRef>,
    /// Entities whose invalid `Representation` was logged.
    invalid_representations: std::collections::BTreeSet<EntityId>,
    /// Decals already logged as not drawn (M21 21.18).
    refused_decals: std::collections::BTreeSet<EntityId>,
    /// `MaterialParams` problems already logged (entity, material, message; M21 21.10).
    invalid_params: std::collections::BTreeSet<(EntityId, AssetRef, String)>,
    /// This frame's instance expansion (M21 21.11).
    instances: crate::instanced::Expanded,
    /// Entities warned about a `Static` mobility hint that doesn't hold (VSM, 4.7b).
    hint_warned: std::collections::BTreeSet<EntityId>,
    /// Shadow losses logged once (the CSM fallback's and the local-light limit's; M10 S2).
    shadow_notices: crate::vsm::ShadowNotices,
    /// Billboards and 3D text: the text layout and the generated assets' last use (M21 21.19).
    sprites: crate::sprites::SpriteFrames,
}

/// A presented frame the GPU may still be working on.
struct InFlight {
    /// The timeline value its commands signal.
    value: u64,
    resources: FrameResources,
    /// Per-cluster overflow counts, read when the frame retires.
    overflow: Buffer,
    clusters: u64,
    /// The meshlet path's cull codes, read when the frame retires.
    cull: Option<crate::cull_stats::CullReadback>,
    /// The virtual shadow maps' counts, read when the frame retires.
    vsm: Option<crate::vsm::VsmReadback>,
}

/// A frame's cluster overflow: read now, or once a presented frame retires.
enum Overflow {
    Read(u32),
    Pending {
        buffer: Buffer,
        clusters: u64,
        value: u64,
        cull: Option<crate::cull_stats::CullReadback>,
        vsm: Option<crate::vsm::VsmReadback>,
    },
}

/// What a presented frame reports back, and when.
#[derive(Default)]
pub struct FrameCallbacks {
    /// When the frame reached the display.
    pub presented: Option<concordia_rhi::PresentedCallback>,
    /// The frame's GPU time (ms).
    pub gpu_time: Option<concordia_rhi::GpuTimeCallback>,
}

impl std::fmt::Debug for FrameCallbacks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FrameCallbacks").finish_non_exhaustive()
    }
}

/// What a frame's draws of one kind share while they are listed.
struct KindLook {
    mesh: GpuMesh,
    shape: Option<ProgramShape>,
    /// Whether it casts shadows.
    casts: bool,
    /// Its forward pipeline, once one of them is seen.
    pipeline: Option<Pipeline>,
}

/// Where a draw item goes this frame.
struct DrawOrder {
    item: usize,
    material: u32,
    /// Its material's culling, blending and depth (M21 21.12).
    state: SurfaceState,
    /// How it casts by its alpha mode (M10 10.3); `None`: it casts no shadow (additive).
    caster: Option<CasterKind>,
    /// Inside the camera's view.
    visible: bool,
    /// Its mesh's mesh-table row, when it takes the meshlet path.
    meshlet_row: Option<u32>,
}

/// Per-frame instance, material and mesh-table bytes, and the draw order.
struct FrameBlocks {
    /// The instance rows' buffer.
    instances: Buffer,
    materials: Vec<u8>,
    /// The meshlet path's mesh table (two `uint4` per mesh; see `meshlet::mesh_row`).
    meshes: Vec<u8>,
    order: Vec<DrawOrder>,
    /// Each material's first row in `materials` (Sparx's sprites name theirs, M11 11.8).
    rows: BTreeMap<AssetRef, u32>,
}

/// Everything `execute` records for one frame.
/// What capturing an instance's cards draws (M9 9.3b): its M1 draw, the card's frame block
/// substituted.
#[derive(Clone)]
struct CaptureSource {
    push: DrawPush,
    vertices: u32,
    shape: Option<crate::shape::ProgramShape>,
    cull: concordia_rhi::CullMode,
}

struct FramePlan<'a> {
    draws: Vec<Draw>,
    /// The meshlet path's code buffer, its layout, the CPU's counts and the GPU tally's inputs:
    /// the statistics read back after the frame (M8 8.14).
    cull: Option<(
        Buffer,
        crate::cull_stats::CullLayout,
        crate::cull_stats::CpuCounts,
        Option<crate::cull_stats::TallyJob>,
    )>,
    /// This frame's HZB, when it splits for two-pass occlusion (M4 4.4b).
    hzb: Option<crate::hzb::Hzb>,
    /// The `hzb` view's full-screen draw, in that view of a split frame.
    hzb_view: Option<(Pipeline, Vec<u8>)>,
    /// The meshlet path's work, when anything takes it.
    meshlets: Option<MeshletJob>,
    samples: SampleCount,
    /// The image's size.
    size: (NonZeroU32, NonZeroU32),
    /// The scene's: the internal size with temporal on, else the image's.
    scene: (NonZeroU32, NonZeroU32),
    /// The temporal resolve's work (M4 4.6).
    temporal: Option<TemporalJob>,
    /// Depth of field's work (M16 16.4), before the temporal resolve.
    dof: Option<crate::post::dof::DofJob>,
    /// Motion blur's work (M16 16.5), after the resolve.
    motion_blur: Option<crate::post::motion_blur::MotionBlurJob>,
    cluster: ClusterJob<'a>,
    shadow: Option<ShadowJob>,
    /// The camera's depth prepass (virtual shadow maps, M4 4.7).
    prepass: Option<crate::forward_pass::Prepass>,
    /// The virtual shadow maps' page work.
    vsm: Option<crate::vsm::VsmJob>,
    /// Their casters.
    vsm_draws: Option<crate::vsm::CasterDraws>,
    /// The zeroed word their drawn cull codes are counted into (M8 8.14).
    vsm_drawn: Option<Buffer>,
    /// The GI probes' update (M4 4.8).
    gi: Option<crate::gi::GiPasses>,
    /// The fog volume's passes and the frame block's index (M9 9.8a2).
    fog: Option<(crate::fog::FogFrame, (u32, u32))>,
    /// The surface cache's card captures (M9 9.3b).
    capture: Option<crate::gi::photon::capture::CapturePass>,
    /// Skybox pipeline and push constants, drawn first in the forward pass.
    sky: Option<(Pipeline, Vec<u8>)>,
    output: Output,
    /// Upload copies (and their barrier), recorded first.
    uploads: CommandList,
    /// Editor overlay triangles (see `overlay::triangles`), drawn after tonemapping.
    overlay: Vec<f32>,
    /// Sparx's simulation and sort commands (M11 11.8), when the frame has effects.
    particles: Option<(Vec<Command>, Vec<Command>)>,
    /// The particles' draws into the lights' transmittance layers (M10 10.3b).
    particle_shadows: Option<crate::sparx::shadow::ParticleShadows>,
    /// Whether the forward pass samples the prepass's depth (soft particles, and materials'
    /// SceneDepth, M21 21.15).
    scene_depth: bool,
    /// The scene colour copy translucent materials read (M21 21.15; None: none reads it).
    scene_color: Option<Texture>,
    /// The editor grid's pipeline and push constants, drawn after the scene in the forward pass.
    grid: Option<(Pipeline, Vec<u8>)>,
    /// The tonemapper (`Linear` for debug views, which show their data as is).
    tonemap: Tonemap,
    /// Bloom's settings and what the tonemap shows of it, while it is on and the view is
    /// tonemapped (M16 16.1), or under the `bloom` view (16.7a).
    bloom: Option<(crate::Bloom, crate::bloom::BloomOutput)>,
    /// The grade while it changes the image and the view is tonemapped (M16 16.3b).
    grading: Option<crate::Grading>,
    /// The lens effects while one changes the image and the view is tonemapped (M16 16.6).
    lens: Option<crate::Lens>,
    /// The in-game UI's buffers, drawn after tonemapping and before the editor overlays.
    ui: Option<UiPrepared>,
    /// Garments' dispatches, before anything draws (M8 8.10a).
    cloth: Vec<Command>,
    /// Render-target draws, first of all (M21 21.57).
    target_draws: Vec<crate::render_targets::TargetDraw>,
    /// Post-process materials over the scene before tone mapping, in order (M21 21.61).
    post_draws: Vec<crate::render_targets::PostDraw>,
    /// Auto-exposure's metering mode and the frame's exposure, when the frame meters (M16 16.2).
    metering: Option<(crate::Metering, f32)>,
}

/// The UI's quads and stops uploaded for one frame.
#[derive(Debug, Clone)]
struct UiPrepared {
    quads: u32,
    stops: u32,
    /// Runs of quads drawn with one blend (M21 21.93).
    runs: Vec<(concordia_api::UiBlend, std::ops::Range<u32>)>,
    /// The colour space the quads blend in (M21 21.96).
    space: concordia_api::UiBlendSpace,
}

impl UiPrepared {
    /// Whether quads blend sRGB-encoded, on an encoded canvas before the output (M21 21.96).
    fn blends_encoded(&self) -> bool {
        self.space == concordia_api::UiBlendSpace::Srgb && !self.runs.is_empty()
    }
}

/// How the tonemap pass draws the UI: one draw per blend run (its pipeline, push constants
/// naming its first quad, and six vertices a quad).
struct UiDraw {
    runs: Vec<(Pipeline, Vec<u8>, u32)>,
}

/// The size and destination of one frame.
struct FrameTarget {
    size: (NonZeroU32, NonZeroU32),
    output: Output,
    overlays: Option<crate::Overlays>,
    /// The mode the scene's passes draw in (`lit` under a post view).
    view_mode: crate::ViewMode,
    /// The mode asked for (a post view's own, M16 16.7a; else `view_mode`).
    shown: crate::ViewMode,
    debug: Vec<concordia_api::DebugGeometry>,
    rigs: Vec<concordia_anim::RigView>,
    ui: concordia_api::UiDrawList,
}

/// Where a frame ends up.
#[derive(Debug, Clone, Copy)]
enum Output {
    /// An owned sRGB texture, copied back to the CPU.
    Readback,
    /// An image acquired from a window surface, presented after the frame.
    Surface {
        surface: Surface,
        texture: Texture,
        format: concordia_rhi::Format,
    },
    /// An owned texture never read back, pipelined like a window frame (perf runs; M8 8.13).
    Offscreen,
}

/// Window surfaces present sRGB BGRA (what `CAMetalLayer` offers).
const SURFACE: concordia_rhi::Format = concordia_rhi::Format::Bgra8UnormSrgb;

/// A side-effect pass `name` copying `out` (4 bytes a pixel) into a new readback buffer.
fn add_readback(
    graph: &mut RenderGraph,
    (name, out): (&'static str, GraphTexture),
    frame: &mut FrameResources,
    device: &dyn Device,
    size: (NonZeroU32, NonZeroU32),
    recycle: &Recycler,
) -> Result<Buffer, RenderError> {
    let (w, h) = (size.0.get(), size.1.get());
    let bpp = graph.texture_desc(out).format.bytes_per_pixel();
    let readback = frame.keep(
        recycle.buffer(
            device,
            &BufferDesc {
                size: NonZeroU64::new(u64::from(w) * u64::from(h) * u64::from(bpp))
                    .unwrap_or(NonZeroU64::MIN),
                usage: BufferUsage::COPY_DST,
                memory: MemoryLocation::Readback,
                label: "readback".into(),
            },
        )?,
    );
    graph.add_pass_recorded(
        name,
        |p| {
            p.uses(out, Use::CopySrc);
            p.side_effect();
        },
        Some(Box::new(move |ctx: &mut PassContext<'_>| {
            ctx.commands.push(Command::CopyTextureToBuffer {
                src: ctx.texture(out),
                mip: 0,
                dst: readback,
                offset: 0,
                bytes_per_row: w * bpp,
            });
            Ok(())
        })),
    );
    Ok(readback)
}

/// The frame's light clustering, recorded before the graph, and its decals' (M21 21.18).
struct ClusterJob<'a> {
    buffers: &'a ClusterBuffers,
    grid: &'a ClusterGrid,
    light_count: usize,
    /// The decals' clustering and how many there are (none: no decals this frame).
    decals: Option<(&'a ClusterBuffers, usize)>,
}

/// Light and overflow counts of the last frame.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RenderStats {
    /// Point and spot lights in the world.
    pub punctual_lights: usize,
    /// Lights beyond the frame budget (not drawn).
    pub dropped_lights: usize,
    /// Decals drawn this frame (M21 21.18).
    pub decals: usize,
    /// Decals beyond the frame budget (not drawn).
    pub dropped_decals: usize,
    /// Instanced meshes' instances and clusters (M21 21.11).
    pub instances: crate::InstanceCounts,
    /// Cluster assignments dropped because a cluster was full (lights missing there).
    pub cluster_overflow: u32,
    /// Meshes in view (drawn).
    pub draws: usize,
    /// Meshes outside the camera's view (not drawn by it; they may still cast shadows).
    pub culled: usize,
    /// Forward-pass draw calls (repeated mesh + material pairs are instanced into one).
    pub draw_calls: usize,
    /// Triangles the forward pass drew.
    pub triangles: u64,
    /// GPU memory the device has allocated, in bytes (if the backend can tell).
    pub memory_bytes: Option<u64>,
    /// GPU buffers, heaps and textures the frame had to create (0 once warm).
    pub allocations: usize,
    /// Bytes of asset data the frame uploaded: new meshes, textures and LUTs, and transient
    /// assets' range and region updates (M21 21.8).
    pub asset_upload_bytes: u64,
    /// The sun's shadow maps were reused: no caster, light or cascade changed since they were drawn.
    pub shadows_cached: bool,
    /// The environment is still being prefiltered (this viewport frame was drawn without it).
    pub environment_pending: bool,
    /// A capture of the sky material finished this frame and now lights it (M21 21.17).
    pub sky_captured: bool,
    /// Whether this frame's passes were timed (perf mode).
    pub pass_timing: crate::perf::PassTiming,
    /// The timed passes, in timer-scope order (scope `i` is `timed_passes[i]`).
    pub timed_passes: Vec<String>,
    /// How opaque static geometry was drawn (ADR-0100).
    pub raster_path: crate::RasterPath,
    /// What the meshlet path drew in the forward pass.
    pub meshlets: crate::MeshletCounts,
    /// What the temporal resolve did (M4 4.6).
    pub temporal: crate::temporal::TemporalStats,
    /// The sun's shadows: the technique that ran and the virtual shadow maps' pages (M4 4.7).
    pub shadows: crate::vsm::ShadowStats,
    /// Garments deformed on the GPU (M8 8.10a).
    pub cloth: crate::ClothStats,
    /// The frame graph's passes, in run order (M9 9.0b2).
    pub passes: Vec<String>,
    /// What diffuse GI ran (M9 9.0b2).
    pub gi: crate::gi::GiStats,
    /// The frame's particles: null without effects (M11 11.11b).
    pub vfx: Option<crate::stats::VfxFrameStats>,
}

impl Renderer {
    /// Compiles the shaders and creates the pipelines.
    pub fn new(
        device: Arc<dyn Device>,
        compiler: Box<dyn ShaderCompiler>,
    ) -> Result<Self, RenderError> {
        let culler = ClusterCuller::new(device.clone(), compiler.as_ref())?;
        let pipelines = Pipelines::new(device.as_ref(), compiler)?;
        let programs = Programs::new(crate::platform_closure_budget(device.caps()));
        Ok(Self {
            device,
            pipelines,
            culler,
            surfaces: Vec::new(),
            callbacks: FrameCallbacks::default(),
            post_settings: crate::post_stats::PostSettings::default(),
            perf_mode: false,
            draw_timers: true,
            draw_replay: false,
            motion: crate::motion::MotionHistory::default(),
            stillness: crate::temporal::stillness::Stillness::default(),
            motion_readback: false,
            last_motion: None,
            prepass_readback: false,
            last_prepass: None,
            meshlets: true,
            culling: crate::Culling::default(),
            lod_threshold: concordia_render_types::DEFAULT_LOD_THRESHOLD,
            min_object_pixels: 0.0,
            subpixel: None,
            temporal: Default::default(),
            resolution_scale: Default::default(),
            temporal_switches: Default::default(),
            histories: Vec::new(),
            current: None,
            offscreen: 0,
            metalfx_noted: false,
            cull_readback: false,
            last_culling: None,
            visibility: Default::default(),
            mesh_ids: Default::default(),
            represented: Default::default(),
            visibility_buffer: Default::default(),
            ahead: None,
            environments: EnvironmentCache::default(),
            sky: crate::sky::SkyCaptures::default(),
            shadow_maps: ShadowMaps::default(),
            cascade_layers: Default::default(),
            clusters: ClusterSettings::default(),
            stats: RenderStats::default(),
            assets: GpuAssets::default(),
            garments: crate::cloth::Garments::default(),
            ui_textures: crate::ui_pass::UiTextures::default(),
            frames: 0,
            timeline: None,
            in_flight: std::collections::VecDeque::new(),
            frames_in_flight: 2,
            gpu_wait: std::time::Duration::ZERO,
            min_display: None,
            recycle: Recycler::default(),
            shadow_key: None,
            shadow_technique: Default::default(),
            gi: Default::default(),
            fog_settings: Default::default(),
            fog: Default::default(),
            vsm_settings: Default::default(),
            vsm_res: Default::default(),
            vsm_room: Default::default(),
            programs,
            retired: FrameResources::default(),
            patches: Vec::new(),
            texture_patches: Vec::new(),
            particles: Default::default(),
            render_targets: Default::default(),
            finished_frames: 0,
            adapted_ev100: None,
            unskinnable: std::collections::BTreeSet::new(),
            invalid_representations: std::collections::BTreeSet::new(),
            refused_decals: std::collections::BTreeSet::new(),
            invalid_params: std::collections::BTreeSet::new(),
            instances: Default::default(),
            hint_warned: std::collections::BTreeSet::new(),
            shadow_notices: Default::default(),
            sprites: Default::default(),
        })
    }

    /// The most presented frames the GPU may be rendering at once.
    pub const MAX_FRAMES_IN_FLIGHT: usize = 3;

    /// How many presented frames may be in flight (1 = lowest latency; default 2).
    pub fn set_frames_in_flight(&mut self, frames: usize) -> Result<(), RenderError> {
        if !(1..=Self::MAX_FRAMES_IN_FLIGHT).contains(&frames) {
            return Err(RenderError::Gpu(concordia_rhi::RhiError::invalid(
                "frames in flight",
                format!("must be 1..={}, got {frames}", Self::MAX_FRAMES_IN_FLIGHT),
            )));
        }
        self.frames_in_flight = frames;
        for surface in &self.surfaces {
            self.device.set_surface_frames(*surface, frames as u32)?;
        }
        Ok(())
    }

    /// Presented frames not yet known to be finished (diagnostics).
    pub fn frames_in_flight(&self) -> usize {
        self.in_flight.len()
    }

    /// Keeps each presented frame on screen for at least `time` (`Present::min_display`).
    pub fn set_min_display(&mut self, time: Option<std::time::Duration>) {
        self.min_display = time;
    }

    /// Whether background work (environment prefiltering) will change later frames.
    pub fn has_pending_work(&self) -> bool {
        self.environments.pending()
    }

    /// GPU memory the device has allocated, if the backend reports it (diagnostics).
    pub fn allocated_bytes(&self) -> Option<u64> {
        self.device.allocated_bytes()
    }

    /// Frames rendered so far.
    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// Renders `request` and reads the image back.
    pub fn render(
        &mut self,
        world: &RenderWorld,
        assets: &mut dyn AssetSource,
        request: &RenderRequest,
    ) -> Result<Image, RenderError> {
        self.frame(world, assets, request, Output::Readback)?
            .ok_or_else(|| {
                RenderError::Gpu(concordia_rhi::RhiError::invalid(
                    "render",
                    "no image was read back",
                ))
            })
    }

    /// Renders `request` into a texture of its own and never reads it back: pipelined like a window
    /// frame (up to `frames_in_flight` unretired), for measuring (perf runs; M8 8.13). `callbacks`'
    /// `gpu_time` reports the frame's GPU and pass times when it finishes.
    pub fn render_offscreen(
        &mut self,
        world: &RenderWorld,
        assets: &mut dyn AssetSource,
        request: &RenderRequest,
        callbacks: FrameCallbacks,
    ) -> Result<(), RenderError> {
        self.callbacks = callbacks;
        self.frame(world, assets, request, Output::Offscreen)
            .map(drop)
    }

    /// How long the last frame waited for the GPU to finish earlier frames: part of its time on the
    /// CPU, but not work.
    pub fn gpu_wait(&self) -> std::time::Duration {
        self.gpu_wait
    }

    /// Frames submitted but not yet retired.
    pub fn unretired_frames(&self) -> usize {
        self.in_flight.len()
    }

    /// [`Renderer::render_with`] for a still capture: with temporal on (and the lit view), renders
    /// the pose `frames` times (default: a whole jitter cycle) from a fresh history of its own and
    /// returns the last, so the image is converged; otherwise one frame.
    pub fn render_settled(
        &mut self,
        world: &RenderWorld,
        assets: &mut dyn AssetSource,
        request: &RenderRequest,
        (frames, callbacks): (Option<u32>, FrameCallbacks),
    ) -> Result<Image, RenderError> {
        let frames = self.settle_frames(request, frames);
        if frames == 1 && !self.resolves_temporally() {
            return self.render_with(world, assets, request, callbacks);
        }
        let selected = std::mem::replace(&mut self.offscreen, CAPTURE_VIEW);
        self.forget_history(CAPTURE_VIEW);
        let settled = (1..frames)
            .try_for_each(|_| self.render(world, assets, request).map(drop))
            .and_then(|()| self.render_with(world, assets, request, callbacks));
        self.offscreen = selected;
        settled
    }

    /// [`Renderer::render_with`] continuing offscreen view `view`'s temporal history: `frames`
    /// (at least one) at the pose, returning the last; the selected view is restored after.
    pub fn render_continued(
        &mut self,
        world: &RenderWorld,
        assets: &mut dyn AssetSource,
        request: &RenderRequest,
        (view, frames, callbacks): (u64, u32, FrameCallbacks),
    ) -> Result<Image, RenderError> {
        let selected = std::mem::replace(&mut self.offscreen, view);
        let rendered = (1..frames.max(1))
            .try_for_each(|_| self.render(world, assets, request).map(drop))
            .and_then(|()| self.render_with(world, assets, request, callbacks));
        self.offscreen = selected;
        rendered
    }

    /// How many frames [`Renderer::render_settled`] renders for `request` (`frames`, or a jitter
    /// cycle, with temporal on and the lit view; else 1).
    pub fn settle_frames(&self, request: &RenderRequest, frames: Option<u32>) -> u32 {
        match self.resolves_temporally() && request.view_mode.resolves() {
            true => frames
                .unwrap_or(self.resolution_scale.phases(self.temporal.upscale))
                .max(1),
            false => 1,
        }
    }

    /// Whether lit frames run the temporal resolve: it is on, or the resolution scale needs it.
    fn resolves_temporally(&self) -> bool {
        self.temporal.is_on() || self.resolution_scale.is_scaled()
    }

    /// Forgets offscreen view `view`'s temporal history and motion (its next frame starts fresh).
    pub fn forget_history(&mut self, view: u64) {
        let key = crate::temporal::history::HistoryKey::Offscreen(view);
        self.histories
            .iter_mut()
            .filter(|h| h.key == key)
            .for_each(|h| h.forget());
    }

    /// [`Renderer::render`], reporting the frame's GPU time through `callbacks.gpu_time`.
    pub fn render_with(
        &mut self,
        world: &RenderWorld,
        assets: &mut dyn AssetSource,
        request: &RenderRequest,
        callbacks: FrameCallbacks,
    ) -> Result<Image, RenderError> {
        self.callbacks = callbacks;
        let image = self.render(world, assets, request);
        self.callbacks = FrameCallbacks::default();
        image
    }

    /// Wraps a native window layer for [`Renderer::present`]; the renderer releases it when dropped.
    ///
    /// # Safety
    /// The native object behind `target` must outlive the renderer (or [`Renderer::destroy_surface`]).
    pub unsafe fn create_surface(&mut self, target: SurfaceTarget) -> Result<Surface, RenderError> {
        // SAFETY: forwarded from the caller.
        let surface = unsafe { self.device.create_surface(target, SURFACE) }?;
        self.surfaces.push(surface);
        self.device
            .set_surface_frames(surface, self.frames_in_flight as u32)?;
        Ok(surface)
    }

    /// Releases a surface made by [`Renderer::create_surface`].
    pub fn destroy_surface(&mut self, surface: Surface) {
        let _ = self.device.wait_idle();
        self.surfaces.retain(|s| *s != surface);
        self.device.destroy_surface(surface);
    }

    /// Renders `request` into the surface's next image and presents it; `false` when the display
    /// has no free image yet (skip the frame).
    pub fn present(
        &mut self,
        world: &RenderWorld,
        assets: &mut dyn AssetSource,
        request: &RenderRequest,
        surface: Surface,
    ) -> Result<bool, RenderError> {
        self.present_with(world, assets, request, surface, FrameCallbacks::default())
    }

    /// [`Renderer::present`], reporting the frame's display and GPU times through `callbacks`.
    pub fn present_with(
        &mut self,
        world: &RenderWorld,
        assets: &mut dyn AssetSource,
        request: &RenderRequest,
        surface: Surface,
        callbacks: FrameCallbacks,
    ) -> Result<bool, RenderError> {
        self.callbacks = callbacks;
        let (width, height) = check_size(request)?;
        let held = match self.ahead.take() {
            Some((s, texture, size)) if s == surface && size == (width.get(), height.get()) => {
                Some(texture)
            }
            Some((s, _, _)) => {
                self.hand_back(s);
                None
            }
            None => None,
        };
        let texture = match held {
            Some(texture) => texture,
            None => match self.device.acquire(surface, width.get(), height.get())? {
                Some(texture) => texture,
                None => return Ok(false),
            },
        };
        match self.frame(
            world,
            assets,
            request,
            Output::Surface {
                surface,
                texture,
                format: SURFACE,
            },
        ) {
            Ok(_) => Ok(true),
            Err(e) => {
                self.hand_back(surface);
                Err(e)
            }
        }
    }

    /// Waits for and holds the surface's next image at `width`×`height`, so a following
    /// [`Renderer::present_with`] can use the newest input (late latching). `false` if the display
    /// has no image free.
    pub fn acquire_ahead(
        &mut self,
        surface: Surface,
        width: u32,
        height: u32,
    ) -> Result<bool, RenderError> {
        match &self.ahead {
            Some((s, _, size)) if *s == surface && *size == (width, height) => return Ok(true),
            Some((s, _, _)) => {
                let s = *s;
                self.ahead = None;
                self.hand_back(s);
            }
            None => {}
        }
        let texture = self.device.acquire(surface, width, height)?;
        self.ahead = texture.map(|t| (surface, t, (width, height)));
        Ok(self.ahead.is_some())
    }

    /// Returns an acquired image unused, so the surface is not left holding it.
    fn hand_back(&mut self, surface: Surface) {
        let _ = self.device.present(
            surface,
            concordia_rhi::Present::new(&CommandList::new("abandoned frame")),
        );
    }

    fn frame(
        &mut self,
        world: &RenderWorld,
        assets: &mut dyn AssetSource,
        request: &RenderRequest,
        output: Output,
    ) -> Result<Option<Image>, RenderError> {
        let (width, height) = check_size(request)?;
        let editor_view;
        let view = match &request.view {
            Some(v) => {
                editor_view = editor_camera(world, v)?;
                &editor_view
            }
            None => world.camera(request.camera)?,
        };
        view.camera
            .exposure
            .validate()
            .map_err(crate::exposure::invalid)?;
        view.camera
            .bloom
            .validate()
            .map_err(|e| RenderError::InvalidCamera(e.to_string()))?;
        view.camera
            .grading
            .validate()
            .map_err(|e| RenderError::InvalidCamera(e.to_string()))?;
        view.camera
            .lens
            .validate()
            .map_err(|e| RenderError::InvalidCamera(e.to_string()))?;
        view.camera
            .motion_blur
            .validate()
            .map_err(|e| RenderError::InvalidCamera(e.to_string()))?;
        view.camera
            .ambient_occlusion
            .validate()
            .map_err(RenderError::InvalidCamera)?;
        let aspect = width.get() as f32 / height.get() as f32;
        let grid = ClusterGrid::new(self.clusters, &view.camera.projection, aspect)?;
        let keep = match output {
            Output::Surface { .. } | Output::Offscreen => self.frames_in_flight - 1,
            Output::Readback => 0,
        };
        self.retire(keep)?;
        let retired = self.stats.meshlets;
        let allocated = self.recycle.created();
        let mut frame = FrameResources::default();
        // Representation LOD is this camera's choice for this frame only (ADR-0076, E2).
        let mut kept = std::mem::take(&mut self.represented);
        let drawn = Kinds::of(&world.draws);
        self.report_invalid_representations(world, &drawn);
        let represented = kept.draw(world, &drawn, crate::camera::eye(&view.world));
        // Billboards and 3D text face this frame's camera (M21 21.19).
        let (placed, generated) = self.sprites.place(represented, view);
        let world: &RenderWorld = &placed;
        for stale in self.sprites.stale() {
            self.forget(&stale);
        }
        let mut generated_source = concordia_render_types::generated::GeneratedSource {
            generated: &generated,
            inner: assets,
        };
        let assets: &mut dyn AssetSource = &mut generated_source;
        let target = |output| FrameTarget {
            size: (width, height),
            output,
            overlays: request.overlays.clone(),
            view_mode: request.view_mode.scene_mode(),
            shown: request.view_mode,
            debug: request.debug.clone(),
            rigs: request.rigs.clone(),
            ui: request.ui.clone(),
        };
        self.enter_view(output);
        let primer = target(Output::Readback);
        let result = match self.auto_exposure(world, assets, (view, &grid), primer, output) {
            Ok(exposed) => {
                let view = exposed.as_ref().unwrap_or(view);
                self.render_frame(world, assets, view, &grid, target(output), &mut frame)
            }
            Err(e) => Err(e),
        };
        kept.keep(placed);
        self.represented = kept;
        self.note_post_settings(&view.camera);
        self.leave_view();
        if !matches!(output, Output::Readback) {
            // A pipelined frame's culling arrives when it retires: report the latest retired one.
            let drawn = self.stats.meshlets;
            self.stats.meshlets = crate::MeshletCounts {
                indirect_draws: drawn.indirect_draws,
                mesh_draws: drawn.mesh_draws,
                ..retired
            };
        }
        self.frames += 1;
        self.stats.allocations = self.recycle.created() - allocated;
        match result {
            Ok((
                image,
                Overflow::Pending {
                    buffer,
                    clusters,
                    value,
                    cull,
                    vsm,
                },
            )) => {
                self.in_flight.push_back(InFlight {
                    value,
                    resources: frame,
                    overflow: buffer,
                    clusters,
                    cull,
                    vsm,
                });
                Ok(image)
            }
            Ok((image, Overflow::Read(_))) => {
                frame.release(self.device.as_ref(), &mut self.recycle);
                Ok(image)
            }
            Err(e) => {
                // A failed frame may have submitted nothing; wait so its resources are safe to free.
                let _ = self.device.wait_idle();
                frame.release(self.device.as_ref(), &mut self.recycle);
                Err(e)
            }
        }
    }

    /// `view` at the EV100 auto-exposure picks for this frame (priming first on a fresh view or a
    /// cut), or `None` for Manual. Only the lit view meters; other views keep the adapted EV.
    fn auto_exposure(
        &mut self,
        world: &RenderWorld,
        assets: &mut dyn AssetSource,
        (view, grid): (&CameraView, &ClusterGrid),
        primer: FrameTarget,
        output: Output,
    ) -> Result<Option<CameraView>, RenderError> {
        let Some(auto) = view.camera.exposure.auto().copied() else {
            if let Some(v) = self.current.as_mut() {
                v.metering.forget();
            }
            self.adapted_ev100 = None;
            return Ok(None);
        };
        let meters = primer.shown.resolves();
        let priming = self
            .current
            .as_ref()
            .is_some_and(|v| v.metering.needs_priming(view.entity));
        let ev = match (priming, meters) {
            (true, true) => self.prime(world, assets, (view, grid), primer, &auto)?,
            (true, false) => auto.start_ev100(),
            (false, _) => {
                let device = self.device.clone();
                let finished = self.finished_frames;
                let presented = matches!(output, Output::Surface { .. });
                match self.current.as_mut() {
                    Some(v) => {
                        let dt = v.metering.step(presented);
                        v.metering
                            .advance(device.as_ref(), &auto, dt, finished_before(finished))?
                    }
                    None => auto.start_ev100(),
                }
            }
        };
        self.adapted_ev100 = Some(ev);
        Ok(Some(exposed_at(view, ev)))
    }

    /// Renders one synchronous metering frame of `view` at the start EV (callbacks and particle
    /// steps set aside, temporal history reset after) and settles the view's EV on its metering.
    fn prime(
        &mut self,
        world: &RenderWorld,
        assets: &mut dyn AssetSource,
        (view, grid): (&CameraView, &ClusterGrid),
        primer: FrameTarget,
        auto: &crate::AutoExposure,
    ) -> Result<f32, RenderError> {
        debug_assert!(
            matches!(primer.output, Output::Readback),
            "priming waits for its frame"
        );
        let start = exposed_at(view, auto.start_ev100());
        let callbacks = std::mem::take(&mut self.callbacks);
        let steps = self.particles.take_steps();
        let target_draws = self.render_targets.take();
        let mut frame = FrameResources::default();
        let rendered = self.render_frame(world, assets, &start, grid, primer, &mut frame);
        self.frames += 1;
        if rendered.is_err() {
            let _ = self.device.wait_idle();
        }
        frame.release(self.device.as_ref(), &mut self.recycle);
        self.particles.restore_steps(steps);
        self.render_targets.restore(target_draws);
        self.callbacks = callbacks;
        rendered?;
        let device = self.device.clone();
        let finished = self.finished_frames;
        match self.current.as_mut() {
            Some(v) => {
                v.pause();
                v.metering.settle(
                    device.as_ref(),
                    auto,
                    view.entity,
                    finished_before(finished),
                )
            }
            None => Ok(auto.start_ev100()),
        }
    }

    /// The `exposure_histogram` view's overlay (M16 16.7a): the view's last metering (none under
    /// Manual) with its percentiles and target, and `camera`'s EV.
    fn histogram_overlay(&self, camera: &crate::Camera, size: (f32, f32)) -> Vec<f32> {
        let auto = camera.exposure.auto();
        let metering = self.current.as_ref().map(|v| &v.metering);
        let histogram = metering
            .and_then(|m| m.last.as_ref())
            .filter(|_| auto.is_some());
        let marks = crate::post::histogram_view::HistogramMarks::new(
            auto,
            histogram,
            metering.and_then(|m| m.target),
            camera.exposure_ev100,
        );
        crate::post::histogram_view::triangles(histogram, &marks, size)
    }

    /// Notes the post settings `camera` drew the frame with (`render.stats` `post`, M16 16.7a).
    fn note_post_settings(&mut self, camera: &crate::Camera) {
        let auto = camera.exposure.auto().is_some();
        let target = self.current.as_ref().and_then(|v| v.metering.target);
        self.post_settings = crate::post_stats::PostSettings {
            bloom: camera.bloom,
            exposure: camera.exposure,
            adapted_ev100: self.adapted_ev100,
            target_ev100: target.filter(|_| auto),
            depth_of_field: camera.depth_of_field,
        };
    }

    /// The EV100 auto-exposure gave the last frame (before compensation; `None` for Manual).
    pub fn adapted_ev100(&self) -> Option<f32> {
        self.adapted_ev100
    }

    /// Light and overflow counts of the last frame.
    pub fn stats(&self) -> RenderStats {
        self.stats.clone()
    }

    /// Queues particle steps (`VfxPlay::take_frame`) for the next frame that has effects,
    /// keeping at most the newest `max` (`[vfx] max_catch_up_ticks`).
    pub fn queue_particle_steps(
        &mut self,
        steps: &[concordia_sparx::engine::ParticleStep],
        max: usize,
    ) {
        self.particles.queue_steps(steps, max);
    }

    /// Queues render-target draws (`GpuDraws`, M21 21.57) for the next frame, after those
    /// waiting; each runs once, before anything else draws.
    pub fn queue_material_draws(&mut self, draws: Vec<concordia_assets::MaterialDraw>) {
        self.render_targets.queue(draws);
    }

    /// Render-target draws waiting for a frame.
    pub fn queued_material_draws(&self) -> usize {
        self.render_targets.queued()
    }

    /// Render target `reference`'s texels, copied back after waiting for the GPU (tests and
    /// tools; `None` when it is not uploaded as a render target).
    pub fn read_render_target(
        &mut self,
        reference: &AssetRef,
    ) -> Result<Option<concordia_assets::TextureData>, RenderError> {
        let (Some((texture, _)), Some((desc, format))) = (
            self.assets.textures.get(reference).copied(),
            self.render_targets.desc(reference).cloned(),
        ) else {
            return Ok(None);
        };
        let device = self.device.clone();
        let device = device.as_ref();
        device.wait_idle()?;
        let mut graph = RenderGraph::new();
        let imported = graph.import_texture(
            "render target",
            texture,
            desc.clone(),
            Layout::ShaderRead,
            Some(Layout::ShaderRead),
        );
        let mut frame = FrameResources::default();
        let size = (desc.width, desc.height);
        let read = self.run_readback(&mut graph, &mut frame, (imported, size));
        frame.release(device, &mut self.recycle);
        Ok(Some(concordia_assets::TextureData {
            width: desc.width.get(),
            height: desc.height.get(),
            format,
            mips: vec![read?],
        }))
    }

    /// Runs `graph` with a readback of `out` (its format's bytes a texel) added, waiting for the
    /// GPU.
    fn run_readback(
        &mut self,
        graph: &mut RenderGraph,
        frame: &mut FrameResources,
        (out, size): (GraphTexture, (NonZeroU32, NonZeroU32)),
    ) -> Result<Vec<u8>, RenderError> {
        let device = self.device.clone();
        let device = device.as_ref();
        let buffer = add_readback(graph, ("readback", out), frame, device, size, &self.recycle)?;
        let compiled =
            graph.compile(&|d: &TextureDesc| device.texture_heap_footprint(d).unwrap_or((0, 1)))?;
        let transients = frame.place(device, graph, &compiled, &mut self.recycle)?;
        let mut list = CommandList::new("readback");
        compiled.execute(graph, &transients, &mut list)?;
        device.submit(Submit {
            queue: QueueKind::Graphics,
            commands: &list,
            wait: &[],
            signal: &[],
        })?;
        device.wait_idle()?;
        let bpp = graph.texture_desc(out).format.bytes_per_pixel();
        let bytes = u64::from(size.0.get()) * u64::from(size.1.get()) * u64::from(bpp);
        Ok(device.read_buffer(buffer, 0, bytes)?)
    }

    /// Where generated material shader graphs are written (the project DDC's `material-shaders`).
    pub fn set_material_shader_dir(&mut self, dir: std::path::PathBuf) {
        self.pipelines.set_material_shader_dir(dir);
    }

    /// Where Sparx writes generated kernels (the project DDC's `sparx-kernels`).
    pub fn set_sparx_kernel_store(&mut self, store: concordia_sparx::codegen::KernelStore) {
        self.particles.set_store(store);
    }

    /// Publishes Sparx's read-back particle counts to `telemetry` (`vfx.stats`; M11 11.11b).
    pub fn set_vfx_telemetry(&mut self, telemetry: Arc<crate::sparx::SparxTelemetry>) {
        self.particles.set_telemetry(telemetry);
    }

    /// The definition each effect emitter runs now, by effect and emitter, and whether it holds
    /// a pool (tests: hot reload must not leak pools).
    #[doc(hidden)]
    pub fn sparx_definitions(&self) -> Vec<(AssetRef, String, usize, bool)> {
        let sim = self.particles.sim();
        self.particles
            .current_definitions()
            .iter()
            .map(|((effect, emitter), id)| {
                let pooled = sim
                    .and_then(|s| s.definition(*id))
                    .is_some_and(|d| d.pool().is_some());
                (effect.clone(), emitter.clone(), id.0, pooled)
            })
            .collect()
    }

    /// Every current Sparx definition's slice counters (`alive`, `dead`, `spawned`, `killed`,
    /// `dropped`, …), read back after waiting for the GPU (tests only: a host wait).
    #[doc(hidden)]
    pub fn read_sparx_counters(
        &self,
    ) -> Result<Vec<crate::sparx::telemetry::SliceCounters>, RenderError> {
        self.device.wait_idle()?;
        self.particles.read_counters(self.device.as_ref())
    }

    /// Particle steps queued for the next frame with effects (tests: priming must keep them).
    #[doc(hidden)]
    pub fn queued_particle_steps(&self) -> usize {
        self.particles.queued_steps()
    }

    /// Pools held by every Sparx definition, current or replaced (tests: none may leak).
    #[doc(hidden)]
    pub fn sparx_pools(&self) -> usize {
        self.particles.sim().map_or(0, |s| {
            s.definitions()
                .iter()
                .filter(|d| d.pool().is_some())
                .count()
        })
    }

    /// How sprites are drawn (tests only: `Direct` reads counts back, a host wait).
    #[doc(hidden)]
    pub fn set_sprite_draws(&mut self, mode: crate::sparx::SpriteDraws) {
        self.particles.set_mode(mode);
    }

    /// The camera post settings the last frame was drawn with.
    pub(crate) fn post_settings(&self) -> crate::post_stats::PostSettings {
        self.post_settings
    }

    /// The closure budget materials are fitted to.
    pub fn closure_budget(&self) -> ClosureBudget {
        self.programs.budget()
    }

    /// A pass timer for this frame when perf mode is on and the device can time passes; records
    /// which in the frame's stats.
    fn pass_timer(&mut self) -> Option<crate::perf::PassTimer> {
        use crate::perf::PassTiming;
        let can = self.device.caps().timestamp_granularity.times_passes();
        self.stats.pass_timing = match (self.perf_mode, can) {
            (false, _) => PassTiming::off,
            (true, false) => PassTiming::unsupported,
            (true, true) => PassTiming::measured,
        };
        let draws = self.draw_timers && self.device.caps().timestamp_granularity.times_draws();
        let replays = self.replays_draws();
        if let Some(vfx) = self.stats.vfx.as_mut() {
            use concordia_sparx::engine::DrawTiming;
            vfx.gpu_us.draw_timing = match (self.stats.pass_timing, replays, draws) {
                (PassTiming::off, _, _) => DrawTiming::off,
                (PassTiming::measured, true, _) => DrawTiming::replayed,
                (PassTiming::measured, false, true) => DrawTiming::measured,
                _ => DrawTiming::unsupported,
            };
        }
        (self.stats.pass_timing == PassTiming::measured)
            .then(|| crate::perf::PassTimer::new().timing_draws(draws))
    }

    /// True if this frame replays the particle draws to time them (M7 7.0b2): a timed perf
    /// frame on a device that can't time draws in place, or with the switch on.
    fn replays_draws(&self) -> bool {
        let granularity = self.device.caps().timestamp_granularity;
        self.perf_mode
            && granularity.times_passes()
            && (self.draw_replay || !granularity.times_draws())
    }

    /// Shapes 3D text (`TextRender`) with `layout` (the UI's, `concordia_ui::WorldText`); without
    /// one, text is not drawn (M21 21.19).
    pub fn set_text_layout(&mut self, layout: Arc<dyn concordia_render_types::sprite::TextLayout>) {
        self.sprites.layout = Some(layout);
    }

    /// Replays the particle draws in perf mode even on devices that time them in place, to check
    /// the replay against the in-place spans (M7 7.0b2; `[render] draw_replay`).
    pub fn set_draw_replay(&mut self, on: bool) {
        self.draw_replay = on;
    }

    /// The device this renderer draws with.
    pub fn device(&self) -> &Arc<dyn Device> {
        &self.device
    }

    /// Turns perf mode on or off: when on (and the device can), each pass is timed on its own.
    pub fn set_perf_mode(&mut self, on: bool) {
        self.perf_mode = on;
    }

    /// Test hook: perf mode without the particle draw spans (to measure what they cost).
    #[doc(hidden)]
    pub fn set_draw_timers(&mut self, on: bool) {
        self.draw_timers = on;
    }

    /// True if perf mode is on.
    pub fn perf_mode(&self) -> bool {
        self.perf_mode
    }

    /// Draws static meshes with meshlets through the meshlet path (on by default; ADR-0100).
    pub fn set_meshlets(&mut self, on: bool) {
        self.meshlets = on;
    }

    /// Draws the camera prepass's normals target in each readback frame and reads it back, for
    /// [`Renderer::read_prepass`] (off by default; M9 9.0b4).
    pub fn set_prepass_readback(&mut self, on: bool) {
        self.prepass_readback = on;
        if !on {
            self.last_prepass = None;
        }
    }

    /// The last readback frame's prepass normals and roughness (`set_prepass_readback`).
    pub fn read_prepass(&self) -> Option<&crate::prepass::PrepassImage> {
        self.last_prepass.as_ref()
    }

    /// Reads each rendered frame's motion vectors back, for [`Renderer::read_motion`] (off by
    /// default: one more copy per frame).
    pub fn set_motion_readback(&mut self, on: bool) {
        self.motion_readback = on;
        if !on {
            self.last_motion = None;
        }
    }

    /// The last rendered frame's motion vectors, when readback is on.
    pub fn read_motion(&self) -> Option<&MotionImage> {
        self.last_motion.as_ref()
    }

    /// Forgets last frame's transforms, so the next frame has no motion: call it on camera cuts
    /// and scene loads (motion vectors, 4.3b2).
    pub fn reset_motion_history(&mut self) {
        self.motion.reset();
        self.garments.forget_motion();
        self.stillness.reset();
        self.histories.iter_mut().for_each(|h| h.forget());
    }

    /// Whether the meshlet path is on.
    pub fn meshlets(&self) -> bool {
        self.meshlets
    }

    /// Chooses the meshlet path's GPU culling tests (all on by default; `Culling::OFF` for
    /// comparisons).
    pub fn set_culling(&mut self, culling: crate::Culling) {
        self.culling = culling;
    }

    /// Sets the pixels of error a mesh's level of detail may show at bias 1 (`[render]
    /// mesh_lod_threshold`, 1 by default; 0 draws every mesh in full; M21 21.89, ADR-0525).
    pub fn set_lod_threshold(&mut self, pixels: f32) -> Result<(), RenderError> {
        match pixels.is_finite() && pixels >= 0.0 {
            true => {
                self.lod_threshold = pixels;
                Ok(())
            }
            false => Err(RenderError::InvalidSettings(format!(
                "mesh_lod_threshold {pixels} must be finite and 0 or more"
            ))),
        }
    }

    /// Sets the fewest pixels across an object's bounds may cover and still be drawn (`[render]
    /// min_object_pixels`; 0, the default, draws every size; M7 7.0d). Smaller ones still cast
    /// shadows and bounce light.
    pub fn set_min_object_pixels(&mut self, pixels: f32) -> Result<(), RenderError> {
        match pixels.is_finite() && pixels >= 0.0 {
            true => {
                self.min_object_pixels = pixels;
                Ok(())
            }
            false => Err(RenderError::InvalidSettings(format!(
                "min_object_pixels {pixels} must be finite and 0 or more"
            ))),
        }
    }

    /// Chooses the temporal resolve and its ratio (off by default; M4 4.6).
    pub fn set_temporal(&mut self, temporal: crate::temporal::Temporal) {
        self.temporal = temporal;
    }

    /// Sets the player's resolution scale (M21 21.33; native by default). A scaled frame renders
    /// smaller and the temporal resolve brings it to the output, turned on (`own`) for it when
    /// `temporal` is off, as Unreal upscales a reduced screen percentage with TSR.
    pub fn set_resolution_scale(&mut self, scale: crate::temporal::ResolutionScale) {
        self.resolution_scale = scale;
    }

    /// The resolution scale, as set.
    pub fn resolution_scale(&self) -> crate::temporal::ResolutionScale {
        self.resolution_scale
    }

    /// Chooses the sun's shadow technique (`csm` by default; `vsm` falls back to `csm` on devices
    /// that can't run virtual shadow maps; M4 4.7).
    pub fn set_shadows(&mut self, technique: crate::vsm::ShadowTechnique) {
        if technique != self.shadow_technique {
            self.vsm_res.reset(crate::vsm::CacheReset::Technique);
        }
        self.shadow_technique = technique;
    }

    /// Chooses diffuse GI (`off` by default; `probes`, M4 4.8) and its probe volume; refuses
    /// settings out of range.
    pub fn set_gi(&mut self, gi: crate::gi::Gi) -> Result<(), RenderError> {
        self.gi.set(gi, self.device.caps())
    }

    /// Sets how the world's `Fog` is rendered (`[render.fog]`, M9 9.8a2); refuses settings out of
    /// range.
    pub fn set_fog(&mut self, fog: crate::fog::FogSettings) -> Result<(), RenderError> {
        fog.validate()?;
        self.fog_settings = fog;
        Ok(())
    }

    /// How the world's `Fog` is rendered.
    pub fn fog_settings(&self) -> crate::fog::FogSettings {
        self.fog_settings
    }

    /// Whether GI's probe update traces with hardware ray queries (false while off or on the
    /// software BVH; M4 4.8c).
    pub fn gi_ray_queries(&self) -> bool {
        self.gi.ray_queries()
    }

    /// Runs GI `technique` instead of the settings' (the technique seam's tests).
    #[cfg(test)]
    pub(crate) fn plug_gi_technique(&mut self, technique: Box<dyn crate::gi::Technique>) {
        self.gi.plug(technique);
    }

    /// Clears the virtual shadow maps' kept pages before the next frame (a scene opened or re-sent;
    /// camera cuts keep them, M4 4.7b).
    pub fn reset_shadow_cache(&mut self) {
        self.vsm_res.reset(crate::vsm::CacheReset::Scene);
    }

    /// Sets the virtual shadow maps' pool, levels and biases (`[render.vsm]`); refuses values out
    /// of range.
    pub fn set_vsm_settings(
        &mut self,
        settings: crate::vsm::VsmSettings,
    ) -> Result<(), RenderError> {
        settings.validate().map_err(RenderError::InvalidSettings)?;
        self.vsm_settings = settings;
        self.vsm_res.forget_depth_range();
        Ok(())
    }

    /// The shadow technique as asked for.
    pub fn shadows(&self) -> crate::vsm::ShadowTechnique {
        self.shadow_technique
    }

    /// The temporal settings, as set.
    pub fn temporal(&self) -> crate::temporal::Temporal {
        self.temporal
    }

    /// Switches parts of the own resolve off (tests; both on by default).
    pub fn set_temporal_switches(&mut self, switches: crate::temporal::TemporalSwitches) {
        self.temporal_switches = switches;
    }

    /// Chooses the view `render` draws into: each keeps its own temporal history and motion
    /// (presents use their surface's; 0 by default).
    pub fn select_history(&mut self, view: u64) {
        self.offscreen = view;
    }

    /// Fixes the camera's sub-pixel offset and texture mip bias for the next frames, instead of the
    /// temporal sequence (`None`: the sequence; M4 4.6).
    pub fn set_subpixel_override(&mut self, subpixel: Option<crate::temporal::SubpixelOverride>) {
        self.subpixel = subpixel;
    }

    /// The sub-pixel override, as set.
    pub fn subpixel_override(&self) -> Option<crate::temporal::SubpixelOverride> {
        self.subpixel
    }

    /// The meshlet path's GPU culling tests.
    pub fn culling(&self) -> crate::Culling {
        self.culling
    }

    /// Keeps what GPU culling decided for every candidate meshlet of each frame read back
    /// (tests and agents checking culling); off by default.
    pub fn set_cull_readback(&mut self, on: bool) {
        self.cull_readback = on;
        if !on {
            self.last_culling = None;
        }
    }

    /// The per-meshlet cull records of the last frame read back with `set_cull_readback` on, in
    /// entry-slot order (camera buckets, then each cascade's).
    pub fn read_culling(&self) -> Option<&[crate::CulledMeshlet]> {
        self.last_culling.as_deref()
    }

    /// Reads a finished frame's shadow counts into the stats; makes room for the page draws it
    /// dropped, redrawing the pages, and logs lost shadows once.
    fn read_shadows(&mut self, readback: &crate::vsm::VsmReadback) -> Result<(), RenderError> {
        let s = &mut self.stats.shadows;
        let shortest = readback.read(self.device.as_ref(), s)?;
        self.shadow_notices
            .starved(s.pages_starved, s.pages_requested, s.pool_pages);
        if self.vsm_room.grow(readback.room, shortest) {
            self.vsm_res.reset(crate::vsm::CacheReset::Overflow);
        } else if readback.room == self.vsm_room {
            self.shadow_notices.undrawn(s.page_draws_dropped);
        }
        Ok(())
    }

    /// Reads a frame's cull codes back into the stats (and the records, if kept).
    fn read_cull(&mut self, cull: &crate::cull_stats::CullReadback) -> Result<(), RenderError> {
        let words = |buffer: Buffer, count: u32| -> Result<Vec<u32>, RenderError> {
            Ok(self
                .device
                .read_buffer(buffer, 0, u64::from(count) * 4)?
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| u32::from_le_bytes(*c))
                .collect())
        };
        let tally = match cull.counts {
            Some(b) => crate::cull_stats::from_words(&words(b, crate::cull_stats::TALLY_WORDS)?),
            None => crate::cull_stats::CullTally::default(),
        };
        let records = match (self.cull_readback, cull.codes) {
            (true, Some(b)) => Some(crate::cull_stats::records(
                &words(b, cull.layout.entries)?,
                &cull.layout,
            )),
            (true, None) => Some(crate::cull_stats::records(&[], &cull.layout)),
            (false, _) => None,
        };
        self.apply_cull(cull.cpu, &tally);
        if records.is_some() {
            self.last_culling = records;
        }
        Ok(())
    }

    /// The frame's draw, cull and triangle totals and meshlet counts from both paths' counts.
    fn apply_cull(
        &mut self,
        cpu: crate::cull_stats::CpuCounts,
        gpu: &crate::cull_stats::CullTally,
    ) {
        self.stats.draws = (cpu.draws + gpu.instances) as usize;
        // Instances of clusters no view needed are culled too (M21 21.11).
        let skipped = self.instances.instances - self.instances.drawn;
        self.stats.culled = (cpu.culled + gpu.instances_culled + skipped) as usize;
        self.stats.triangles = cpu.triangles + gpu.triangles;
        let m = &mut self.stats.meshlets;
        m.instances = gpu.instances;
        m.meshlets = gpu.drawn;
        m.triangles = gpu.triangles;
        m.candidates = gpu.candidates;
        m.after_instance_frustum = gpu.after_instance_frustum;
        m.after_frustum = gpu.after_frustum;
        m.after_cone = gpu.after_cone;
        m.after_occlusion = gpu.after_occlusion;
        m.drawn_early = gpu.drawn - gpu.drawn_late;
        m.drawn_late = gpu.drawn_late;
        m.shadow_meshlets = gpu.shadow_drawn;
    }

    /// Sets the project's closure budget (None: the platform's); it can only lower the platform's.
    /// Returns the budget now in effect.
    pub fn set_closure_budget(&mut self, project: Option<ClosureBudget>) -> ClosureBudget {
        self.programs.set_project_budget(project)
    }

    /// Drops the GPU copy of a mesh, texture, LUT or environment map, so the next frame uploads it again.
    pub fn forget(&mut self, reference: &AssetRef) {
        if let Some(mesh) = self.assets.meshes.remove(reference) {
            self.retired.buffers.extend(mesh.buffers());
            self.gi.forget_mesh(reference);
        }
        self.mesh_ids.forget(reference);
        self.assets.joint_bounds.remove(reference);
        if let Some((texture, _)) = self.assets.textures.remove(reference) {
            self.retired.textures.push(texture);
        }
        self.render_targets.forget(reference);
        if let Some(lut) = self.assets.luts.remove(reference) {
            self.retired.textures.push(lut.texture);
        }
        self.retired
            .textures
            .extend(self.environments.forget(reference));
    }

    /// Queues a transient mesh's range update (`mesh` is its whole new data): the next frame
    /// copies only the range into the GPU copy it holds; without one, the next frame uploads
    /// `mesh` whole as usual.
    pub fn patch_mesh(
        &mut self,
        reference: &AssetRef,
        range: concordia_assets::MeshRange,
        mesh: &concordia_assets::MeshData,
    ) -> Result<(), RenderError> {
        if !self.assets.meshes.contains_key(reference) {
            return Ok(());
        }
        self.gi.add_mesh(reference, mesh)?;
        self.patches.push(MeshPatch {
            reference: reference.clone(),
            range,
            aabb: mesh.aabb,
        });
        Ok(())
    }

    /// Queues a transient texture's region update (its store copy already written): the next
    /// frame copies only the region into the GPU copy it holds. An environment map is dropped
    /// instead (it is prefiltered whole); without a copy the next frame uploads it whole.
    pub fn patch_texture(&mut self, reference: &AssetRef, region: concordia_assets::TextureRegion) {
        if self.environments.holds(reference) {
            self.forget(reference);
        } else if self.assets.textures.contains_key(reference) {
            self.texture_patches.push((reference.clone(), region));
        }
    }

    /// Records the queued range and region updates into this frame's uploads.
    fn write_patches(&mut self, up: &mut Uploads) -> Result<(), RenderError> {
        let device = self.device.clone();
        for patch in std::mem::take(&mut self.patches) {
            if let Some(mesh) = self.assets.meshes.get_mut(&patch.reference) {
                mesh.write_range(device.as_ref(), up, &patch.range, patch.aabb)?;
            }
        }
        for (reference, region) in std::mem::take(&mut self.texture_patches) {
            if let Some((texture, _)) = self.assets.textures.get(&reference) {
                up.write_region(device.as_ref(), *texture, &region)?;
            }
        }
        Ok(())
    }

    /// How many forward shaders specialized to a layered program shape have been compiled.
    pub fn material_variants(&self) -> usize {
        self.pipelines.material_variants()
    }

    /// How many forward pipelines exist: one per material surface state (cull, blend, depth),
    /// program shape, sample count and vertex source drawn so far.
    pub fn forward_pipelines(&self) -> usize {
        self.pipelines.forward_pipelines()
    }

    /// The last frame's particle materials fitted to the particles' closure budget of 1 (M11
    /// 11.8.3), with what was merged.
    pub fn particle_material_reports(&self) -> Vec<(AssetRef, ClosureReport)> {
        self.particles.downgrades()
    }

    /// The last frame's materials that were simplified to fit the closure budget.
    pub fn closure_reports(&self) -> &[(AssetRef, ClosureReport)] {
        self.programs.reports()
    }

    fn render_frame(
        &mut self,
        world: &RenderWorld,
        assets: &mut dyn AssetSource,
        view: &CameraView,
        grid: &ClusterGrid,
        target: FrameTarget,
        frame: &mut FrameResources,
    ) -> Result<(Option<Image>, Overflow), RenderError> {
        let FrameTarget {
            size: (width, height),
            output,
            overlays,
            view_mode,
            shown,
            debug,
            rigs,
            ui,
        } = target;
        let unclear;
        let view = match view_mode.shows_clear() {
            true => view,
            false => {
                unclear = CameraView {
                    camera: crate::Camera {
                        clear: [0.0, 0.0, 0.0, 1.0],
                        ..view.camera.clone()
                    },
                    ..view.clone()
                };
                &unclear
            }
        };
        let aspect = width.get() as f32 / height.get() as f32;
        let view_m = view_matrix(&view.world);
        let projection = view.camera.projection.matrix(aspect)?;
        let view_proj = projection * view_m;
        // With temporal on, the scene renders at the internal size with one sample (M4 4.6);
        // `width` and `height` are the scene's from here, `output_size` the image's.
        let output_size = (width, height);
        let temporal = self.temporal_frame(
            shown.resolves(),
            output_size,
            view.camera.exposure(),
            &view.camera.projection.matrix(aspect)?,
        )?;
        let (width, height) = temporal.as_ref().map_or(output_size, |t| t.internal);
        let motion_blur = self.motion_blur_job(&view.camera, shown, output_size, aspect)?;
        let samples = match (&temporal, view.camera.msaa) {
            (Some(_), _) | (None, Msaa::Off) => SampleCount::X1,
            (None, Msaa::X4) => SampleCount::X4,
        };
        let dof = self.dof_job(&view.camera, shown, (width, height), aspect)?;
        frame.adopt(std::mem::take(&mut self.retired));
        let mut up = Uploads::pooled(self.recycle.pool.clone());
        let target_draws = self.render_targets.take();
        let mut kinds = std::sync::Arc::new(Kinds::of(&world.draws));
        let mut resolved = crate::assets::resolve_kinds(world, &kinds, assets, &|r| self.holds(r))?;
        crate::assets::add_draws(&mut resolved, &target_draws, assets, &|r| self.holds(r))?;
        crate::assets::add_ui_materials(&mut resolved, &ui, assets, &|r| self.holds(r));
        let mut materials = self.load_assets(&resolved, &mut up)?;
        self.write_patches(&mut up)?;
        self.stats.asset_upload_bytes = up.staged_bytes();
        if view_mode.draws_particles() {
            self.particles
                .fit_materials(&mut materials, &world.effects, resolved.effects())?;
        }
        self.programs.fit(&materials)?;
        let expanded;
        let world = match world.instanced.is_empty() {
            true => {
                self.instances = crate::instanced::Expanded::default();
                world
            }
            false => {
                expanded = self.expand_instances(world, view_proj);
                kinds = std::sync::Arc::new(Kinds::of(&expanded.draws));
                &expanded
            }
        };
        if kinds.iter().any(|k| k.params.is_some()) {
            crate::instance_params::report_problems(
                &self.programs,
                world.draws.iter(),
                &mut self.invalid_params,
            );
        }
        let device_arc = self.device.clone();
        let garments = self.garments.prepare(
            (device_arc.as_ref(), self.pipelines.compiler()),
            &mut up,
            world,
            &self.assets.meshes,
        )?;
        garments.kept.iter().for_each(|b| {
            frame.keep(*b);
        });
        self.stats.cloth = garments.stats;
        let mesh_ids = kinds.each(|k| self.mesh_ids.of(&k.mesh));
        let mut skinning = SkinFrame::new(
            world,
            &kinds.each(|k| &self.assets.meshes[&k.mesh]),
            &self.assets.joint_bounds,
            &self.motion,
        );
        crate::cloth::place(&mut skinning.placements, &garments.deformed);
        crate::skinning::pad_displaced(
            &mut skinning.placements,
            world,
            &kinds.each(|k| self.programs.displacement(&k.material).is_some()),
            &|r, scale, radius| self.programs.offset_reach(r, scale, radius),
        );
        self.report_unskinnable(&skinning.refused);
        let device = self.device.clone();
        let device = device.as_ref();
        let tables = self.environments.tables(device, &mut up)?;
        let exposure = view.camera.exposure();
        let (dir, radiance) = match world.lights.first() {
            Some(l) => (
                l.direction,
                Vec3::from_array(l.light.color) * l.light.illuminance_lux * exposure,
            ),
            None => (Vec3::NEG_Y, Vec3::ZERO),
        };
        let mut lights = punctual_lights(
            world,
            &view_m,
            exposure,
            grid.settings().max_lights as usize,
        );
        if lights.dropped > 0 {
            tracing::warn!(target: "concordia::render", dropped = lights.dropped, "more punctual lights than the frame budget");
        }
        let cluster = self.culler.prepare(&mut up, grid, &lights.bounds)?;
        cluster.buffers().iter().for_each(|b| {
            frame.keep(*b);
        });
        let index = |b: Buffer| device.buffer_index(b).map(|i| i.0);
        let vsm_on = self.vsm_runs(world);
        self.note_shadows(world, vsm_on);
        // The camera prepass runs for virtual shadow maps or what GI reads, with the normals target
        // when GI, the `prepass_normals` view or a readback asks (M9 9.0b4).
        let needs = self.gi.needs();
        // Soft-faded sprites read the opaque scene's depth from the prepass (M11 11.8); its
        // depth-only draws need VSM's depth views, so without VSM it draws the normals target.
        let effect_set = crate::sparx::effects::EffectSet {
            shared: &device_arc,
            device: device_arc.as_ref(),
            compiler: self.pipelines.compiler(),
            effects: &world.effects,
            decoded: resolved.effects(),
            modules: resolved.vfx_modules(),
        };
        let particles_on = view_mode.draws_particles() && !world.effects.is_empty();
        let vfx_interfaces = match particles_on {
            true => self.particles.interfaces(&effect_set)?,
            false => Default::default(),
        };
        let soft_particles = particles_on
            && (crate::sparx::effects::Particles::wants_scene_depth(
                &world.effects,
                resolved.effects(),
            ) || vfx_interfaces.contains("scene_depth"));
        // What visible translucent materials read of the scene (M21 21.15): their depth is the
        // prepass's, as soft particles read it; their colour a copy made only for them.
        let scene_reads = self.visible_scene_reads(&kinds, &skinning.placements, view_proj);
        // Screen-space AO (M21 21.99) reads the prepass's depth in the lit views.
        let ssao = view.camera.ambient_occlusion;
        let ssao_on = ssao.is_on() && shows_picture(view_mode);
        let depth_read = soft_particles || scene_reads.depth || ssao_on;
        let normals_on = needs.normals
            || view_mode == crate::ViewMode::prepass_normals
            || self.prepass_readback
            || (depth_read && !vsm_on);
        let prepass_on = vsm_on || needs.prepass() || normals_on || depth_read;
        let scene_color = match scene_reads.color {
            true => Some(frame.texture(device.create_texture(&desc(
                (width, height),
                crate::pipelines::HDR,
                SampleCount::X1,
                crate::forward_pass::SCENE_COLOR_USAGE,
                "scene_color",
            ))?)),
            false => None,
        };
        let scene_depth = match depth_read {
            true => Some(frame.texture(device.create_texture(&desc(
                (width, height),
                crate::pipelines::DEPTH,
                SampleCount::X1,
                TextureUsage::RENDER_TARGET
                    | TextureUsage::SAMPLED
                    | TextureUsage::BINDLESS
                    | TextureUsage::COPY_SRC,
                "prepass_depth",
            ))?)),
            false => None,
        };
        let normals_target = match normals_on {
            true => Some(frame.texture(device.create_texture(&desc(
                (width, height),
                crate::pipelines::PREPASS_NORMALS,
                SampleCount::X1,
                crate::forward_pass::NORMALS_USAGE,
                "prepass_normals",
            ))?)),
            false => None,
        };
        // The lobes target beside it, when the technique reads per-closure lobes (M9 9.7c).
        let lobes_target = match normals_on && needs.lobes {
            true => Some(frame.texture(device.create_texture(&desc(
                (width, height),
                crate::pipelines::PREPASS_LOBES,
                SampleCount::X1,
                crate::forward_pass::NORMALS_USAGE,
                "prepass_lobes",
            ))?)),
            false => None,
        };
        let vsm_set = match vsm_on {
            true => self.pipelines.vsm(device)?,
            false => None,
        };
        let vsm_casters = vsm_set.map(|v| v.casters);
        // Casting particles' emitter bounds (M10 10.3b): they join the blended casters' spheres
        // and the shadow casters' bounds.
        let particle_bounds = match particles_on {
            true => crate::sparx::shadow::caster_bounds(&world.effects, resolved.effects()),
            false => Vec::new(),
        };
        let particle_spheres: Vec<_> = particle_bounds.iter().map(|b| b.sphere()).collect();
        // Blended casters' spheres: the lights reaching one get a transmittance layer (M10 10.3).
        let mut blended =
            crate::shadow_layer::blended_spheres(&kinds, &materials, &skinning.placements);
        blended.extend_from_slice(&particle_spheres);
        let shadows = match vsm_on {
            true => None,
            false => self.prepare_shadows(
                world,
                (&skinning.placements, &particle_bounds),
                view,
                aspect,
                dir,
            )?,
        };
        (
            self.stats.shadows.cascades,
            self.stats.shadows.cascade_resolution,
        ) = cascade_counts(shadows.as_ref().map(|(c, s, _)| (c.len(), s)));
        let cascade_layers = match (&shadows, blended.is_empty()) {
            (Some((cascades, settings, _)), false) => self
                .cascade_layers
                .ensure(device, settings.resolution, cascades.len())?
                .to_vec(),
            _ => {
                self.cascade_layers.destroy(device);
                Vec::new()
            }
        };
        // Captures wait for a new environment's prefiltering; viewport frames draw without it.
        let wait = matches!(output, Output::Readback);
        self.stats.sky_captured = false;
        let lighting = self.environment_lighting(
            world,
            (device, &mut up, &mut resolved),
            (&materials, eye(&view.world)),
            wait,
        )?;
        let sky_drawn = self.sky_material_drawn(world, &materials);
        self.stats.environment_pending = world.environment.is_some() && lighting.is_none();
        // A solid background is drawn by the plain sky pass, over any sky material (M21 21.44).
        let environment = match (lighting, &world.environment) {
            (Some(l), Some(env)) => {
                let plain = sky_drawn.is_none() || env.background.is_some();
                Some((ambient_sh(env, &l), l.levels, env.skybox && plain))
            }
            _ => None,
        };
        let lod_view = concordia_render_types::LodView::new(
            eye(&view.world),
            &view.camera.projection,
            height.get(),
            self.lod_threshold,
        );
        let size_cut = lod_view.size_cut(self.min_object_pixels);
        // The ambient SH9 is already in nits (its intensity applied).
        let sky_sh = environment.as_ref().map(|(sh, _, _)| (*sh, 1.0));
        let (jitter, mip_bias) = match (&temporal, self.subpixel) {
            (Some(t), _) => (t.jitter, t.mip_bias),
            (None, Some(s)) => (s.offset, s.mip_bias),
            (None, None) => ([0.0; 2], 0.0),
        };
        let moved = crate::temporal::ndc_offset(jitter, (width.get(), height.get()));
        // Photon reads the prepass, drawn with the shifted camera.
        let drawn = crate::temporal::rasterized(view_proj, moved);
        let screen = match normals_target {
            Some(t) => Some(crate::gi::photon::gather::GiScreen {
                normals: device.texture_index(t)?.0,
                size: (width.get(), height.get()),
                view_proj: drawn,
                inv_view_proj: drawn.inverse(),
                eye: eye(&view.world),
                lobes: lobes_target
                    .map(|l| device.texture_index(l).map(|i| i.0))
                    .transpose()?,
            }),
            None => None,
        };
        let compiler = self.pipelines.shared_compiler();
        let gi_frame = crate::gi::GiFrame {
            device,
            compiler: compiler.as_ref(),
            world,
            kinds: &kinds,
            camera: &view.world,
            sky: sky_sh,
            screen,
            view_mode,
        };
        // GI reads nothing the shadows' plan or the instances make, so a crowd's are made beside it.
        let mut gi_state = std::mem::take(&mut self.gi);
        let shadows_and_instances = || {
            let vsm = match vsm_on {
                true => match vsm_set {
                    Some(set) => Some(self.prepare_vsm(
                        (world, &kinds, &mesh_ids),
                        (&skinning.placements, &particle_bounds),
                        (view, dir, view_proj, height, set.page),
                        blended,
                        (&mut up, frame),
                    )?),
                    None => None,
                },
                false => None,
            };
            // Each draw's shadow class (4.7b): drawn into dynamic pages.
            let dynamic_items: Vec<bool> = match &vsm {
                Some(job) => {
                    self.note_casters((world, &kinds), job);
                    let mut dynamic = vec![false; world.draws.len()];
                    job.dynamic.iter().for_each(|i| dynamic[*i as usize] = true);
                    dynamic
                }
                None => vec![false; world.draws.len()],
            };
            let mut visibility = std::mem::take(&mut self.visibility);
            let blocks = self.instance_data(
                (device, &mut up),
                (world, &kinds, &mesh_ids),
                &skinning.placements,
                (&materials, &view_m),
                (
                    &crate::cull::Frustum::new(view_proj),
                    &size_cut,
                    &dynamic_items,
                ),
                &mut visibility,
            );
            self.visibility = visibility;
            Ok::<_, RenderError>((vsm, dynamic_items, blocks?))
        };
        let (made, gi) =
            concordia_core::wide::both(world.draws.len(), shadows_and_instances, || {
                gi_state.prepare(&gi_frame)
            });
        self.gi = gi_state;
        let ((vsm, dynamic_items, blocks), gi) = (made?, gi?);
        self.stats.shadows.transmittance_layers = match &vsm {
            Some(job) => job.layers.count(),
            None => u64::from(!cascade_layers.is_empty()),
        };
        // Particles cast while some light keeps a layer (the planning gave their lights one).
        let particles_cast = !particle_bounds.is_empty()
            && match &vsm {
                Some(job) => job.layer.is_some(),
                None => !cascade_layers.is_empty(),
            };
        // Shadowed local lights' rows carry their slot (4.7c).
        if let Some(job) = &vsm {
            let slot_of = |e: EntityId| job.local_lights.iter().position(|l| *l == Some(e));
            crate::lighting::mark_shadow_slots(
                &mut lights.rows,
                world,
                grid.settings().max_lights as usize,
                slot_of,
            );
        }
        let light_buf = frame.keep(up.buffer(device, &lights.rows, "lights")?);
        let vsm_rows = match &vsm {
            Some(j) => Some([
                j.views,
                j.params,
                index(j.work.table)?,
                j.clipmap.levels.len() as u32,
            ]),
            None => None,
        };
        let palette_buf = frame.keep(up.buffer(device, &skinning.palette, "joint palettes")?);
        let shadow_params = shadows.as_ref().map(|(cascades, settings, maps)| {
            let mut indices = [0u32; 4];
            maps.iter()
                .take(4)
                .enumerate()
                .for_each(|(i, (_, m))| indices[i] = *m);
            (cascades.as_slice(), settings, indices)
        });
        let FrameBlocks {
            instances,
            materials: material_bytes,
            meshes: mesh_table,
            order,
            rows: material_rows,
        } = blocks;
        self.stats.instances = crate::InstanceCounts {
            instances: self.instances.instances,
            clusters: self.instances.clusters,
            clusters_culled: self.instances.clusters_culled,
            expanded: self.instances.drawn,
        };
        let decals = crate::decals::pack(
            world,
            &crate::decals::DecalInputs {
                materials: &materials,
                rows: &material_rows,
                view: &view_m,
                eye: eye(&view.world),
                max: crate::decals::MAX_DECALS,
            },
            &mut self.refused_decals,
        );
        let decal_cluster = match decals.is_empty() {
            true => None,
            false => {
                let rows = frame.keep(up.buffer(device, &decals.rows, "decals")?);
                let c = self.culler.prepare(&mut up, grid, &decals.bounds)?;
                c.buffers().iter().for_each(|b| {
                    frame.keep(*b);
                });
                Some((index(rows)?, c))
            }
        };
        let visibility_buf = self.visibility_buffer.ensure(
            device,
            &mut up,
            self.visibility.words(),
            &mut |old| {
                frame.keep(old);
            },
        )?;
        // The frame splits for two-pass occlusion when something takes the meshlet path (M4 4.4b).
        let mut kept = Vec::new();
        let proj = view.camera.projection.matrix(aspect)?;
        let on_path = order.iter().any(|d| d.meshlet_row.is_some());
        let hzb = match self.splits(samples, on_path, proj) {
            true => Some(crate::hzb::Hzb::prepare(
                device,
                &up,
                crate::hzb::HzbLayout::new(width, height),
                &mut kept,
            )?),
            false => None,
        };
        let gi_params = gi.as_ref().and_then(|p| p.params);
        let gi_screen = gi.as_ref().and_then(|p| p.screen_gi);
        let gi_reflection = gi.as_ref().map_or([None; 3], |p| p.screen_reflection);
        let gi_view = gi.as_ref().and_then(|p| p.view);
        let cache_table = gi.as_ref().and_then(|p| p.radiance);
        let mut gi_update = gi.map(|p| p.passes);
        // Lit particles read the lighting volume as blended surfaces do (M11 11.8.2).
        let translucent = order.iter().any(|d| d.state.blended())
            || (particles_on
                && crate::sparx::effects::Particles::wants_volume_light(
                    &world.effects,
                    resolved.effects(),
                ));
        let media = self.fog_media(
            world,
            device,
            (&materials, &material_rows),
            (&mut up, frame),
        )?;
        let fog = self.prepare_fog(
            world,
            (device, &view_m),
            (view, aspect),
            (cache_table, translucent, media),
            &mut up,
        )?;
        if let Some(f) = &fog {
            frame.keep(f.buffer);
        }
        let frame_params = FrameParams {
            view_proj,
            view: view_m,
            projection,
            eye: eye(&view.world),
            sun_dir: dir,
            sun_radiance: radiance,
            sun_scales: world
                .lights
                .first()
                .map_or_else(Default::default, |l| l.light.scales),
            grid,
            size: (width.get(), height.get()),
            light_count: lights.bounds.len() as u32,
            buffers: [
                index(light_buf)?,
                cluster.counts_index,
                cluster.indices_index,
                index(palette_buf)?,
            ],
            shadow: shadow_params,
            ibl: environment.as_ref().zip(world.environment.as_ref()).map(
                |((sh, levels, skybox), env)| IblParams {
                    sh: sh.map(|c| c.map(|v| v * exposure)),
                    scale: env.intensity * exposure,
                    skybox: *skybox,
                    levels: *levels,
                    specular: env
                        .ambient
                        .specular_scale(env.intensity)
                        .map(|v| v * exposure),
                    background: env
                        .background
                        .map(|c| c.map(|v| v * env.intensity * exposure)),
                },
            ),
            lut: tables,
            view_mode: view_mode.shader_index(),
            exposure,
            clear: Vec4::from_array(view.camera.clear).truncate().to_array(),
            prev_view_proj: self.motion.previous_view_proj(&view_proj),
            jitter: moved,
            mip_bias,
            time: world.time,
            prev_time: self.motion.previous_time(world.time),
            hzb: match &hzb {
                Some(h) => Some((index(h.buffer)?, h.layout.levels[0][0])),
                None => None,
            },
            vsm: vsm_rows,
            gi: gi_params,
            prepass_normals: normals_target
                .map(|t| device.texture_index(t).map(|i| i.0))
                .transpose()?,
            gi_screen,
            gi_reflection,
            gi_view,
            fog: fog.as_ref().filter(|f| f.fogged()).map(|f| f.params),
            volume_light: fog.as_ref().filter(|f| f.lit()).map(|f| f.params),
            layers: layer_rows(vsm.as_ref(), &cascade_layers),
            scene: crate::frame::SceneTextures {
                color: scene_color
                    .map(|t| device.texture_index(t).map(|i| i.0))
                    .transpose()?,
                depth: scene_depth
                    .map(|t| device.texture_index(t).map(|i| i.0))
                    .transpose()?,
            },
            decals: decal_cluster
                .as_ref()
                .map(|(rows, c)| [*rows, c.counts_index, c.indices_index, decals.len() as u32]),
            sun_angular_radius: world.lights.first().map_or(0.0, |l| l.light.angular_radius),
            ssao: match ssao_on {
                true => Vec4::new(ssao.radius, ssao.intensity, ssao.power, ssao.horizon),
                false => Vec4::ZERO,
            },
            height_fog: crate::frame::height_fog_rows(
                world.height_fog.as_ref(),
                exposure,
                match fog.as_ref().is_some_and(|f| f.fogged()) {
                    true => {
                        self.fog_settings
                            .for_world(world.height_fog.as_ref())
                            .max_distance
                    }
                    false => 0.0,
                },
            ),
        };
        let block = frame_block(&frame_params);
        let frame_buf = frame.keep(up.buffer(device, &block, "frame")?);
        let inst_buf = frame.keep(instances);
        let mat_buf = frame.keep(up.buffer(device, &material_bytes, "materials")?);
        let mesh_buf = frame.keep(up.buffer(device, &mesh_table, "meshlet meshes")?);
        let post_fills = ui.post.clone();
        let (ui, ui_fills) = self.ui_prepare(device, &mut up, frame, &ui)?;
        let (frame_i, inst_i, mat_i) = (index(frame_buf)?, index(inst_buf)?, index(mat_buf)?);
        let mut target_draws = self.target_draws(device, &target_draws, (&material_rows, mat_i))?;
        target_draws.extend(self.ui_fill_draws(device, &ui_fills, (&material_rows, mat_i))?);
        let post_draws = self.post_draws(device, &post_fills, (&material_rows, mat_i))?;
        let route = crate::meshlet::route(device.caps(), view_mode);
        let meshlet_geometry = Geometry::of(route);
        let mut path_draws: Vec<crate::meshlet::PathDraw<BucketKey>> = Vec::new();
        let mut draws: Vec<Draw> = Vec::with_capacity(order.len());
        let mut draw_depths: Vec<f32> = Vec::with_capacity(order.len());
        let mut casters: Vec<ShadowDraw> = Vec::new();
        let mut prepass_draws: Vec<ShadowDraw> = Vec::new();
        let mut translucent_depth_draws: Vec<ShadowDraw> = Vec::new();
        // Each M1 caster instance's world sphere, in caster order (virtual shadow maps).
        let mut caster_spheres = Vec::new();
        // Every casting meshlet-path instance, drawn whole into the local maps (4.7c, C8).
        let local_on = vsm
            .as_ref()
            .is_some_and(|j| j.local_lights.iter().any(Option::is_some));
        let mut local_casters: Vec<ShadowDraw> = Vec::new();
        let mut local_spheres = Vec::new();
        let caster_draw = |instance: u32, mesh: &crate::gpu::GpuMesh| ShadowDraw {
            push: ShadowPush {
                frame: frame_i,
                instances: inst_i,
                instance,
                indices: mesh.indices,
                positions: mesh.positions,
                cascade: 0,
                joints: mesh.joints,
                weights: mesh.weights,
            },
            vertices: mesh.count,
            instances: 1,
            material: None,
        };
        // A cut-out or blended caster's draw carries its material (M10 10.3), and the pipeline
        // running its shader graph, if any (ADR-0386).
        let shadow_caster =
            |instance: u32,
             mesh: &crate::gpu::GpuMesh,
             material: u32,
             (kind, shaped): (CasterKind, Option<Pipeline>)| {
                let mut draw = caster_draw(instance, mesh);
                if kind != CasterKind::Opaque {
                    draw.material = Some(CasterMaterial {
                        kind,
                        materials: mat_i,
                        material,
                        uvs: mesh.uvs,
                        uv1s: mesh.uv1s,
                        normals: mesh.normals,
                        colors: mesh.colors,
                        shaped,
                    });
                }
                draw
            };
        // Meshlet-path instances are culled on the GPU (M4 4.4); the CPU culls the M1 path's.
        let culled = order
            .iter()
            .filter(|d| !d.visible && d.meshlet_row.is_none())
            .count();
        let mut path_instances: Vec<Option<(concordia_core::id::EntityId, u32)>> =
            vec![None; order.len()];
        let mut casting = std::hash::DefaultHasher::new();
        let mut last_caster = None;
        // Only the cascades' reuse asks what casts.
        let keyed = shadows.is_some();
        if keyed {
            hash_casters(world, &order, &skinning.placements, &mut casting);
        }
        // The surface cache captures any drawn instance's cards, seen or culled (M9 9.3b).
        let captures = match self.gi.surface_cache() {
            Some(cache) => cache.plan(world, frame_params.eye),
            None => Vec::new(),
        };
        let mut captured = vec![false; world.draws.len()];
        captures.iter().for_each(|job| captured[job.item] = true);
        let mut capture_sources: BTreeMap<usize, CaptureSource> = BTreeMap::new();
        let programs = &self.programs;
        let mut looks = kinds.each(|k| KindLook {
            mesh: self.assets.meshes[&k.mesh],
            shape: programs.shape(&k.material).cloned(),
            casts: k.cast_shadows,
            pipeline: None,
        });
        // What each instance's placement decides, which a crowd's order scatters in memory.
        let places = concordia_core::wide::collect(order.len(), |i| {
            let (item, meshlet_row) = (order[i].item, order[i].meshlet_row);
            let (draw, placed) = (&world.draws[item], &skinning.placements[item]);
            let sphere = match vsm_on || local_on {
                true => crate::vsm::world_sphere(placed.bounds, &placed.world),
                false => concordia_core::math::Vec4::ZERO,
            };
            // The M1 path draws the coarsest level within the view's pixel error (21.89).
            let lod = match (meshlet_row, &draw.cloth) {
                (None, None) => {
                    crate::mesh_lod::pick(&lod_view, &looks[item].mesh, placed.world, draw.lod_bias)
                }
                _ => 0,
            };
            (sphere, lod)
        });
        // The last instance's mesh: a run of like ones shares it.
        let mut last_mesh: (Option<(usize, usize)>, Option<crate::gpu::GpuMesh>) = (None, None);
        for (
            instance,
            DrawOrder {
                item,
                material: material_index,
                state,
                caster: kind,
                visible,
                meshlet_row,
            },
        ) in order.into_iter().enumerate()
        {
            let instance = instance as u32;
            let placed = &skinning.placements[item];
            let look = looks.get_mut(item);
            let (sphere, lod) = places[instance as usize];
            // A garment's streams are its own.
            let deformed = garments.deformed[item];
            let drawn = deformed.is_none().then(|| (kinds.number(item), lod));
            if drawn.is_none() || last_mesh.0 != drawn {
                last_mesh = (
                    drawn,
                    Some(crate::cloth::streams(look.mesh.at_lod(lod), deformed)),
                );
            }
            let Some(mesh) = &last_mesh.1 else { continue };
            // Additive surfaces cast nothing (M21 21.12).
            let casts = look.casts && kind.is_some();
            let shape = &look.shape;
            // The shader graph's part its mask or tint runs in its shadow passes (ADR-0386).
            let caster_pass = kind.and_then(|k| k.mask_pass(vsm_on));
            let caster_shader = caster_pass
                .zip(shape.as_ref())
                .and_then(|(p, s)| s.pass(p.drives()));
            let shaped = match (caster_pass, &caster_shader) {
                (Some(pass), Some(s)) if casts => Some(self.pipelines.mask_pass(device, pass, s)?),
                _ => None,
            };
            if casts && keyed {
                if caster_shader.as_ref().is_some_and(ShaderShape::per_frame) {
                    std::hash::Hash::hash(&world.time.to_bits(), &mut casting);
                }
                let looks = (mesh.indices, kind, material_index);
                if last_caster != Some(looks) {
                    // Hashed once for a run of like casters, with where the run starts.
                    std::hash::Hash::hash(&(looks, instance), &mut casting);
                    last_caster = Some(looks);
                }
                if let Some(cloth) = &world.draws[item].cloth {
                    crate::cloth::hash_positions(cloth, &mut casting);
                }
                if let Some(pose) = placed.pose {
                    world.skins[pose]
                        .palette
                        .iter()
                        .for_each(|m| hash_matrix(m, &mut casting));
                }
            }
            let variant = (samples, state);
            let push = || DrawPush {
                frame: frame_i,
                instances: inst_i,
                instance,
                materials: mat_i,
                material: material_index,
                indices: mesh.indices,
                positions: mesh.positions,
                normals: mesh.normals,
                tangents: mesh.tangents,
                uvs: mesh.uvs,
                joints: mesh.joints,
                weights: mesh.weights,
                uv1s: mesh.uv1s,
                colors: mesh.colors,
                custom0: mesh.custom[0],
                custom1: mesh.custom[1],
                custom2: mesh.custom[2],
                custom3: mesh.custom[3],
                prepass: 0,
            };
            if captured[item] {
                let source = CaptureSource {
                    push: push(),
                    vertices: mesh.count,
                    shape: shape.clone(),
                    cull: state.cull,
                };
                capture_sources.insert(item, source);
            }
            if let (Some(mesh_row), Some((_, info))) = (meshlet_row, mesh.meshlets) {
                // The GPU culls meshlet-path instances (M4 4.4): every one gets its bucket.
                path_instances[instance as usize] = Some((world.draws[item].entity, info.meshlets));
                let pipeline = self.pipelines.for_view(
                    device,
                    view_mode,
                    variant,
                    shape.as_ref(),
                    meshlet_geometry,
                )?;
                // A cut-out casts through the M1 cut-out pipeline: the meshlet shadow pipelines
                // draw whole meshlets (M10 10.3). Blended draws never take the meshlet path.
                debug_assert!(
                    state.prepass(),
                    "a blended or depth-stated meshlet-path draw"
                );
                let whole = casts && kind == Some(CasterKind::Opaque);
                path_draws.push(crate::meshlet::PathDraw {
                    instance,
                    mesh_row,
                    info,
                    forward: Some((pipeline, material_index)),
                    casts: whole,
                    double_sided: state.cull != concordia_rhi::CullMode::Back,
                });
                if whole && local_on {
                    // Local maps draw meshlet-path casters whole (4.7c, C8).
                    local_spheres.push((sphere, dynamic_items[item]));
                    append_caster(&mut local_casters, caster_draw(instance, mesh));
                }
                if let Some(kind) = kind.filter(|_| casts && !whole) {
                    if vsm_on {
                        caster_spheres.push((sphere, dynamic_items[item]));
                    }
                    let draw = shadow_caster(instance, mesh, material_index, (kind, shaped));
                    append_caster(&mut casters, draw);
                }
                continue;
            }
            if let Some(kind) = kind.filter(|_| casts) {
                if vsm_on {
                    caster_spheres.push((sphere, dynamic_items[item]));
                }
                let draw = shadow_caster(instance, mesh, material_index, (kind, shaped));
                append_caster(&mut casters, draw);
            }
            if !visible {
                continue;
            }
            if vsm_on {
                // Opaque draws into the prepass; blended ones into their own depth, so VSM marks
                // pages where translucent surfaces stand too (M9 9.8a1). Masked draws keep their
                // holes, with a shader graph the graph's (ADR-0386). Opaque draws with their own
                // depth state (untested or unwritten, M21 21.12) stay out of the prepass.
                // A World Position Offset or a Pixel Depth Offset draws there through the
                // cut-out pipeline too, which runs its material (M21 21.13, 21.71).
                let displaced = shape
                    .as_ref()
                    .is_some_and(|s| s.displaces() || s.offsets_depth());
                let mut depth = match kind {
                    k if k == Some(CasterKind::Cutout) || displaced => {
                        let graph = shape
                            .as_ref()
                            .and_then(|s| s.pass(crate::shape::PassDrives::Mask))
                            .map(|s| self.pipelines.mask_pass(device, MaskPass::Cutout, &s))
                            .transpose()?;
                        let cutout = (CasterKind::Cutout, graph);
                        shadow_caster(instance, mesh, material_index, cutout)
                    }
                    _ => caster_draw(instance, mesh),
                };
                depth.push.cascade = crate::meshlet_pass::CAMERA_DEPTH_VIEW;
                if state.blended() {
                    append_caster(&mut translucent_depth_draws, depth);
                } else if state.prepass() {
                    append_caster(&mut prepass_draws, depth);
                }
            }
            let pipeline = match look.pipeline {
                Some(p) => p,
                None => *look.pipeline.insert(self.pipelines.for_view(
                    device,
                    view_mode,
                    variant,
                    shape.as_ref(),
                    Geometry::Mesh,
                )?),
            };
            let batch = (pipeline, material_index, mesh.indices, mesh.positions);
            // The blended draws' sort key (`instance_data`), for placing particles.
            let depth_key = || {
                let (lo, hi) = placed.bounds;
                view_m
                    .transform_point3(placed.world.transform_point3((lo + hi) / 2.0))
                    .z
            };
            // A translucent surface's own depth pre-pass goes just before it (M21 21.50).
            let shaded_view = !matches!(
                view_mode,
                crate::ViewMode::wireframe
                    | crate::ViewMode::overdraw
                    | crate::ViewMode::vfx_overdraw
            );
            if let Some(depth_state) = state.depth_prepass().filter(|_| shaded_view) {
                let depth_pipeline = self.pipelines.forward(
                    device,
                    (samples, depth_state),
                    shape.as_ref(),
                    Geometry::Mesh,
                )?;
                draw_depths.push(depth_key());
                draws.push(Draw {
                    pipeline: depth_pipeline,
                    push: DrawPush {
                        prepass: 1,
                        ..push()
                    }
                    .bytes(),
                    vertices: mesh.count,
                    instances: 1,
                    batch: (depth_pipeline, material_index, mesh.indices, mesh.positions),
                    first: instance,
                    blend: true,
                    command: None,
                });
            }
            match draws.last_mut() {
                Some(d) if d.batch == batch && d.first + d.instances == instance => {
                    d.instances += 1
                }
                _ => draws.push({
                    draw_depths.push(depth_key());
                    Draw {
                        pipeline,
                        push: push().bytes(),
                        vertices: mesh.count,
                        instances: 1,
                        batch,
                        first: instance,
                        blend: state.blended(),
                        command: None,
                    }
                }),
            }
        }
        let vfx_textures: BTreeMap<String, Texture> = self
            .assets
            .textures
            .iter()
            .map(|(r, (t, _))| (r.to_string(), *t))
            .collect();
        let shaded = match particles_on {
            true => {
                self.particle_fragments(device_arc.as_ref(), &world.effects, resolved.effects())
            }
            false => BTreeMap::new(),
        };
        let effect_set = crate::sparx::effects::EffectSet {
            shared: &device_arc,
            device: device_arc.as_ref(),
            compiler: self.pipelines.compiler(),
            effects: &world.effects,
            decoded: resolved.effects(),
            modules: resolved.vfx_modules(),
        };
        let mut particles = match particles_on {
            true => self.particles.prepare(
                &crate::sparx::effects::ParticleInput {
                    set: effect_set,
                    view_proj,
                    view: view_m,
                    eye: eye(&view.world),
                    materials: &material_rows,
                    tables: (frame_i, mat_i),
                    samples,
                    counts: view_mode.counts_particles(),
                    scene_depth: match scene_depth {
                        Some(texture) => Some(crate::sparx::effects::SceneDepth {
                            texture,
                            index: device.texture_index(texture)?.0,
                            size: (width.get(), height.get()),
                        }),
                        None => None,
                    },
                    textures: &vfx_textures,
                    meshes: &self.assets.meshes,
                    sdf: self.gi.sdf_clipmap(),
                    frame: (self.frames, self.finished_frames),
                    shadows: particles_cast,
                    shaded: &shaded,
                },
                &mut up,
            )?,
            false => None,
        };
        self.stats.vfx = particles.as_ref().map(|p| p.stats.clone());
        let particle_casters = particles
            .as_mut()
            .map_or_else(Vec::new, |p| std::mem::take(&mut p.casters));
        self.stats.shadows.particle_casters = particle_casters.len() as u64;
        let particles = particles.map(|p| {
            p.keep.iter().for_each(|b| {
                frame.keep(*b);
            });
            frame.pipelines.extend(p.retired_pipelines);
            merge_particles(&mut draws, &draw_depths, p.draws);
            (p.simulate, p.sort)
        });
        let capture = self.capture_pass(
            device,
            &frame_params,
            (captures, &capture_sources),
            &mut up,
            frame,
        )?;
        // Reused shadow maps draw nothing, so their casters are neither culled nor laid out. The
        // culling switches are part of the key, so comparing culling on and off redraws them.
        std::hash::Hash::hash(&self.culling, &mut casting);
        let shadow_key = shadows.as_ref().map(|(cascades, settings, maps)| {
            shadow_key(
                std::hash::Hasher::finish(&casting),
                cascades,
                settings.resolution,
                maps,
            )
        });
        // Casting particles move every frame: their cascades' layers are drawn again each frame.
        let reuse =
            shadow_key.is_some() && self.shadow_key == shadow_key && particle_bounds.is_empty();
        // Layers holding this frame's particles are no shadows a later frame may reuse.
        self.shadow_key = shadow_key.filter(|_| particle_bounds.is_empty());
        self.stats.shadows_cached = reuse;
        let cascades = match reuse {
            true => &[][..],
            false => shadows.as_ref().map_or(&[][..], |(c, _, _)| c.as_slice()),
        };
        // With virtual shadow maps the levels' casters are a plan of their own, culled after the
        // pages are allocated (`vsm.cull`); the camera's plan then has no shadow buckets.
        let shadow_views = match &vsm {
            Some(_) => 0,
            None => cascades.len() as u32,
        };
        let meshlet_plan = crate::meshlet::plan(&path_draws, shadow_views);
        let vsm_plan = vsm.as_ref().map(|job| {
            let casters: Vec<_> = path_draws
                .iter()
                .filter(|d| d.casts)
                .map(|d| crate::meshlet::PathDraw {
                    forward: None,
                    ..*d
                })
                .collect();
            crate::meshlet::plan(&casters, job.clipmap.levels.len() as u32)
        });
        let camera = crate::cull::CullView::camera(
            view_proj,
            eye(&view.world),
            matches!(
                view.camera.projection,
                concordia_render_types::Projection::Perspective { .. }
            ),
            self.culling,
        )
        .with_size_cut(size_cut);
        let camera = match &hzb {
            Some(h) => camera.with_occlusion(
                (view_m, proj),
                index(h.buffer)?,
                [width.get(), height.get()],
            ),
            None => camera,
        };
        let views = match &vsm {
            Some(job) => {
                let table = index(job.work.table)?;
                let levels = job.clipmap.levels.iter().map(|l| {
                    let pages = crate::cull::PageTest {
                        table,
                        params: job.params,
                        level: l.index,
                        texels_per_metre: 1.0 / crate::vsm::texel_world(l.index),
                    };
                    crate::cull::CullView::vsm_level(l.view_proj, self.culling, pages)
                });
                crate::cull::view_rows(std::iter::once(camera).chain(levels))
            }
            None => {
                crate::cull::view_table(camera, cascades.iter().map(|c| c.view_proj), self.culling)
            }
        };
        let views_buf = frame.keep(up.buffer(device, &views, "cull views")?);
        let passes = match hzb {
            Some(_) => crate::meshlet_pass::Passes::Two {
                visibility: index(visibility_buf)?,
            },
            None => crate::meshlet_pass::Passes::Single,
        };
        let tables = FrameTables {
            frame: frame_i,
            instances: inst_i,
            materials: mat_i,
            meshes: index(mesh_buf)?,
            views: index(views_buf)?,
        };
        let pipelines = match (route, self.pipelines.meshlet_shadow_mesh()) {
            (crate::meshlet::Route::MeshTasks, Some(shadow)) => {
                RoutePipelines::MeshTasks { shadow }
            }
            _ => RoutePipelines::ComputeIndirect {
                cull: self.pipelines.cull(),
                shadow: self.pipelines.meshlet_shadow(),
            },
        };
        let meshlets = MeshletJob::prepare(
            device,
            &mut up,
            &meshlet_plan,
            (tables, pipelines, passes),
            prepass_on && !normals_on,
            &mut kept,
        )?;
        // The levels' casters always take the compute route: binning reads their survivors.
        let compute = RoutePipelines::ComputeIndirect {
            cull: self.pipelines.cull(),
            shadow: self.pipelines.meshlet_shadow(),
        };
        let vsm_meshlets = match &vsm_plan {
            Some(plan) => MeshletJob::prepare(
                device,
                &mut up,
                plan,
                (tables, compute, crate::meshlet_pass::Passes::Single),
                false,
                &mut kept,
            )?,
            None => None,
        };
        let vsm_draws = match (vsm_casters, &vsm) {
            (Some(c), Some(job)) => Some(self.vsm_caster_draws(
                (device, &mut up),
                (c, job),
                (vsm_meshlets.clone(), vsm_plan.as_ref()),
                (
                    [&casters, &local_casters],
                    [&caster_spheres, &local_spheres],
                ),
                [frame_i, inst_i, index(mesh_buf)?],
                &mut kept,
            )?),
            _ => None,
        };
        kept.into_iter().for_each(|b| {
            frame.keep(b);
        });
        let particle_shadows = self.particle_shadows(
            (device, &mut up, frame),
            particle_casters,
            (vsm.as_ref(), vsm_casters),
            (frame_i, mat_i),
        )?;
        let views: Vec<u32> = meshlet_plan.buckets.iter().map(|b| b.view).collect();
        let layout = crate::cull_stats::CullLayout::new(
            &meshlet_plan.items,
            &views,
            &path_instances,
            meshlet_plan.entries,
        );
        // Culling statistics are tallied on the GPU; only counters come back (M8 8.14).
        let tally_job = match (&meshlets, layout.spans.is_empty()) {
            (Some(_), false) => {
                let spans: Vec<u8> = crate::cull_stats::span_table(&layout)
                    .iter()
                    .flat_map(|w| w.to_le_bytes())
                    .collect();
                let job = crate::cull_stats::TallyJob {
                    spans: up.buffer(device, &spans, "cull spans")?,
                    out: crate::cull_stats::counters(
                        device,
                        &mut up,
                        crate::cull_stats::TALLY_WORDS,
                        "cull tally",
                    )?,
                };
                frame.keep(job.spans);
                frame.keep(job.out);
                Some(job)
            }
            _ => None,
        };
        let vsm_drawn = match vsm_draws.as_ref().and_then(|d| d.cull.as_ref()) {
            Some(_) => {
                let out = crate::cull_stats::counters(device, &mut up, 1, "vsm drawn")?;
                frame.keep(out);
                Some(out)
            }
            None => None,
        };
        let (uploads, staging) = up.into_commands();
        staging.into_iter().for_each(|b| {
            frame.keep(b);
        });
        self.stats.meshlets = meshlet_counts(&meshlet_plan, route);
        self.stats.raster_path = match meshlets.as_ref().map(|m| m.route) {
            Some(crate::meshlet::Route::ComputeIndirect) => crate::RasterPath::compute_indirect,
            Some(crate::meshlet::Route::MeshTasks) => crate::RasterPath::mesh_shader,
            None => crate::RasterPath::forward,
        };
        self.stats.draw_calls = draws.len()
            + (self.stats.meshlets.indirect_draws + self.stats.meshlets.mesh_draws) as usize;
        let cpu = crate::cull_stats::CpuCounts {
            draws: (world.draws.len() - culled - path_draws.len()) as u64,
            culled: culled as u64,
            triangles: draws
                .iter()
                .map(|d| u64::from(d.vertices / 3) * u64::from(d.instances))
                .sum::<u64>(),
        };
        // Until the codes are read back, nothing is known of the meshlet path.
        self.apply_cull(cpu, &crate::cull_stats::CullTally::default());
        let cull = meshlets.as_ref().map(|m| (m.codes, layout, cpu, tally_job));
        self.stats.memory_bytes = device.allocated_bytes();
        let job = ClusterJob {
            buffers: &cluster,
            grid,
            light_count: lights.bounds.len(),
            decals: decal_cluster.as_ref().map(|(_, c)| (c, decals.len())),
        };
        let sky_shown = view_mode.draws_sky();
        let skybox = environment.as_ref().is_some_and(|(_, _, skybox)| *skybox);
        let sky_material =
            sky_drawn.filter(|_| !skybox && world.environment.as_ref().is_some_and(|e| e.skybox));
        // Fog lies before an empty background too (the plain sky pass then draws the clear colour).
        let hazy = fog.as_ref().is_some_and(|f| f.fogged()) || world.height_fog.is_some();
        let sky = match sky_material.filter(|_| sky_shown) {
            Some((reference, _)) => Some(self.sky_material_draw(
                device,
                samples,
                (reference, &material_rows),
                (frame_i, mat_i, world),
                view.camera.exposure(),
            )?),
            None if sky_shown && (skybox || hazy) => Some((
                self.pipelines.sky(device, samples)?,
                frame_i.to_le_bytes().to_vec(),
            )),
            None => None,
        };
        let normals = match normals_target {
            Some(texture) => Some(self.prepass_normals(
                device,
                (texture, lobes_target),
                &draws,
                meshlets.as_ref(),
            )?),
            None => None,
        };
        let prepass = prepass_on.then(|| {
            let (early, late) = meshlets
                .as_ref()
                .map_or_else(Default::default, |m| m.prepass.clone());
            crate::forward_pass::Prepass {
                pipeline: self.pipelines.shadow(),
                cutout: self.pipelines.shadow_pipelines().cutout,
                draws: prepass_draws,
                translucent: translucent_depth_draws,
                early,
                late,
                normals,
                depth: scene_depth,
            }
        });
        let shadow = shadows.map(|(_, settings, maps)| ShadowJob {
            maps,
            resolution: settings.resolution,
            pipelines: self.pipelines.shadow_pipelines(),
            casters,
            layers: cascade_layers,
            meshlets: meshlets
                .as_ref()
                .map_or_else(Vec::new, |m| m.shadows.clone()),
            reuse,
        });
        let placed = |i: usize| (motion_key(&world.draws[i]), skinning.placements[i].world);
        let moved = self.motion.advance(
            (world.draws.len(), placed),
            world.skins.iter().map(|s| (s.entity, s.palette.clone())),
            view_proj,
        );
        // A time-varying World Position Offset moves its surfaces though nothing else does.
        let ticked = self.motion.advance_time(world.time);
        let swaying = ticked && self.programs.sways(kinds.iter().map(|k| &k.material));
        let draped = self
            .motion
            .advance_garments(world.draws.iter().filter_map(|d| {
                d.cloth
                    .as_ref()
                    .map(|c| (motion_key(d), crate::cloth::positions_hash(c)))
            }));
        let animated = crate::temporal::stillness::animated(world, draped) || swaying;
        self.stillness.observe(world, moved, animated);
        let hzb_view = match (view_mode, &hzb) {
            (crate::ViewMode::hzb, Some(_)) => Some((
                self.pipelines.hzb_view(device, samples)?,
                frame_i.to_le_bytes().to_vec(),
            )),
            _ => None,
        };
        // The `exposure_histogram` view's panel, over the editor's overlays (M16 16.7a).
        let post_overlay = match shown.post_view() {
            Some(crate::view_mode::PostView::ExposureHistogram) => self.histogram_overlay(
                &view.camera,
                (output_size.0.get() as f32, output_size.1.get() as f32),
            ),
            _ => Vec::new(),
        };
        let plan = FramePlan {
            target_draws,
            post_draws,
            draws,
            cull,
            hzb,
            hzb_view,
            meshlets,
            samples,
            size: output_size,
            scene: (width, height),
            temporal,
            dof,
            motion_blur,
            cluster: job,
            shadow,
            prepass,
            vsm,
            vsm_draws,
            vsm_drawn,
            gi: gi_update.take(),
            fog: fog.map(|f| (f, (frame_i, mat_i))),
            capture,
            sky,
            output,
            uploads,
            grid: match overlays.as_ref().is_some_and(|o| o.grid) {
                true => {
                    let height = eye(&view.world).y.abs();
                    let extent = (height * 40.0).clamp(50.0, 2000.0);
                    let mut push = frame_i.to_le_bytes().to_vec();
                    push.extend(extent.to_le_bytes());
                    Some((self.pipelines.grid(device, samples)?, push))
                }
                false => None,
            },
            overlay: [
                overlays
                    .clone()
                    .or_else(|| (!debug.is_empty()).then(crate::Overlays::default))
                    .as_ref()
                    .map_or_else(Vec::new, |o| {
                        let projector = crate::overlay::Projector::new(
                            view_proj,
                            output_size.0.get() as f32,
                            output_size.1.get() as f32,
                        );
                        let boxes: Vec<_> = skinning
                            .placements
                            .iter()
                            .map(|p| (p.world, p.bounds))
                            .collect();
                        crate::overlay::triangles(o, world, &projector, &boxes, (&debug, &rigs))
                    }),
                post_overlay,
            ]
            .concat(),
            tonemap: match shown.tonemapped() {
                true => view.camera.tonemap,
                false => Tonemap::Linear,
            },
            bloom: crate::bloom::BloomOutput::for_frame(
                shown.tonemapped(),
                view.camera.bloom.is_on(),
                shown.post_view(),
            )
            .map(|shown| (view.camera.bloom, shown)),
            grading: grading_of(&view.camera.grading, shown),
            lens: lens_of(&view.camera, shown),
            ui,
            cloth: garments.commands,
            particles,
            particle_shadows,
            scene_depth: scene_depth.is_some(),
            scene_color,
            metering: match (shown.resolves(), view.camera.exposure.auto()) {
                (true, Some(auto)) => Some((auto.metering, view.camera.exposure())),
                _ => None,
            },
        };
        let resolved = plan.temporal.is_some();
        self.stats.temporal = match &plan.temporal {
            Some(t) => crate::temporal::TemporalStats {
                backend: t.backend,
                internal: [t.internal.0.get(), t.internal.1.get()],
                output: [t.output.0.get(), t.output.1.get()],
                phase: t.phase,
                reset: !t.has_history,
            },
            None => crate::temporal::TemporalStats {
                internal: [width.get(), height.get()],
                output: [width.get(), height.get()],
                ..Default::default()
            },
        };
        let (image, overflow) = self.execute(view, plan, frame)?;
        if let (true, Some(v)) = (resolved, self.current.as_mut()) {
            v.advance();
        }
        self.stats.punctual_lights = world.punctual.len();
        self.stats.dropped_lights = lights.dropped;
        self.stats.decals = decals.len();
        self.stats.dropped_decals = decals.dropped;
        if let Overflow::Read(count) = overflow {
            self.record_overflow(count);
        }
        Ok((image, overflow))
    }

    /// The frame's VSM caster draws, one page per pair (M4 4.7a2): the levels' meshlet survivors
    /// and the M1 casters (`casters`, with each instance's world sphere and class in `spheres`)
    /// binned to the pages due to be drawn, one layer per class (static, dynamic; 4.7b); `tables`
    /// are the frame, instance and mesh tables' bindless indices.
    #[allow(clippy::type_complexity)]
    fn vsm_caster_draws(
        &self,
        (device, up): (&dyn Device, &mut Uploads),
        (pipelines, job): (crate::pipelines::VsmCasters, &crate::vsm::VsmJob),
        (meshlets, plan): (
            Option<MeshletJob>,
            Option<&crate::meshlet::MeshletPlan<BucketKey>>,
        ),
        ([m1, locals], [m1_spheres, local_spheres]): (
            [&[ShadowDraw]; 2],
            [&[(concordia_core::math::Vec4, bool)]; 2],
        ),
        tables: [u32; 3],
        keep: &mut Vec<Buffer>,
    ) -> Result<crate::vsm::CasterDraws, RenderError> {
        let levels = job.clipmap.levels.len() as u32;
        // The instance casters: the M1 ones (sun levels and local maps), then the meshlet-path
        // ones (local maps only, 4.7c).
        let casters: Vec<ShadowDraw> = m1.iter().chain(locals).cloned().collect();
        let spheres: Vec<_> = m1_spheres.iter().chain(local_spheres).copied().collect();
        let locals = crate::vsm::local::LocalReach::new(&job.local_slots, levels);
        let views = |draw: usize,
                     sphere: concordia_core::math::Vec4,
                     each: &mut dyn FnMut(crate::vsm::ViewRun)| {
            if draw < m1.len() {
                each(crate::vsm::ViewRun::sun(levels));
            }
            locals.views(sphere, each);
        };
        let (units, spans) = crate::vsm::units_for(&casters, &spheres, views);
        let casters = &casters[..];
        let rows = crate::vsm::UnitRows::upload(device, up, &units, &spans, keep)?;
        let mut layer = |class: u32| {
            self.vsm_caster_layer(
                (device, &mut *up),
                (pipelines, job),
                (meshlets.as_ref(), plan),
                (casters, &units, &spans, rows),
                (tables, class),
                &mut *keep,
            )
        };
        let layers = [layer(0)?, layer(1)?];
        let mut composite = job.work.composite(job.params, &job.pool);
        let mut pool = job.pool.clone();
        // The transmittance layer is copied and written beside the pool (M10 10.3).
        if let Some(layer) = &job.layer {
            composite.extend(job.work.layer_composite(layer.list, &layer.buffers));
            pool.extend(layer.buffers.iter().copied());
        }
        Ok(crate::vsm::CasterDraws {
            cull: meshlets,
            pipelines,
            layers,
            composite,
            pool,
            entries: plan.map_or(0, |p| p.entries),
        })
    }

    /// The particles' draws into the lights' transmittance layers (M10 10.3b): over the cascades'
    /// layers, or binned to the VSM pages due this frame (dynamic ones when caching, so cached
    /// pages never hold them); `tables` are the frame block's and materials' bindless indices.
    fn particle_shadows(
        &mut self,
        (device, up, frame): (&dyn Device, &mut Uploads, &mut FrameResources),
        casters: Vec<crate::sparx::shadow::ParticleCaster>,
        (vsm, pipelines): (
            Option<&crate::vsm::VsmJob>,
            Option<crate::pipelines::VsmCasters>,
        ),
        tables: (u32, u32),
    ) -> Result<Option<crate::sparx::shadow::ParticleShadows>, RenderError> {
        use crate::sparx::shadow::{CascadeCasters, PageCasters, ParticleShadows};
        if casters.is_empty() {
            return Ok(None);
        }
        let shadow = self
            .particles
            .shadow_pipelines(device, self.pipelines.compiler())?;
        let Some(job) = vsm else {
            return Ok(Some(ParticleShadows::Cascades(CascadeCasters {
                casters,
                pipelines: shadow,
                tables,
            })));
        };
        let (Some(layer), Some(pipelines)) = (&job.layer, pipelines) else {
            return Ok(None);
        };
        let levels = job.clipmap.levels.len() as u32;
        let locals = crate::vsm::local::LocalReach::new(&job.local_slots, levels);
        let views = |sphere| {
            let mut out = vec![crate::vsm::ViewRun::sun(levels)];
            locals.views(sphere, &mut |run| out.push(run));
            out
        };
        let cache = self.vsm_settings.cache;
        let (units, spans) = PageCasters::units(&casters, views, cache);
        let index = |b: Buffer| device.buffer_index(b).map(|i| i.0);
        let mut keep = Vec::new();
        let rows = crate::vsm::UnitRows::upload(device, up, &units, &spans, &mut keep)?;
        let bins = crate::vsm::UnitBins::prepare(
            device,
            up,
            pipelines.bin,
            (
                &units,
                &spans,
                rows,
                self.vsm_room.units(self.vsm_settings.pool_pages),
            ),
            (job.params, job.views, index(job.work.table)?),
            u32::from(cache),
            &mut keep,
        )?;
        keep.into_iter().for_each(|b| {
            frame.keep(b);
        });
        let Some(bins) = bins else {
            return Ok(None);
        };
        let pushes = PageCasters::pushes(device, &casters, &bins, tables)?;
        let mut written = job.pool.clone();
        written.extend(layer.buffers.iter().copied());
        Ok(Some(ParticleShadows::Pages(PageCasters {
            bins,
            pipeline: shadow.page,
            pushes,
            written,
        })))
    }

    /// One class's binning (`class` 0 static, 1 dynamic) and page draws.
    #[allow(clippy::type_complexity)]
    fn vsm_caster_layer(
        &self,
        (device, up): (&dyn Device, &mut Uploads),
        (pipelines, job): (crate::pipelines::VsmCasters, &crate::vsm::VsmJob),
        (meshlets, plan): (
            Option<&MeshletJob>,
            Option<&crate::meshlet::MeshletPlan<BucketKey>>,
        ),
        (casters, units, spans, rows): (
            &[ShadowDraw],
            &[crate::vsm::Unit],
            &[crate::vsm::DrawSpan],
            Option<crate::vsm::UnitRows>,
        ),
        ([frame_i, inst_i, meshes_i], class): ([u32; 3], u32),
        keep: &mut Vec<Buffer>,
    ) -> Result<crate::vsm::CasterLayer, RenderError> {
        let index = |b: Buffer| device.buffer_index(b).map(|i| i.0);
        let pool = self.vsm_settings.pool_pages;
        let blocks = (job.params, job.views, index(job.work.table)?);
        let unit_bins = crate::vsm::UnitBins::prepare(
            device,
            up,
            pipelines.bin,
            (units, spans, rows, self.vsm_room.units(pool)),
            blocks,
            class,
            keep,
        )?;
        let meshlet_bins = match (meshlets.and_then(MeshletJob::bin_inputs), plan) {
            (Some(input), Some(plan)) => {
                let vertices = plan.buckets.iter().map(|b| b.vertices).max().unwrap_or(0);
                Some(crate::vsm::MeshletBins::prepare(
                    device,
                    up,
                    pipelines.bin,
                    (
                        input,
                        plan.buckets.len() as u32,
                        self.vsm_room.meshlets(pool),
                        vertices,
                    ),
                    blocks,
                    class,
                    keep,
                )?)
            }
            _ => None,
        };
        let words = |w: &[u32]| w.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>();
        let m1 = match &unit_bins {
            Some(b) => {
                let (pairs, bases, units) = (index(b.pairs)?, index(b.bases)?, index(b.units)?);
                casters
                    .iter()
                    .enumerate()
                    .map(|(d, c)| {
                        let p = c.push;
                        let mut push = words(&[
                            frame_i,
                            inst_i,
                            p.indices,
                            p.positions,
                            p.joints,
                            p.weights,
                            pairs,
                            bases,
                            units,
                            d as u32,
                        ]);
                        // A cut-out or blended caster's material follows (M10 10.3).
                        if let Some(m) = c.material {
                            push.extend(words(&m.words()));
                        }
                        (push, c.kind(), c.material.and_then(|m| m.shaped))
                    })
                    .collect()
            }
            None => Vec::new(),
        };
        let meshlet_push = match &meshlet_bins {
            Some(b) => words(&[
                frame_i,
                inst_i,
                index(b.entries)?,
                meshes_i,
                index(b.pairs)?,
            ]),
            None => Vec::new(),
        };
        Ok(crate::vsm::CasterLayer {
            meshlet_bins,
            unit_bins,
            m1,
            meshlet_push,
        })
    }

    /// The environment's SH9 irradiance and specular levels' indices: its map's, or a capture of
    /// its sky material (M21 21.17); `None` with no environment or while the first is made
    /// (`wait` blocks until it is).
    fn environment_lighting(
        &mut self,
        world: &RenderWorld,
        (device, up, assets): (&dyn Device, &mut Uploads, &mut dyn AssetSource),
        (materials, camera): (&BTreeMap<AssetRef, Material>, Vec3),
        wait: bool,
    ) -> Result<Option<crate::environment::EnvLighting>, RenderError> {
        let Some(env) = &world.environment else {
            return Ok(None);
        };
        if let Some(map) = env.lighting_map() {
            let gpu = self.environments.ensure(device, up, assets, map, wait)?;
            return Ok(gpu.map(crate::environment::GpuEnvironment::lighting));
        }
        let Some((reference, material)) = self.sky_material_drawn(world, materials) else {
            return Ok(None);
        };
        let Some(program) = self.programs.program(reference) else {
            return Ok(None);
        };
        let input = crate::sky::sky_input(world, camera);
        let capture = crate::sky::SkyCapture::new(reference, material, program, input);
        let key = capture.key().clone();
        // Finish the capture in flight first: one runs at a time.
        if let Some(making) = self.sky.making.clone() {
            let fail: &mut dyn FnMut() -> Result<crate::environment::EnvSource, RenderError> =
                &mut || Err(RenderError::Shader("sky capture lost".into()));
            let done = self
                .environments
                .ensure_with(device, up, &making, wait || making == key, fail)?
                .is_some();
            if done {
                self.adopt_sky(making);
            }
        }
        if self.environments.get(&key).is_none() && self.sky.making.is_none() {
            let mut capture = Some(capture);
            let start: &mut dyn FnMut() -> Result<crate::environment::EnvSource, RenderError> =
                &mut || match capture.take() {
                    Some(c) => c.source(assets),
                    None => Err(RenderError::Shader("sky capture started twice".into())),
                };
            self.sky.making = Some(key.clone());
            if self
                .environments
                .ensure_with(device, up, &key, wait, start)?
                .is_some()
            {
                self.adopt_sky(key);
            }
        }
        Ok(self
            .sky
            .shown
            .as_ref()
            .and_then(|k| self.environments.get(k))
            .map(crate::environment::GpuEnvironment::lighting))
    }

    /// The queued render-target draws ready to record (M21 21.57); one whose target or material
    /// isn't loaded is skipped with a warning.
    fn target_draws(
        &mut self,
        device: &dyn Device,
        draws: &[concordia_assets::MaterialDraw],
        (rows, materials): (&BTreeMap<AssetRef, u32>, u32),
    ) -> Result<Vec<crate::render_targets::TargetDraw>, RenderError> {
        let mut out = Vec::with_capacity(draws.len());
        for d in draws {
            let texture = self.assets.textures.get(&d.target).map(|(t, _)| *t);
            let desc = self.render_targets.desc(&d.target).cloned();
            let (Some(target), Some((desc, format))) = (texture, desc) else {
                tracing::warn!(target: "concordia::render", target = %d.target, material = %d.material, "render-target draw skipped: its target is not loaded");
                continue;
            };
            let size = [desc.width.get(), desc.height.get()];
            let format = crate::gpu::format_of(format);
            let Some((at, stamp)) = crate::render_targets::Stamp::place(size, d) else {
                continue;
            };
            if let Some(draw) = self.material_draw(
                device,
                (target, format),
                &d.material,
                (&at, stamp),
                (rows, materials),
            )? {
                out.push(draw);
            }
        }
        Ok(out)
    }

    /// The UI boxes `Ui` materials draw into this frame (M21 21.61), as render-target draws over
    /// each box's texture; one whose material isn't loaded is skipped (the box stays clear).
    fn ui_fill_draws(
        &mut self,
        device: &dyn Device,
        fills: &[crate::ui_pass::UiFill],
        (rows, materials): (&BTreeMap<AssetRef, u32>, u32),
    ) -> Result<Vec<crate::render_targets::TargetDraw>, RenderError> {
        let mut out = Vec::with_capacity(fills.len());
        for f in fills {
            let Ok(material) = f.fill.material.parse::<AssetRef>() else {
                continue;
            };
            let at = crate::render_targets::DrawAt::of_box(f.size, &f.fill);
            let srgb = concordia_rhi::Format::Rgba8UnormSrgb;
            if let Some(draw) = self.material_draw(
                device,
                (f.texture, srgb),
                &material,
                (&at, None),
                (rows, materials),
            )? {
                out.push(draw);
            }
        }
        Ok(out)
    }

    /// The post-process materials the UI switched on (M21 21.61), ready to draw over the HDR
    /// colour; one whose material isn't loaded is skipped with a warning.
    fn post_draws(
        &mut self,
        device: &dyn Device,
        fills: &[concordia_api::UiMaterialFill],
        (rows, materials): (&BTreeMap<AssetRef, u32>, u32),
    ) -> Result<Vec<crate::render_targets::PostDraw>, RenderError> {
        let mut out = Vec::with_capacity(fills.len());
        for fill in fills {
            let Ok(material) = fill.material.parse::<AssetRef>() else {
                continue;
            };
            let (Some(row), Some(program)) =
                (rows.get(&material), self.programs.program(&material))
            else {
                tracing::warn!(target: "concordia::render", %material, "post-process material skipped: it is not loaded");
                continue;
            };
            let base = program
                .slabs()
                .first()
                .map_or([0.0; 4], |(_, s)| s.base_color);
            let shader = self
                .programs
                .shape(&material)
                .and_then(|s| s.shader())
                .cloned();
            let hdr = crate::pipelines::HDR;
            out.push(crate::render_targets::PostDraw {
                pipeline: self.pipelines.draw_target(
                    device,
                    (hdr, concordia_rhi::BlendMode::Opaque),
                    shader.as_ref(),
                )?,
                rows: (materials, *row),
                base,
                fill: fill.clone(),
                location: self.programs.blendable_location(&material),
            });
        }
        Ok(out)
    }

    /// One `Ui` material draw into `target` (of `format`) at `at`, blended over it as a stamp
    /// when `stamp` is given (M21 21.111); `None` (warned) when the material isn't loaded.
    fn material_draw(
        &mut self,
        device: &dyn Device,
        (target, format): (Texture, concordia_rhi::Format),
        material: &AssetRef,
        (at, stamp): (
            &crate::render_targets::DrawAt,
            Option<crate::render_targets::Stamp>,
        ),
        (rows, materials): (&BTreeMap<AssetRef, u32>, u32),
    ) -> Result<Option<crate::render_targets::TargetDraw>, RenderError> {
        let (Some(row), Some(program)) = (rows.get(material), self.programs.program(material))
        else {
            tracing::warn!(target: "concordia::render", %material, "material draw skipped: its material is not loaded");
            return Ok(None);
        };
        let base = program
            .slabs()
            .first()
            .map_or([0.0; 4], |(_, s)| s.base_color);
        let shader = self
            .programs
            .shape(material)
            .and_then(|s| s.shader())
            .cloned();
        let blend = match stamp {
            Some(_) => concordia_rhi::BlendMode::PremultipliedAlpha,
            None => concordia_rhi::BlendMode::Opaque,
        };
        let pipeline = self
            .pipelines
            .draw_target(device, (format, blend), shader.as_ref())?;
        let mut push = crate::render_targets::push((materials, *row), at, base);
        if let Some(stamp) = &stamp {
            stamp.write(&mut push);
        }
        Ok(Some(crate::render_targets::TargetDraw {
            target,
            pipeline,
            push,
            stamp,
        }))
    }

    /// The sky material's full-screen draw (`sky_material_fs`): its pipeline and push.
    fn sky_material_draw(
        &mut self,
        device: &dyn Device,
        samples: SampleCount,
        (reference, rows): (&AssetRef, &BTreeMap<AssetRef, u32>),
        (frame_i, mat_i, world): (u32, u32, &RenderWorld),
        exposure: f32,
    ) -> Result<(Pipeline, Vec<u8>), RenderError> {
        let shader = self
            .programs
            .shape(reference)
            .and_then(|s| s.shader())
            .cloned();
        let pipeline = self
            .pipelines
            .sky_material(device, samples, shader.as_ref())?;
        let intensity = world.environment.as_ref().map_or(1.0, |e| e.intensity);
        let (emissive, strength) = self
            .programs
            .program(reference)
            .and_then(|p| p.slabs().first())
            .map_or(([0.0; 3], 0.0), |(_, s)| (s.emissive, s.emissive_strength));
        let words = [
            frame_i,
            mat_i,
            rows.get(reference).copied().unwrap_or(0),
            (intensity * exposure).to_bits(),
            emissive[0].to_bits(),
            emissive[1].to_bits(),
            emissive[2].to_bits(),
            strength.to_bits(),
        ];
        Ok((
            pipeline,
            words.iter().flat_map(|w| w.to_le_bytes()).collect(),
        ))
    }

    /// Makes capture `key` the one lighting frames, retiring the one before it.
    fn adopt_sky(&mut self, key: crate::environment::EnvKey) {
        self.sky.making = None;
        self.stats.sky_captured = true;
        if let Some(old) = self.sky.shown.replace(key.clone())
            && old != key
        {
            self.retired
                .textures
                .extend(self.environments.forget_key(&old));
        }
    }

    /// The environment's sky material when the frame draws it: named, loaded and in the Sky
    /// domain (another domain's is skipped with a warning).
    fn sky_material_drawn<'m>(
        &self,
        world: &'m RenderWorld,
        materials: &'m BTreeMap<AssetRef, Material>,
    ) -> Option<(&'m AssetRef, &'m Material)> {
        let reference = world.environment.as_ref()?.sky_material()?;
        let material = materials.get(reference)?;
        if material.domain != concordia_assets::MaterialDomain::Sky {
            tracing::warn!(target: "concordia::render", material = %reference, "the environment's sky material is not in the Sky domain; the sky is not drawn with it");
            return None;
        }
        Some((reference, material))
    }

    /// Plans the frame's virtual shadow maps for the sun travelling along `dir`, seen by `view`
    /// with (unjittered) `view_proj` at `height` scene pixels; buffers are kept by `frame`.
    fn prepare_vsm(
        &mut self,
        (world, kinds, mesh_ids): (&RenderWorld, &Kinds, &PerKind<'_, MeshId>),
        (placements, particles): (&[Placement], &[crate::sparx::shadow::CasterBounds]),
        (view, dir, view_proj, height, pipelines): (
            &CameraView,
            Vec3,
            Mat4,
            NonZeroU32,
            crate::vsm::VsmPipelines,
        ),
        blended: Vec<concordia_core::math::Vec4>,
        (up, frame): (&mut Uploads, &mut FrameResources),
    ) -> Result<crate::vsm::VsmJob, RenderError> {
        let casters = caster_bounds(world, placements, particles);
        let pcf = world
            .lights
            .first()
            .and_then(|l| l.light.shadows.as_ref())
            .map_or(1, |s| s.pcf.radius());
        let footprint = match view.camera.projection {
            concordia_render_types::Projection::Perspective { fov_y, .. } => {
                crate::vsm::Footprint::PerMetre(2.0 * (fov_y / 2.0).tan() / height.get() as f32)
            }
            concordia_render_types::Projection::Orthographic { height: h, .. } => {
                crate::vsm::Footprint::Fixed(h / height.get() as f32)
            }
        };
        let (items, states) = self.caster_states((world, kinds, mesh_ids), placements);
        let locals = local_candidates(world, view, &view_proj);
        let mut input = crate::vsm::JobIn {
            settings: &self.vsm_settings,
            light_dir: dir,
            eye: eye(&view.world),
            camera: view_proj,
            footprint,
            pcf_radius: pcf,
            casters,
            view: self.current.as_ref().map_or(0, |v| v.key.id()),
            states,
            items,
            locals,
            sun: sun_casts(world),
            soft: (
                world
                    .lights
                    .first()
                    .map_or(0.0, |l| l.light.angular_radius.max(0.0)),
                if self.temporal.is_on() {
                    self.frames as u32
                } else {
                    0
                },
            ),
            blended,
            particles: particles.iter().map(|b| b.sphere()).collect(),
        };
        let mut keep = Vec::new();
        let job = crate::vsm::VsmJob::prepare(
            self.device.as_ref(),
            up,
            pipelines,
            &mut input,
            &mut self.vsm_res,
            &mut keep,
        )?;
        keep.into_iter().for_each(|b| {
            frame.keep(b);
        });
        self.stats.shadows.cache_reset = self.vsm_res.last_reset();
        self.stats.shadows.view_tables = self.vsm_res.view_tables() as u64;
        Ok(job)
    }

    /// Every shadow caster's draw, and its key and state for the VSM ledger (M4 4.7b): its world sphere (the
    /// mesh's caster box, or the posed bounds when skinned) and a hash of its mesh, material and pose.
    #[allow(clippy::type_complexity)]
    fn caster_states(
        &self,
        (world, kinds, mesh_ids): (&RenderWorld, &Kinds, &PerKind<'_, MeshId>),
        placements: &[Placement],
    ) -> (
        Vec<u32>,
        Vec<(crate::visibility::VisKey, crate::vsm::CasterInput)>,
    ) {
        use std::hash::{Hash, Hasher};
        let occurrence = occurrences(world);
        // What a kind's draws share: its mesh, whether it is redrawn every frame, and the hash's
        // start.
        let shared = kinds.each(|kind| {
            let mesh = self.assets.meshes.get(&kind.mesh)?;
            if !kind.cast_shadows {
                return None;
            }
            let mut shape = std::hash::DefaultHasher::new();
            kind.mesh.hash(&mut shape);
            kind.material.hash(&mut shape);
            Some((
                mesh,
                self.programs.redrawn_every_frame(&kind.material),
                shape,
            ))
        });
        let programs = &self.programs;
        let n = world.draws.len().min(placements.len());
        let items =
            concordia_core::wide::filter_map(n, |i| shared[i].is_some().then_some(i as u32));
        let states = concordia_core::wide::filter_map(items.len(), |k| {
            let i = items[k] as usize;
            let (d, placed, n) = (&world.draws[i], &placements[i], occurrence[i]);
            let (mesh, redrawn, shape) = shared[i].as_ref()?;
            let mut shape = shape.clone();
            crate::instance_params::hash_block(programs, d, &mut shape);
            if let Some(cloth) = &d.cloth {
                crate::cloth::hash_positions(cloth, &mut shape);
            }
            let bounds = match placed.pose {
                _ if d.cloth.is_some() => placed.bounds,
                Some(pose) => {
                    world.skins[pose]
                        .palette
                        .iter()
                        .for_each(|m| hash_matrix(m, &mut shape));
                    placed.bounds
                }
                None => mesh.caster_aabb,
            };
            let state = crate::vsm::CasterState {
                sphere: crate::vsm::caster_sphere(bounds, &placed.world),
                shape: shape.finish(),
            };
            let input = crate::vsm::CasterInput {
                state,
                skinned: placed.pose.is_some() || *redrawn,
                hint: d.mobility,
            };
            Some(((d.entity, mesh_ids[i], n), input))
        });
        (items, states)
    }

    /// Records the frame's dynamic casters in the stats and warns, once per entity, about a
    /// `Static` hint on a caster that moved or is skinned (4.7b).
    fn note_casters(&mut self, (world, kinds): (&RenderWorld, &Kinds), job: &crate::vsm::VsmJob) {
        let s = &mut self.stats.shadows;
        s.casters_dynamic = job.dynamic.len() as u64;
        s.local_lights_shadowed = job.local_lights.iter().flatten().count() as u64;
        s.local_lights_dropped = job.local_dropped as u64;
        self.shadow_notices
            .dropped(job.local_dropped, self.vsm_settings.max_local_lights);
        s.static_hint_moved = job.static_hint_moved.len() as u64;
        for (entity, mesh, _) in &job.static_hint_moved {
            if let Some(mesh) = self.mesh_ids.mesh(*mesh)
                && self.hint_warned.insert(*entity)
            {
                tracing::warn!(target: "concordia::render", %entity, mesh = %mesh, "mobility Static, but it moves: each move redraws its shadow pages; Auto or Movable is cheaper");
            }
        }
        let fixed = |k: &crate::DrawKind| {
            k.cast_shadows && k.mobility == concordia_assets::Mobility::Static
        };
        if !kinds.iter().any(fixed) {
            return;
        }
        for d in world.draws.iter().filter(|d| d.skin.is_some() && fixed(d)) {
            if self.hint_warned.insert(d.entity) {
                tracing::warn!(target: "concordia::render", entity = %d.entity, "mobility Static ignored on a skinned mesh: its shadow is redrawn every frame");
            }
        }
    }

    /// Cascades, settings and shadow maps when the first directional light casts shadows.
    #[allow(clippy::type_complexity)]
    fn prepare_shadows(
        &mut self,
        world: &RenderWorld,
        (placements, particles): (&[Placement], &[crate::sparx::shadow::CasterBounds]),
        view: &CameraView,
        aspect: f32,
        sun_dir: Vec3,
    ) -> Result<Option<(Vec<Cascade>, CascadeSettings, Vec<(Texture, u32)>)>, RenderError> {
        let Some(settings) = world.lights.first().and_then(|l| l.light.shadows.clone()) else {
            return Ok(None);
        };
        let bounds = caster_bounds(world, placements, particles);
        let cascades = fit_cascades(
            &settings,
            &view.camera.projection,
            aspect,
            &view.world,
            sun_dir,
            bounds,
        )?;
        let maps = self
            .shadow_maps
            .ensure(self.device.as_ref(), settings.resolution, cascades.len())?
            .to_vec();
        Ok(Some((cascades, settings, maps)))
    }

    /// Uploads the meshes and textures of `resolved` (what the GPU lacks) and returns its materials.
    fn load_assets(
        &mut self,
        resolved: &MemoryAssets,
        up: &mut Uploads,
    ) -> Result<BTreeMap<AssetRef, Material>, RenderError> {
        let device = self.device.as_ref();
        for (reference, data) in resolved.meshes() {
            self.gi.add_mesh(reference, data)?;
            if self.assets.meshes.contains_key(reference) {
                // Resolved again only for GI's proxy (GI turned on after the upload).
                continue;
            }
            let mesh = GpuMesh::upload(device, up, data, &reference.to_string())?;
            if mesh.joint_count > 0 {
                let bounds = concordia_anim::joint_bounds(data);
                self.assets.joint_bounds.insert(reference.clone(), bounds);
            }
            self.assets.meshes.insert(reference.clone(), mesh);
        }
        for (reference, data) in resolved.textures() {
            if self.environments.holds(reference) {
                continue;
            }
            let extra = crate::render_targets::RenderTargets::extra_usage(reference, data);
            let texture = up.texture_with(device, data, &reference.to_string(), extra)?;
            if !extra.is_empty() {
                self.render_targets.note(reference, data);
            }
            self.assets.textures.insert(
                reference.clone(),
                (texture, device.texture_index(texture)?.0),
            );
        }
        for (reference, lut) in resolved.luts() {
            let gpu = crate::post::grade::GpuLut::upload(device, up, lut, &reference.to_string())?;
            if let Some(old) = self.assets.luts.insert(reference.clone(), gpu) {
                self.retired.textures.push(old.texture);
            }
        }
        for (reference, material) in resolved.materials() {
            self.gi.add_material(reference, material);
        }
        Ok(resolved
            .materials()
            .map(|(r, m)| (r.clone(), m.clone()))
            .collect())
    }

    /// `world` with a draw for each instance of each instanced-mesh cluster the camera at
    /// `view_proj` sees or whose shadows may fall into its view (M21 21.11); clusters no view
    /// needs cost nothing per instance.
    fn expand_instances(&mut self, world: &RenderWorld, view_proj: Mat4) -> RenderWorld {
        let camera = crate::cull::Frustum::new(view_proj);
        let sun = world.lights.first().and_then(|l| {
            let reach = l.light.shadows.as_ref()?.max_distance * 2.0;
            Some((l.direction, reach))
        });
        let lamps = world
            .punctual
            .iter()
            .filter(|p| p.shadows.is_some())
            .map(|p| (p.position, p.range))
            .filter(|(c, r)| camera.sees_sphere(*c, *r, true))
            .collect();
        let views = crate::instanced::InstanceViews { camera, sun, lamps };
        let mut out = world.clone();
        let meshes = &self.assets.meshes;
        self.instances = crate::instanced::expand(
            &mut out,
            &views,
            &|r| meshes.get(r).map(|m| m.aabb),
            &|r, scale, radius| {
                self.programs
                    .offset_reach(r, scale, radius)
                    .unwrap_or(0.0)
                    .max(0.0)
            },
        );
        out
    }

    /// Logs each entity whose `Representation` is invalid once (it is drawn full).
    fn report_invalid_representations(&mut self, world: &RenderWorld, kinds: &Kinds) {
        let invalid = |k: &crate::DrawKind| {
            k.representation
                .as_ref()
                .is_some_and(|r| r.validate().is_err())
        };
        if !kinds.iter().any(invalid) {
            return;
        }
        for draw in &world.draws {
            let (Some(by), Some(representation)) = (&draw.represented_by, &draw.representation)
            else {
                continue;
            };
            if let Err(e) = representation.validate()
                && self.invalid_representations.insert(*by)
            {
                tracing::warn!(target: "concordia::render", entity = %by, error = %e, "Representation ignored; drawn in full");
            }
        }
    }

    fn report_unskinnable(&mut self, refused: &[AssetRef]) {
        for mesh in refused {
            if self.unskinnable.insert(mesh.clone()) {
                tracing::warn!(target: "concordia::render", %mesh, "skinned mesh drawn at its bind pose: it lacks joint streams, or uses joints its palette lacks");
            }
        }
    }

    /// Whether the GPU already holds the mesh, texture or environment `reference`.
    fn holds(&self, reference: &AssetRef) -> bool {
        (self.assets.meshes.contains_key(reference) && self.gi.holds_mesh(reference))
            || self.assets.textures.contains_key(reference)
            || self.assets.luts.contains_key(reference)
            || self.environments.holds(reference)
    }

    /// Instance and material blocks plus the draw order: opaque draws (by pipeline, material and
    /// mesh, the culled after the visible, then entity id), then blended draws back to front by the
    /// view depth of their bounds' center.
    /// What the visible translucent draws' materials read of the scene (M21 21.15).
    fn visible_scene_reads(
        &self,
        kinds: &Kinds,
        placements: &[Placement],
        view_proj: Mat4,
    ) -> concordia_material_graph::SceneReads {
        let none = concordia_material_graph::SceneReads::default();
        let reads = kinds.each(|k| self.programs.scene_reads(&k.material));
        if reads.answers().iter().all(|r| *r == none) {
            return none;
        }
        let frustum = crate::cull::Frustum::new(view_proj);
        let placed = placements.iter().enumerate();
        placed
            .filter(|(i, p)| reads[*i] != none && frustum.sees(&p.world, p.bounds.0, p.bounds.1))
            .fold(none, |all, (i, _)| all | reads[i])
    }

    fn instance_data(
        &self,
        (device, up): (&dyn Device, &mut Uploads),
        (world, kinds, mesh_ids): (&RenderWorld, &Kinds, &PerKind<'_, MeshId>),
        placements: &[Placement],
        (materials, view): (&BTreeMap<AssetRef, Material>, &Mat4),
        (frustum, size_cut, dynamic): (
            &crate::cull::Frustum,
            &concordia_render_types::SizeCut,
            &[bool],
        ),
        visibility: &mut crate::visibility::Visibility<crate::visibility::VisKey>,
    ) -> Result<FrameBlocks, RenderError> {
        let texture = |r: &AssetRef| self.assets.textures.get(r).map(|(_, i)| *i);
        let (mut material_bytes, indices) = self.programs.buffer(materials.keys(), &texture)?;
        let mut clusters = crate::instanced::ClusterTest::new(frustum, &world.instance_clusters);
        let surfaces = kinds.each(|k| {
            let material = &materials[&k.material];
            let state = SurfaceState::of(material);
            (
                indices[&k.material],
                state,
                CasterKind::of_material(material),
            )
        });
        let large = |p: &Placement| crate::cull::large_enough(size_cut, &p.world, p.bounds);
        let placed = |item: usize, visible: bool| DrawOrder {
            item,
            material: surfaces[item].0,
            state: surfaces[item].1,
            caster: surfaces[item].2,
            visible,
            meshlet_row: None,
        };
        let mut order: Vec<DrawOrder> = match world.instance_clusters.is_empty() {
            true => concordia_core::wide::collect(world.draws.len(), |item| {
                let p = &placements[item];
                placed(
                    item,
                    frustum.sees(&p.world, p.bounds.0, p.bounds.1) && large(p),
                )
            }),
            false => {
                let draws = world.draws.iter().zip(placements).enumerate();
                draws
                    .map(|(item, (d, p))| {
                        placed(item, clusters.sees(d, &p.world, p.bounds) && large(p))
                    })
                    .collect()
            }
        };
        let depth = |d: &DrawOrder| {
            let placed = &placements[d.item];
            let (lo, hi) = placed.bounds;
            view.transform_point3(placed.world.transform_point3((lo + hi) / 2.0))
                .z
        };
        let places = kinds.each(|k| &k.mesh).ranked();
        concordia_core::wide::sort_by(&mut order, |a, b| {
            match (a.state.blended(), b.state.blended()) {
                // Opaque: those with their own depth state last (untested ones draw over the rest,
                // unwritten ones aren't painted over by what is behind them), grouped by pipeline,
                // material and mesh (so repeats instance), culled last (so the visible ones stay one
                // run), then entity.
                (false, false) => {
                    let key = |d: &DrawOrder| {
                        (
                            !d.state.prepass(),
                            // Back-face culled first, as before the cull mode joined the key.
                            d.state.cull != concordia_rhi::CullMode::Back,
                            d.state,
                            d.material,
                            places[d.item],
                            !d.visible,
                            d.item,
                        )
                    };
                    key(a).cmp(&key(b))
                }
                (true, true) => depth(a).total_cmp(&depth(b)).then(a.item.cmp(&b.item)),
                (x, y) => x.cmp(&y),
            }
        });
        let meshes = self.assign_mesh_rows(kinds, placements, &mut order);
        let bases = self.visibility_bases((world, mesh_ids), &order, visibility);
        let blocks = crate::instance_params::append_blocks(
            &kinds.each(|k| self.programs.per_instance(&k.material)),
            order.iter().map(|d| (d.item, &world.draws[d.item])),
            &mut material_bytes,
        );
        let motion = &self.motion;
        let row = |i: usize| {
            let d = &order[i];
            let placed = &placements[d.item];
            let draw = &world.draws[d.item];
            let mut skin = placed.skin;
            skin[2] = lod_code(draw.sim_lod, draw.instanced)
                | if draw.receives_decals { 0 } else { NO_DECALS };
            skin[3] = d.meshlet_row.map_or(0, |row| row + 1);
            let color = draw.instance.map(|i| i.color.into());
            crate::frame::InstanceRow {
                model: placed.world,
                previous: motion.previous_world(d.item, motion_key(draw), &placed.world),
                skin,
                motion: [
                    placed.prev_first,
                    bases[i],
                    u32::from(dynamic[d.item]) | blocks[i],
                    concordia_material_graph::noise::object_random(draw_seed(draw)).to_bits(),
                ],
                color: color.unwrap_or(concordia_core::math::Vec4::ONE),
            }
            .bytes()
        };
        let bytes = order.len() * crate::frame::INSTANCE_BYTES;
        let instances = up.buffer_filled(device, bytes, "instances", &mut |rows| {
            concordia_core::wide::set(rows.as_chunks_mut().0, row);
        })?;
        Ok(FrameBlocks {
            instances,
            materials: material_bytes,
            meshes,
            order,
            rows: indices,
        })
    }

    /// Each draw's visibility base (0 off the meshlet path): the run its key (entity, mesh,
    /// occurrence) holds in `visibility`, whose other keys are pruned.
    fn visibility_bases(
        &self,
        (world, mesh_ids): (&RenderWorld, &PerKind<'_, MeshId>),
        order: &[DrawOrder],
        visibility: &mut crate::visibility::Visibility<crate::visibility::VisKey>,
    ) -> Vec<u32> {
        if order.iter().all(|d| d.meshlet_row.is_none()) {
            visibility.assign(&[]);
            return vec![0; order.len()];
        }
        let occurrence = occurrences(world);
        let mut at = Vec::new();
        let mut wanted = Vec::new();
        for (i, d) in order.iter().enumerate() {
            let draw = &world.draws[d.item];
            let meshlets = self.assets.meshes[&draw.mesh].meshlets;
            if let (Some(_), Some((_, info))) = (d.meshlet_row, meshlets) {
                let key = (draw.entity, mesh_ids[d.item], occurrence[d.item]);
                wanted.push((key, info.meshlets));
                at.push(i);
            }
        }
        let mut bases = vec![0; order.len()];
        for (i, base) in at.into_iter().zip(visibility.assign(&wanted)) {
            bases[i] = base;
        }
        bases
    }

    /// True if the frame splits for two-pass occlusion: the test is on, something takes the
    /// meshlet path, the HZB can come from the depth (single-sample, or resolved with min), and
    /// the occlusion test takes the projection.
    /// The surface cache's captures this frame (M9 9.3b), when the GI technique keeps a cache:
    /// each planned card's instance drawn with the capture pipeline and the card's frame block.
    fn capture_pass(
        &mut self,
        device: &dyn Device,
        params: &FrameParams<'_>,
        (jobs, sources): (
            Vec<crate::gi::photon::surface_cache::CardJob>,
            &BTreeMap<usize, CaptureSource>,
        ),
        up: &mut Uploads,
        frame: &mut FrameResources,
    ) -> Result<Option<crate::gi::photon::capture::CapturePass>, RenderError> {
        use crate::gi::photon::{capture, surface_cache::CacheTarget};
        let Some(cache) = self.gi.surface_cache() else {
            return Ok(None);
        };
        let light = cache.take_lighting();
        let gathers = cache.take_gathers();
        let view = cache.take_view();
        if jobs.is_empty() && light.is_none() && gathers.is_empty() && view.is_none() {
            return Ok(None);
        }
        let textures = [
            CacheTarget::Albedo,
            CacheTarget::Normal,
            CacheTarget::Emission,
            CacheTarget::Radiance,
        ]
        .map(|t| cache.texture(t));
        let side = NonZeroU32::new(cache.side()).unwrap_or(NonZeroU32::MIN);
        let first_use = !jobs.is_empty() && cache.take_first_use();
        let mut draws = Vec::with_capacity(jobs.len());
        for job in jobs {
            let Some(source) = sources.get(&job.item) else {
                continue;
            };
            let block = frame_block(&FrameParams {
                view_proj: job.view_proj,
                view: job.view,
                projection: job.view_proj * job.view.inverse(),
                eye: job.eye,
                size: (job.rect.width, job.rect.height),
                view_mode: 0,
                prev_view_proj: job.view_proj,
                jitter: [0.0; 2],
                hzb: None,
                // Fog is a view effect: cards capture surfaces as they are.
                fog: None,
                volume_light: None,
                height_fog: [Vec4::ZERO; 6],
                // Scene reads are the camera's (M21 21.15).
                scene: Default::default(),
                decals: None,
                ..*params
            });
            let buffer = frame.keep(up.buffer(device, &block, "card frame")?);
            let push = DrawPush {
                frame: device.buffer_index(buffer)?.0,
                ..source.push
            };
            draws.push(capture::CaptureDraw {
                pipeline: self.pipelines.card_capture(
                    device,
                    source.cull,
                    source.shape.as_ref(),
                )?,
                push: push.bytes(),
                vertices: source.vertices,
                rect: job.rect,
            });
        }
        Ok(Some(capture::CapturePass {
            draws,
            clear: self.pipelines.card_clear(device)?,
            textures,
            side,
            first_use,
            light,
            gathers,
            view,
        }))
    }

    /// The GI technique's reflections of `lobe`, read back, and their size (Photon's tests).
    #[cfg(test)]
    pub(crate) fn read_screen_reflection(
        &self,
        lobe: crate::gi::photon::gather::ReflectionLobe,
    ) -> Option<crate::gi::photon::gather::GatherImage> {
        let (texture, (w, h)) = self.gi.screen_reflection(lobe)?;
        let format = crate::gi::photon::gather::GATHER;
        crate::gi::photon::surface_cache::read_rgba(self.device.as_ref(), texture, (w, h), format)
            .ok()
            .map(|texels| (texels, (w, h)))
    }

    /// The GI technique's screen-space irradiance, read back, and its size (Photon's tests).
    #[cfg(test)]
    pub(crate) fn read_screen_gi(&self) -> Option<crate::gi::photon::gather::GatherImage> {
        let (texture, (w, h)) = self.gi.screen_gi()?;
        let format = crate::gi::photon::gather::GATHER;
        crate::gi::photon::surface_cache::read_rgba(self.device.as_ref(), texture, (w, h), format)
            .ok()
            .map(|texels| (texels, (w, h)))
    }

    /// The technique's surface cache (the capture tests).
    #[cfg(test)]
    pub(crate) fn surface_cache(
        &mut self,
    ) -> Option<&mut crate::gi::photon::surface_cache::SurfaceCache> {
        self.gi.surface_cache()
    }

    /// Records the frame's shadow technique in the stats (page counts arrive with the readback),
    /// and the local lights the CSM fallback leaves unshadowed (counted, and logged once; S2).
    fn note_shadows(&mut self, world: &RenderWorld, vsm_on: bool) {
        use crate::vsm::ShadowTechnique;
        let s = &mut self.stats.shadows;
        s.requested = self.shadow_technique;
        s.technique = match vsm_on {
            true => ShadowTechnique::vsm,
            false => ShadowTechnique::csm,
        };
        s.reason = match (self.shadow_technique, self.pipelines.vsm_supported()) {
            (ShadowTechnique::vsm, false) => crate::vsm::supported(self.device.caps())
                .err()
                .map(str::to_owned),
            _ => None,
        };
        let (pool, levels) = match vsm_on {
            true => (
                self.vsm_settings.pool_pages,
                u32::from(self.vsm_settings.levels),
            ),
            false => (0, 0),
        };
        (s.pool_pages, s.levels) = (pool, levels);
        s.cache = vsm_on && self.vsm_settings.cache;
        if !vsm_on {
            *s = crate::vsm::ShadowStats {
                requested: s.requested,
                technique: s.technique,
                reason: s.reason.take(),
                ..Default::default()
            };
        }
        if let Some(reason) = s.reason.clone() {
            let lights = crate::vsm::shadowed_local_lights(&world.punctual);
            s.local_lights_unshadowed_by_fallback = lights.len() as u64;
            self.shadow_notices.fallback(&reason, &lights);
        }
    }

    /// Whether this frame draws the sun's shadows with virtual shadow maps: asked for, the device
    /// can run them, and the first directional light casts shadows.
    /// The prepass's normals draws into `texture` (and its lobes target, if any; M9 9.7c): the
    /// opaque M1 `draws` and the meshlet job's forward buckets, each on its route's normals
    /// pipeline (M9 9.0b4), running its shader graph's mask, normals and roughness (ADR-0386).
    fn prepass_normals(
        &mut self,
        device: &dyn Device,
        (texture, lobes): (Texture, Option<Texture>),
        draws: &[crate::forward_pass::Draw],
        meshlets: Option<&crate::meshlet_pass::MeshletJob>,
    ) -> Result<crate::forward_pass::PrepassNormals, RenderError> {
        let with_lobes = lobes.is_some();
        // Mesh particles (their own command) stay out: their pipeline pulls from the pools.
        let m1 = draws
            .iter()
            .filter(|d| !d.blend && d.command.is_none())
            .map(|d| {
                let pipeline =
                    self.normals_pipeline(device, Geometry::Mesh, with_lobes, d.pipeline)?;
                Ok(crate::forward_pass::Draw {
                    pipeline,
                    ..d.clone()
                })
            })
            .collect::<Result<_, RenderError>>()?;
        let (early, late) = match meshlets {
            Some(m) => {
                let geometry = Geometry::of(m.route);
                let mut on_normals = |buckets: &[crate::meshlet_pass::BucketDraw]| {
                    buckets
                        .iter()
                        .map(|b| {
                            let p =
                                self.normals_pipeline(device, geometry, with_lobes, b.pipeline)?;
                            Ok(b.on(p))
                        })
                        .collect::<Result<Vec<_>, RenderError>>()
                };
                (on_normals(&m.forward)?, on_normals(&m.forward_late)?)
            }
            None => (Vec::new(), Vec::new()),
        };
        Ok(crate::forward_pass::PrepassNormals {
            texture,
            lobes,
            draws: m1,
            early,
            late,
        })
    }

    /// The prepass normals pipeline for a draw on forward pipeline `forward`: specialized to the
    /// part of its shader graph the target reads, if any.
    fn normals_pipeline(
        &mut self,
        device: &dyn Device,
        geometry: Geometry,
        lobes: bool,
        forward: Pipeline,
    ) -> Result<Pipeline, RenderError> {
        let shader = self
            .pipelines
            .shape_of(forward)
            .and_then(|s| s.pass(crate::shape::PassDrives::Normals));
        self.pipelines
            .prepass_normals(device, geometry, lobes, shader.as_ref())
    }

    /// This frame's froxel volume: the world's first `Fog` with any density, unless `[render.fog]`
    /// is off (M9 9.8a2), and the lighting volume (M9 9.8b1) where GI gives a radiance cache table
    /// and there is fog or a `translucent` draw to light.
    fn prepare_fog(
        &mut self,
        world: &RenderWorld,
        (device, view_m): (&dyn Device, &Mat4),
        (view, aspect): (&CameraView, f32),
        (radiance, translucent, media): (Option<u32>, bool, Vec<crate::fog::MediaVolume>),
        up: &mut Uploads,
    ) -> Result<Option<crate::fog::FogFrame>, RenderError> {
        let fog =
            concordia_render_types::volumetric_fog(world.fog.as_ref(), world.height_fog.as_ref())
                .filter(|f| f.density > 0.0 && self.fog_settings.enabled);
        let cache = radiance.filter(|_| fog.is_some() || !media.is_empty() || translucent);
        if fog.is_none() && cache.is_none() && media.is_empty() {
            return Ok(None);
        }
        let proj = view.camera.projection.matrix(aspect)?;
        let ortho = matches!(
            view.camera.projection,
            concordia_render_types::Projection::Orthographic { .. }
        );
        let camera = crate::fog::FroxelCamera::new(view_m, &proj, ortho);
        let settings = self.fog_settings.for_world(world.height_fog.as_ref());
        self.fog.prepare(
            (device, self.pipelines.compiler()),
            up,
            &settings,
            crate::fog::VolumeJob { fog, cache, media },
            &camera,
        )
    }

    /// The frame's fog volumes (M21 21.17): per placed volume of a fog-domain material, its
    /// kernel and block (kept by `frame`). None with fog off; a volume of another domain's
    /// material, or an invalid one, is skipped with a warning.
    fn fog_media(
        &mut self,
        world: &RenderWorld,
        device: &dyn Device,
        (materials, rows): (&BTreeMap<AssetRef, Material>, &BTreeMap<AssetRef, u32>),
        (up, frame): (&mut Uploads, &mut FrameResources),
    ) -> Result<Vec<crate::fog::MediaVolume>, RenderError> {
        if !self.fog_settings.enabled || device.caps().max_texture_3d == 0 {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for v in &world.fog_volumes {
            let reference = &v.volume.material;
            let fog_domain = materials
                .get(reference)
                .is_some_and(|m| m.domain == concordia_assets::MaterialDomain::Fog);
            let placement = concordia_render_types::FogVolumePlacement::new(v.world, &v.volume);
            let (Some(placement), Some(program), Some(&row), true) = (
                placement,
                self.programs.program(reference),
                rows.get(reference),
                fog_domain,
            ) else {
                tracing::warn!(target: "concordia::render", entity = ?v.entity, material = %reference, "fog volume skipped: invalid, or its material is not in the Fog domain");
                continue;
            };
            let shader = self.programs.shape(reference).and_then(|s| s.shader());
            let kernel = crate::fog::media_kernel(device, &mut self.pipelines, program, shader)?;
            let bytes = crate::fog::volume_rows(&placement, program, row, self.fog_settings.grid);
            let buffer = frame.keep(up.buffer(device, &bytes, "fog volume")?);
            out.push(crate::fog::MediaVolume {
                kernel,
                rows: device.buffer_index(buffer)?.0,
            });
        }
        Ok(out)
    }

    fn vsm_runs(&self, world: &RenderWorld) -> bool {
        self.shadow_technique == crate::vsm::ShadowTechnique::vsm
            && self.pipelines.vsm_supported()
            && (sun_casts(world) || world.punctual.iter().any(|l| l.shadows.is_some()))
    }

    fn splits(&self, samples: SampleCount, meshlets: bool, proj: Mat4) -> bool {
        let depth = samples == SampleCount::X1 || self.device.caps().depth_resolve_min;
        self.culling.occlusion
            && meshlets
            && depth
            && crate::cull::SphereProjection::new(proj).is_some()
    }

    /// Gives each draw taking the meshlet path its mesh's row, and returns the mesh table.
    fn assign_mesh_rows(
        &self,
        kinds: &Kinds,
        placements: &[Placement],
        order: &mut [DrawOrder],
    ) -> Vec<u8> {
        let mut rows: BTreeMap<&AssetRef, u32> = BTreeMap::new();
        let mut table = Vec::new();
        let asked = kinds.each(|k| {
            let displaced = self.programs.displacement(&k.material).is_some()
                || self.programs.offsets_depth(&k.material);
            (&k.mesh, &self.assets.meshes[&k.mesh], displaced)
        });
        for d in order.iter_mut() {
            let (reference, mesh, displaced) = asked[d.item];
            let skinned = placements[d.item].pose.is_some() || mesh.joint_count > 0;
            let info = mesh.meshlets.map(|(_, info)| info);
            // The meshlet path draws opaque, prepassed surfaces only, whose vertices stay where
            // the mesh has them and whose depth is the rasterizer's (a World Position Offset or
            // a Pixel Depth Offset draws on the M1 path, M21 21.13, 21.71).
            let excluded = !d.state.prepass() || displaced;
            if !crate::meshlet::takes_path(self.meshlets, info, skinned, excluded) {
                continue;
            }
            let next = rows.len() as u32;
            let row = *rows.entry(reference).or_insert_with(|| {
                let (blob, info) = mesh.meshlets.unwrap_or_default();
                let streams = crate::meshlet::Streams {
                    positions: mesh.positions,
                    normals: mesh.normals,
                    tangents: mesh.tangents,
                    uvs: mesh.uvs,
                    uv1s: mesh.uv1s,
                    colors: mesh.colors,
                };
                crate::frame::push_rows_u32(
                    &mut table,
                    &crate::meshlet::mesh_row(blob, streams, info, mesh.aabb),
                );
                next
            });
            d.meshlet_row = Some(row);
        }
        table
    }

    /// Builds the frame graph, places transients, records, then reads back or presents.
    fn execute(
        &mut self,
        view: &CameraView,
        plan: FramePlan<'_>,
        frame: &mut FrameResources,
    ) -> Result<(Option<Image>, Overflow), RenderError> {
        let FramePlan {
            target_draws,
            post_draws,
            draws,
            cull,
            hzb,
            hzb_view,
            meshlets,
            samples,
            size,
            scene,
            temporal,
            dof,
            motion_blur,
            cluster: job,
            shadow,
            prepass,
            vsm,
            vsm_draws,
            vsm_drawn,
            gi,
            fog,
            capture,
            sky,
            output,
            uploads,
            overlay,
            grid,
            tonemap: tonemap_mode,
            bloom,
            grading,
            lens,
            ui,
            cloth,
            particles,
            particle_shadows,
            scene_depth,
            scene_color,
            metering,
        } = plan;
        let job = &job;
        let device = self.device.clone();
        let device = device.as_ref();
        let (w, h) = (size.0.get(), size.1.get());
        let clusters = job.grid.len() as u64;
        // Lights' dropped counts, then decals' (M21 21.18).
        let overflow_words = clusters * (1 + u64::from(job.decals.is_some()));
        let overflow_rb = frame.keep(self.recycle.buffer(
            device,
            &BufferDesc {
                size: NonZeroU64::new(overflow_words * 4).unwrap_or(NonZeroU64::MIN),
                usage: BufferUsage::COPY_DST,
                memory: MemoryLocation::Readback,
                label: "cluster overflow".into(),
            },
        )?);
        let (texture, format, final_layout) = match output {
            Output::Readback => {
                let usage = TextureUsage::RENDER_TARGET | TextureUsage::COPY_SRC;
                (
                    frame.texture(device.create_texture(&desc(
                        size,
                        OUTPUT,
                        SampleCount::X1,
                        usage,
                        "output",
                    ))?),
                    OUTPUT,
                    Layout::CopySrc,
                )
            }
            Output::Surface {
                texture, format, ..
            } => (texture, format, Layout::Present),
            Output::Offscreen => (
                frame.texture(device.create_texture(&desc(
                    size,
                    OUTPUT,
                    SampleCount::X1,
                    TextureUsage::RENDER_TARGET,
                    "output",
                ))?),
                OUTPUT,
                Layout::ColorAttachment,
            ),
        };
        let mut graph = RenderGraph::new();
        let out = graph.import_texture(
            "output",
            texture,
            desc(
                size,
                format,
                SampleCount::X1,
                TextureUsage::RENDER_TARGET,
                "output",
            ),
            Layout::Undefined,
            Some(final_layout),
        );
        crate::cloth::add_pass(&mut graph, cloth);
        if let Some(m) = &meshlets {
            m.add_pass(&mut graph);
        }
        let (shadow_maps, cascade_layers) = shadow
            .map(|s| add_shadow_passes(&mut graph, s))
            .unwrap_or_default();
        let mut split = hzb.map(|hzb| crate::forward_pass::Split {
            hzb,
            pipeline: self.pipelines.hzb(),
            device: self.device.clone(),
            view: hzb_view,
        });
        let vsm_counts = vsm.as_ref().map(|job| {
            let codes = vsm_draws
                .as_ref()
                .and_then(|d| d.cull.as_ref().map(|m| (m.codes, d.entries)));
            let mut totals: Vec<Buffer> = vsm_draws.as_ref().map_or_else(Vec::new, |d| {
                d.layers.iter().flat_map(|l| l.totals()).collect()
            });
            // The particles' pairs count as page draws too (M10 10.3b).
            if let Some(crate::sparx::shadow::ParticleShadows::Pages(p)) = &particle_shadows {
                totals.push(p.bins.totals);
            }
            (job.work.counts, codes, totals, vsm_drawn)
        });
        let mut sampled = shadow_maps;
        let mut prepass_normals = None;
        let mut prepass_depth = None;
        let mut prepass_lobes = None;
        let mut scene_depth_read = None;
        let over = match prepass {
            Some(p) => {
                let (prepass_targets, over) = crate::forward_pass::add_prepass(
                    &mut graph,
                    scene,
                    p,
                    split.take(),
                    meshlets.as_ref(),
                );
                let depths = prepass_targets.marking_depths();
                if scene_depth {
                    sampled.push(prepass_targets.depth);
                    scene_depth_read = Some(prepass_targets.depth);
                }
                prepass_normals = prepass_targets.normals;
                prepass_depth = Some(prepass_targets.depth);
                prepass_lobes = prepass_targets.lobes;
                // The `prepass_normals` view reads the target in the forward pass.
                sampled.extend(prepass_normals);
                if let Some(job) = &vsm {
                    let size = [scene.0.get(), scene.1.get()];
                    crate::vsm::add_page_passes(
                        &mut graph,
                        job,
                        (depths, size),
                        self.device.clone(),
                    );
                }
                if let Some(draws) = vsm_draws {
                    crate::vsm::add_render_pass(&mut graph, draws);
                }
                over
            }
            None => None,
        };
        for (name, commands) in gi.into_iter().flatten() {
            graph.add_pass_recorded(
                name,
                |p| p.side_effect(),
                Some(Box::new(move |ctx: &mut PassContext<'_>| {
                    ctx.commands.commands.extend(commands.iter().cloned());
                    Ok(())
                })),
            );
        }
        if let Some((simulate, sort)) = particles {
            // After the prepass: the `scene_depth` interface reads this frame's depth.
            crate::sparx::effects::add_passes(&mut graph, (simulate, sort), scene_depth_read);
        }
        // This frame's particles in the transmittance layers, before fog and surfaces read them.
        if let Some(casters) = particle_shadows {
            casters.add_passes(&mut graph, &cascade_layers);
        }
        // Fog lights its froxels through this frame's shadows, before the forward pass applies it.
        if let Some((fog, frame_index)) = fog {
            let read = fog.add_passes(&mut graph, frame_index, &sampled);
            sampled.extend(read);
        }
        // After GI's passes, so lighting sees this frame's scene (M9 9.4a).
        if let Some(capture) = capture {
            let prepass = prepass_normals.map(|n| (n, prepass_lobes));
            let names = crate::gi::photon::capture::add_capture(&mut graph, capture, prepass);
            self.gi.note_passes(&names);
        }
        // Min keeps the farthest sample; without it (lavapipe) sample zero is every device's.
        let depth_filter = match self.device.caps().depth_resolve_min {
            true => DepthResolve::Min,
            false => DepthResolve::SampleZero,
        };
        // The scene colour copy translucent materials read (M21 21.15).
        let scene_color = scene_color.map(|texture| {
            graph.import_texture(
                "scene_color",
                texture,
                desc(
                    scene,
                    crate::pipelines::HDR,
                    SampleCount::X1,
                    crate::forward_pass::SCENE_COLOR_USAGE,
                    "scene_color",
                ),
                Layout::Undefined,
                None,
            )
        });
        let targets = add_forward(
            &mut graph,
            view,
            (draws, meshlets),
            (samples, scene, depth_filter),
            &sampled,
            (sky, grid, over),
            (
                split,
                (temporal.is_some(), dof.is_some() || motion_blur.is_some()),
                self.replays_draws(),
                scene_color,
            ),
        );
        // Depth of field before the resolve, so TAA smooths its gather (ADR-0343).
        let lit = match (&dof, targets.sampled_depth) {
            (Some(job), Some(depth)) => crate::post::dof::add_passes(
                &mut graph,
                self.device.clone(),
                job,
                (targets.hdr, depth),
                scene,
            ),
            _ => targets.hdr,
        };
        let hdr = match &temporal {
            Some(job) => self.add_temporal(&mut graph, &targets, lit, job)?,
            None => lit,
        };
        // The post stack's input: motion blur (M16 16.5, ADR-0344) after the resolve, before
        // bloom, so bloom blooms the blurred image.
        let post_input = match (&motion_blur, targets.sampled_depth) {
            (Some(job), Some(depth)) => crate::post::motion_blur::add_passes(
                &mut graph,
                self.device.clone(),
                job,
                (hdr, depth, targets.motion),
                (size, scene),
            ),
            _ => hdr,
        };
        // Post-process materials (M21 21.61; Unreal's Before Tonemapping blendables), in order;
        // After Tonemapping ones (M21 21.86) run between the tone mapper and the UI.
        let (after_tonemapping, before): (Vec<_>, Vec<_>) = post_draws
            .into_iter()
            .partition(crate::render_targets::PostDraw::after_tonemapping);
        let post_input = add_post_passes(&mut graph, &self.device, post_input, before);
        let bloom = match bloom {
            Some((settings, shown)) => self
                .add_bloom(&mut graph, frame, post_input, size, settings)?
                .map(|b| (b, shown)),
            None => None,
        };
        let grade = match &grading {
            Some(g) => Some(self.grade_buffer(device, frame, g)?),
            None => None,
        };
        let shown_bloom = bloom.as_ref().map(|(_, shown)| *shown);
        let bloom = bloom.map(|(b, _)| b);
        // Metering reads the resolved image before motion blur and bloom (ADR-0341, ADR-0344).
        if let Some(metering) = metering {
            self.add_metering(&mut graph, (hdr, (w, h)), metering, frame)?;
        }
        let lens = match &lens {
            Some(l) => Some(self.lens_constants(l, bloom.is_some())?),
            None => None,
        };
        let features = TonemapFeatures::default()
            .with(
                TonemapFeatures::BLOOM,
                shown_bloom == Some(crate::bloom::BloomOutput::Composite),
            )
            .with(
                TonemapFeatures::BLOOM_VIEW,
                shown_bloom == Some(crate::bloom::BloomOutput::Alone),
            )
            .with(TonemapFeatures::LENS, lens.is_some())
            .with(
                TonemapFeatures::GRADE,
                grading.as_ref().is_some_and(|g| g.grades()),
            )
            .with(
                TonemapFeatures::LUT,
                grading.as_ref().is_some_and(|g| g.applied_lut().is_some()),
            )
            .with(
                TonemapFeatures::ADJUST,
                grading.as_ref().is_some_and(|g| g.display.adjusts()),
            );
        let overlay = match overlay.is_empty() {
            true => None,
            false => Some(self.overlay_draw(device, frame, &overlay, format, size)?),
        };
        let mode = crate::components::tonemap_shader_mode(tonemap_mode);
        let encoded_ui = ui.as_ref().is_some_and(UiPrepared::blends_encoded);
        match after_tonemapping.is_empty() && !encoded_ui {
            true => {
                let tonemap = self.pipelines.tonemap(device, format, features)?;
                let ui = self.ui_draw(device, ui.as_ref(), format, (w, h))?;
                add_tonemap(
                    &mut graph,
                    (post_input, bloom, grade, lens),
                    out,
                    (tonemap, ui, overlay),
                    mode,
                    self.device.clone(),
                );
            }
            false => {
                // The tone mapper writes display-encoded colour for after-tonemapping materials
                // (M21 21.86) and an sRGB-space UI (M21 21.96) to read and blend; a plain pass
                // decodes it into the output, under a linear-space UI. Without materials the
                // canvas is 8-bit UNORM, as Godot's non-HDR 2D canvas is.
                let canvas = match after_tonemapping.is_empty() {
                    true => concordia_rhi::Format::Rgba8Unorm,
                    false => crate::pipelines::HDR,
                };
                let mut desc = graph.texture_desc(post_input).clone();
                let size = graph.texture_desc(out);
                debug_assert_eq!(
                    (desc.width, desc.height),
                    (size.width, size.height),
                    "the tone mapper reads the image at the output's pixels"
                );
                desc.format = canvas;
                desc.usage =
                    TextureUsage::RENDER_TARGET | TextureUsage::SAMPLED | TextureUsage::BINDLESS;
                desc.label = "tonemapped".into();
                let encoded = graph.create_texture(desc);
                let encoded_tonemap = self.pipelines.tonemap(device, canvas, features)?;
                add_tonemap(
                    &mut graph,
                    (post_input, bloom, grade, lens),
                    encoded,
                    (encoded_tonemap, None, None),
                    mode | TONEMAP_ENCODED,
                    self.device.clone(),
                );
                let shown = add_post_passes(&mut graph, &self.device, encoded, after_tonemapping);
                let (linear_ui, encoded_ui) = match encoded_ui {
                    true => (None, ui),
                    false => (ui, None),
                };
                let shown_format = graph.texture_desc(shown).format;
                if let Some(u) = self.ui_draw(device, encoded_ui.as_ref(), shown_format, (w, h))? {
                    add_ui_pass(&mut graph, shown, u);
                }
                let plain = self
                    .pipelines
                    .tonemap(device, format, TonemapFeatures::default())?;
                let ui = self.ui_draw(device, linear_ui.as_ref(), format, (w, h))?;
                add_tonemap(
                    &mut graph,
                    (shown, None, None, None),
                    out,
                    (plain, ui, overlay),
                    TONEMAP_DECODE,
                    self.device.clone(),
                );
            }
        }
        let readback = match output {
            Output::Readback => Some(add_readback(
                &mut graph,
                ("readback", out),
                frame,
                device,
                size,
                &self.recycle,
            )?),
            Output::Surface { .. } | Output::Offscreen => None,
        };
        let prepass_readback = match (output, self.prepass_readback, prepass_normals) {
            (Output::Readback, true, Some(normals)) => {
                let mut read = |name, texture| {
                    add_readback(
                        &mut graph,
                        (name, texture),
                        frame,
                        device,
                        scene,
                        &self.recycle,
                    )
                };
                let normals = read("prepass readback", normals)?;
                let depth = prepass_depth
                    .map(|d| read("prepass depth readback", d))
                    .transpose()?;
                Some((normals, depth))
            }
            _ => None,
        };
        let motion_readback = match (output, self.motion_readback) {
            (Output::Readback, true) => Some(add_readback(
                &mut graph,
                ("motion readback", targets.motion),
                frame,
                device,
                scene,
                &self.recycle,
            )?),
            _ => None,
        };
        let compiled =
            graph.compile(&|d: &TextureDesc| device.texture_heap_footprint(d).unwrap_or((0, 1)))?;
        self.stats.passes = compiled
            .pass_names()
            .iter()
            .map(|&n| n.to_owned())
            .collect();
        self.stats.gi = self.gi.stats().clone();
        let transients = frame.place(device, &graph, &compiled, &mut self.recycle)?;
        let mut list = uploads;
        list.label = "frame".into();
        crate::render_targets::record(&mut list, target_draws);
        // Fragments and the fog's froxels (compute; M9 9.8a2) read the light clusters.
        let fragment_read = Access {
            stages: Stages::FRAGMENT | Stages::COMPUTE,
            access: AccessFlags::SHADER_READ,
            layout: Layout::General,
        };
        let mut timer = self.pass_timer();
        if let Some(t) = &mut timer {
            t.begin(&mut list, "lights.cluster");
        }
        self.culler.record(
            &mut list,
            job.buffers,
            job.grid,
            job.light_count,
            fragment_read,
        );
        if let Some((decals, count)) = job.decals {
            self.culler
                .record(&mut list, decals, job.grid, count, fragment_read);
        }
        match &mut timer {
            Some(t) => {
                t.end(&mut list);
                compiled.execute_timed(&graph, &transients, &mut list, t)?;
            }
            None => compiled.execute(&graph, &transients, &mut list)?,
        }
        // The statistics' copies to the CPU are GPU work too (megabytes of cull codes on a large
        // scene): timed as a pass of their own, so they show rather than hide in the frame (M8 8.13).
        if let Some(t) = &mut timer {
            t.begin(&mut list, "stats.readback");
        }
        list.push(Command::CopyBuffer {
            src: job.buffers.counts,
            src_offset: clusters * 4,
            dst: overflow_rb,
            dst_offset: 0,
            size: clusters * 4,
        });
        if let Some((decals, _)) = job.decals {
            list.push(Command::CopyBuffer {
                src: decals.counts,
                src_offset: clusters * 4,
                dst: overflow_rb,
                dst_offset: clusters * 4,
                size: clusters * 4,
            });
        }
        let tally_pipelines = self.pipelines.cull();
        let index = |b: Buffer| device.buffer_index(b).map(|i| i.0);
        let vsm_readback = match vsm_counts {
            Some((counts, codes, totals, drawn_out)) => {
                let readback = |bytes: u64, label: &str| {
                    self.recycle.buffer(
                        device,
                        &BufferDesc {
                            size: NonZeroU64::new(bytes).unwrap_or(NonZeroU64::MIN),
                            usage: BufferUsage::COPY_DST,
                            memory: MemoryLocation::Readback,
                            label: label.into(),
                        },
                    )
                };
                let counts_rb = frame.keep(readback(
                    u64::from(crate::vsm::COUNT_WORDS) * 4,
                    "vsm counts",
                )?);
                list.push(Command::CopyBuffer {
                    src: counts,
                    src_offset: 0,
                    dst: counts_rb,
                    dst_offset: 0,
                    size: u64::from(crate::vsm::COUNT_WORDS) * 4,
                });
                let drawn = match (codes, drawn_out) {
                    (Some((src, entries)), Some(out)) => {
                        for c in crate::cull_stats::drawn_commands(
                            tally_pipelines.count_drawn,
                            index(src)?,
                            entries,
                            index(out)?,
                        ) {
                            list.push(c);
                        }
                        list.push(crate::scan::compute_barrier(&[out]));
                        let rb = frame.keep(readback(4, "vsm drawn")?);
                        list.push(Command::CopyBuffer {
                            src: out,
                            src_offset: 0,
                            dst: rb,
                            dst_offset: 0,
                            size: 4,
                        });
                        Some(rb)
                    }
                    _ => None,
                };
                let mut pair_totals = Vec::with_capacity(totals.len());
                for src in totals {
                    let rb = frame.keep(readback(8, "vsm pair totals")?);
                    list.push(Command::CopyBuffer {
                        src,
                        src_offset: 0,
                        dst: rb,
                        dst_offset: 0,
                        size: 8,
                    });
                    pair_totals.push(rb);
                }
                Some(crate::vsm::VsmReadback {
                    counts: counts_rb,
                    drawn,
                    totals: pair_totals,
                    room: self.vsm_room,
                })
            }
            None => None,
        };
        let cull = match cull {
            Some((codes, layout, cpu, job)) => {
                let readback = |bytes: u64, label: &str| {
                    self.recycle.buffer(
                        device,
                        &BufferDesc {
                            size: NonZeroU64::new(bytes).unwrap_or(NonZeroU64::MIN),
                            usage: BufferUsage::COPY_DST,
                            memory: MemoryLocation::Readback,
                            label: label.into(),
                        },
                    )
                };
                let counts = match job {
                    Some(job) => {
                        for c in crate::cull_stats::tally_commands(
                            tally_pipelines.tally,
                            (index(codes)?, index(job.spans)?),
                            layout.spans.len() as u32,
                            index(job.out)?,
                        ) {
                            list.push(c);
                        }
                        list.push(crate::scan::compute_barrier(&[job.out]));
                        let bytes = u64::from(crate::cull_stats::TALLY_WORDS) * 4;
                        let rb = frame.keep(readback(bytes, "cull tally")?);
                        list.push(Command::CopyBuffer {
                            src: job.out,
                            src_offset: 0,
                            dst: rb,
                            dst_offset: 0,
                            size: bytes,
                        });
                        Some(rb)
                    }
                    None => None,
                };
                // Every code word only when the per-meshlet records are kept (tests, agents).
                let bytes = u64::from(layout.entries) * 4;
                let codes = match self.cull_readback && bytes > 0 {
                    true => {
                        let rb = frame.keep(readback(bytes, "meshlet cull codes")?);
                        list.push(Command::CopyBuffer {
                            src: codes,
                            src_offset: 0,
                            dst: rb,
                            dst_offset: 0,
                            size: bytes,
                        });
                        Some(rb)
                    }
                    false => None,
                };
                Some(crate::cull_stats::CullReadback {
                    counts,
                    codes,
                    layout,
                    cpu,
                })
            }
            None => None,
        };
        if let Some(t) = &timer {
            t.end(&mut list);
        }
        self.stats.timed_passes = timer.map(|t| t.names().to_vec()).unwrap_or_default();
        if !matches!(output, Output::Readback) {
            // Pipelined: the frame signals its timeline value and retires later (no wait).
            let value = self.frames + 1;
            let timeline = self.timeline(device)?;
            let callbacks = std::mem::take(&mut self.callbacks);
            let signal = [(timeline, value)];
            match output {
                Output::Surface { surface, .. } => device.present(
                    surface,
                    concordia_rhi::Present {
                        commands: &list,
                        signal: &signal,
                        on_presented: callbacks.presented,
                        on_gpu_time: callbacks.gpu_time,
                        min_display: self.min_display,
                    },
                )?,
                _ => {
                    let submit = Submit {
                        queue: QueueKind::Graphics,
                        commands: &list,
                        wait: &[],
                        signal: &signal,
                    };
                    match callbacks.gpu_time {
                        Some(on_gpu_time) => device.submit_timed(submit, on_gpu_time)?,
                        None => device.submit(submit)?,
                    }
                }
            }
            let pending = Overflow::Pending {
                buffer: overflow_rb,
                clusters: overflow_words,
                value,
                cull,
                vsm: vsm_readback,
            };
            return Ok((None, pending));
        }
        let submit = Submit {
            queue: QueueKind::Graphics,
            commands: &list,
            wait: &[],
            signal: &[],
        };
        match std::mem::take(&mut self.callbacks).gpu_time {
            Some(on_gpu_time) => device.submit_timed(submit, on_gpu_time)?,
            None => device.submit(submit)?,
        }
        device.wait_idle()?;
        self.finished_frames = self.frames + 1;
        let image = match readback {
            Some(buffer) => Some(Image {
                width: w,
                height: h,
                rgba: device.read_buffer(buffer, 0, u64::from(w) * u64::from(h) * 4)?,
            }),
            None => None,
        };
        if let Some(c) = &cull {
            self.read_cull(c)?;
        }
        if let Some(v) = &vsm_readback {
            self.read_shadows(v)?;
        }
        if let Some((buffer, depth)) = prepass_readback {
            let (sw, sh) = (scene.0.get(), scene.1.get());
            let texels = u64::from(sw) * u64::from(sh);
            let bytes = device.read_buffer(buffer, 0, texels * 8)?;
            let depth = match depth {
                Some(d) => device.read_buffer(d, 0, texels * 4)?,
                None => Vec::new(),
            };
            self.last_prepass = Some(crate::prepass::PrepassImage::decode(sw, sh, bytes, &depth));
        }
        if let Some(buffer) = motion_readback {
            let bytes = device.read_buffer(buffer, 0, u64::from(w) * u64::from(h) * 4)?;
            self.last_motion = Some(MotionImage {
                width: w,
                height: h,
                uv: crate::motion::decode_rg16f(&bytes),
            });
        }
        Ok((
            image,
            Overflow::Read(read_overflow(device, overflow_rb, overflow_words)?),
        ))
    }

    /// Uploads the UI's textures (cached by key and generation) and this frame's quads and stops;
    /// the textures `Ui` materials draw into this frame (M21 21.61).
    fn ui_prepare(
        &mut self,
        device: &dyn Device,
        up: &mut Uploads,
        frame: &mut FrameResources,
        list: &concordia_api::UiDrawList,
    ) -> Result<(Option<UiPrepared>, Vec<crate::ui_pass::UiFill>), RenderError> {
        if list.is_empty() {
            return Ok((None, Vec::new()));
        }
        let (textures, fills) = self
            .ui_textures
            .prepare(device, up, list, &mut frame.textures)?;
        let (quads, mut stops) = crate::ui_pass::encode_ui(list, &textures);
        if stops.is_empty() {
            stops = vec![0.0; crate::ui_pass::UI_STOP_FLOATS];
        }
        let upload =
            |renderer: &mut Self, frame: &mut FrameResources, floats: &[f32], label: &str| {
                let bytes: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
                let buffer = frame.keep(renderer.recycle.buffer(
                    device,
                    &BufferDesc {
                        size: NonZeroU64::new(bytes.len() as u64).unwrap_or(NonZeroU64::MIN),
                        usage: BufferUsage::STORAGE | BufferUsage::BINDLESS,
                        memory: MemoryLocation::Upload,
                        label: label.into(),
                    },
                )?);
                device.write_buffer(buffer, 0, &bytes)?;
                Ok::<u32, RenderError>(device.buffer_index(buffer)?.0)
            };
        let quads_i = upload(self, frame, &quads, "ui quads")?;
        let stops_i = upload(self, frame, &stops, "ui stops")?;
        let prepared = UiPrepared {
            quads: quads_i,
            stops: stops_i,
            runs: crate::ui_pass::blend_runs(list),
            space: list.space,
        };
        Ok((Some(prepared), fills))
    }

    /// How `ui` draws into a `format` target of `w` × `h`: one pipeline and push per blend run,
    /// writing sRGB-encoded colour in the sRGB blend space (M21 21.96).
    fn ui_draw(
        &mut self,
        device: &dyn Device,
        ui: Option<&UiPrepared>,
        format: concordia_rhi::Format,
        (w, h): (u32, u32),
    ) -> Result<Option<UiDraw>, RenderError> {
        let Some(u) = ui else { return Ok(None) };
        let flags = match u.space {
            concordia_api::UiBlendSpace::Srgb => crate::ui_pass::UI_PUSH_SRGB,
            concordia_api::UiBlendSpace::Linear => 0,
        };
        let runs = u
            .runs
            .iter()
            .map(|(blend, r)| {
                let pipeline = self.pipelines.ui(device, format, *blend)?;
                let push = crate::ui_pass::UiPush {
                    quads: u.quads,
                    stops: u.stops,
                    width: w as f32,
                    height: h as f32,
                    first: r.start,
                    flags,
                };
                Ok((pipeline, push.bytes(), (r.end - r.start) * 6))
            })
            .collect::<Result<_, RenderError>>()?;
        Ok(Some(UiDraw { runs }))
    }

    /// Uploads overlay triangles for this frame and returns how to draw them.
    fn overlay_draw(
        &mut self,
        device: &dyn Device,
        frame: &mut FrameResources,
        triangles: &[f32],
        format: concordia_rhi::Format,
        size: (NonZeroU32, NonZeroU32),
    ) -> Result<OverlayDraw, RenderError> {
        let bytes: Vec<u8> = triangles.iter().flat_map(|f| f.to_le_bytes()).collect();
        let buffer = frame.keep(self.recycle.buffer(
            device,
            &BufferDesc {
                size: NonZeroU64::new(bytes.len() as u64).unwrap_or(NonZeroU64::MIN),
                usage: BufferUsage::STORAGE | BufferUsage::BINDLESS,
                memory: MemoryLocation::Upload,
                label: "editor overlays".into(),
            },
        )?);
        device.write_buffer(buffer, 0, &bytes)?;
        Ok(OverlayDraw {
            pipeline: self.pipelines.overlay(device, format)?,
            buffer: device.buffer_index(buffer)?.0,
            vertices: (triangles.len() / crate::overlay::VERTEX_FLOATS) as u32,
            size: [size.0.get() as f32, size.1.get() as f32],
        })
    }

    /// This frame's grade buffer (`grade::grade_data`) for `grading`, with its LUT, as a bindless
    /// index; a LUT the GPU doesn't hold is an error naming it.
    fn grade_buffer(
        &mut self,
        device: &dyn Device,
        frame: &mut FrameResources,
        grading: &crate::Grading,
    ) -> Result<u32, RenderError> {
        let lut = match grading.applied_lut() {
            Some(r) => Some((
                self.assets.luts.get(r).ok_or_else(|| RenderError::Asset {
                    reference: r.to_string(),
                    message: "the LUT is not loaded".into(),
                })?,
                grading.lut_intensity,
            )),
            None => None,
        };
        let bytes = crate::post::grade::grade_data(&grading.constants(), lut, &grading.display);
        let buffer = frame.keep(self.recycle.buffer(
            device,
            &BufferDesc {
                size: NonZeroU64::new(bytes.len() as u64).unwrap_or(NonZeroU64::MIN),
                usage: BufferUsage::STORAGE | BufferUsage::BINDLESS,
                memory: MemoryLocation::Upload,
                label: "grade data".into(),
            },
        )?);
        device.write_buffer(buffer, 0, &bytes)?;
        Ok(device.buffer_index(buffer)?.0)
    }

    /// This frame's lens settings for `lens`, with the dirt mask's index while `bloom` runs; a mask
    /// the GPU doesn't hold is an error naming it.
    fn lens_constants(
        &self,
        lens: &crate::Lens,
        bloom: bool,
    ) -> Result<crate::post::lens::LensConstants, RenderError> {
        let dirt = match lens.dirt.applied_texture().filter(|_| bloom) {
            Some(r) => Some(
                self.assets
                    .textures
                    .get(r)
                    .map(|(_, i)| *i)
                    .ok_or_else(|| RenderError::Asset {
                        reference: r.to_string(),
                        message: "the lens dirt texture is not loaded".into(),
                    })?,
            ),
            None => None,
        };
        Ok(crate::post::lens::LensConstants::new(
            lens,
            self.frames as u32,
            dirt,
        ))
    }

    /// Adds the `post.bloom` chain over `input` (output size) with a levels buffer for this frame,
    /// or nothing when the output is too small for a level.
    fn add_bloom(
        &mut self,
        graph: &mut RenderGraph,
        frame: &mut FrameResources,
        input: GraphTexture,
        (width, height): (NonZeroU32, NonZeroU32),
        settings: crate::Bloom,
    ) -> Result<Option<crate::bloom::BloomFrame>, RenderError> {
        let Some(layout) = crate::bloom::BloomLayout::new(width, height) else {
            return Ok(None);
        };
        let device = self.device.as_ref();
        let bloom = crate::bloom::BloomFrame {
            buffer: frame.keep(
                self.recycle
                    .buffer(device, &crate::bloom::buffer_desc(&layout))?,
            ),
            pipelines: self.pipelines.bloom(device)?,
            layout,
            settings,
        };
        bloom.add_pass(graph, input, self.device.clone());
        Ok(Some(bloom))
    }

    /// The presented-frame timeline (created on first use).
    /// Adds `job`'s temporal resolve over the forward pass's `targets`; returns its output HDR.
    fn add_temporal(
        &self,
        graph: &mut RenderGraph,
        targets: &crate::forward_pass::ForwardTargets,
        color: GraphTexture,
        job: &TemporalJob,
    ) -> Result<GraphTexture, RenderError> {
        use crate::temporal::TemporalUpscaler;
        let own = crate::temporal::own::OwnTaau {
            pipelines: self.pipelines.temporal(),
            device: self.device.clone(),
            disocclusion: self.temporal_switches.disocclusion,
            reactive: self.temporal_switches.reactive,
            // Only while lighting may have changed: a still world keeps its convergence.
            still_rejection: self.temporal_switches.still_rejection
                && self.stillness.rejecting(job.max_count),
            relit: self.stillness.relit(),
        };
        let metalfx = job
            .scaler
            .map(|scaler| crate::temporal::metalfx::MetalFxTemporal {
                pipelines: self.pipelines.temporal(),
                device: self.device.clone(),
                scaler,
            });
        let upscaler: &dyn TemporalUpscaler = match (job.backend, &metalfx) {
            (crate::temporal::TemporalBackend::metalfx, Some(m)) => m,
            _ => &own,
        };
        let inputs = crate::temporal::TemporalInputs {
            color,
            depth: targets.depth,
            motion: targets.motion,
            internal: job.internal,
            output: job.output,
            jitter: job.jitter,
            exposure: job.exposure,
            max_count: job.max_count,
            depth_terms: job.depth_terms,
        };
        upscaler.add_pass(graph, &inputs, &job.textures, job.has_history)
    }

    /// Adds `post.exposure_histogram` over `hdr` (the resolved image, before motion blur and
    /// bloom, at `size`), its bins copied into the current view's readback ring (M16 16.2).
    fn add_metering(
        &mut self,
        graph: &mut RenderGraph,
        (hdr, size): (GraphTexture, (u32, u32)),
        (metering, exposure): (crate::Metering, f32),
        frame: &mut FrameResources,
    ) -> Result<(), RenderError> {
        let device = self.device.clone();
        let pipelines = self.pipelines.exposure(device.as_ref())?;
        let number = self.frames;
        let Some(view) = self.current.as_mut() else {
            return Ok(());
        };
        let slot = view.metering.ring.write(
            device.as_ref(),
            number,
            crate::exposure::HISTOGRAM_BYTES,
            (),
        )?;
        let bins = frame.keep(
            self.recycle
                .buffer(device.as_ref(), &crate::exposure::bins_desc())?,
        );
        crate::exposure::MeterFrame {
            metering,
            exposure,
            pipelines,
            bins,
            slot,
        }
        .add_pass(graph, hdr, size, device);
        Ok(())
    }

    /// This frame's depth of field at the scene's `size`, or `None`: off, a debug view (raw data),
    /// or an orthographic camera (no thin lens). Under the `coc` view only the CoC pass runs, on
    /// or off (M16 16.7a). Settings in use are validated.
    fn dof_job(
        &mut self,
        camera: &crate::Camera,
        shown: crate::ViewMode,
        (width, height): (NonZeroU32, NonZeroU32),
        aspect: f32,
    ) -> Result<Option<crate::post::dof::DofJob>, RenderError> {
        let dof = &camera.depth_of_field;
        let coc_view = shown == crate::ViewMode::coc;
        if !dof.enabled && !coc_view {
            return Ok(None);
        }
        dof.validate()?;
        let crate::Projection::Perspective { fov_y, .. } = camera.projection else {
            return Ok(None);
        };
        if shown.scene_mode() != crate::ViewMode::lit {
            return Ok(None);
        }
        let terms = dof.lens(fov_y)?.terms(width.get(), height.get())?;
        let device = self.device.as_ref();
        let work = match coc_view {
            true => crate::post::dof::DofWork::CocView(self.pipelines.dof_coc(device)?),
            false => crate::post::dof::DofWork::Bokeh(self.pipelines.dof(device)?),
        };
        Ok(Some(crate::post::dof::DofJob {
            work,
            terms,
            depth_terms: crate::temporal::depth_terms(&camera.projection.matrix(aspect)?),
        }))
    }

    /// This frame's motion blur at the `output` size, or `None`: off, or a view of raw data
    /// (debug views, and the `coc` view, M16 16.7a).
    fn motion_blur_job(
        &mut self,
        camera: &crate::Camera,
        shown: crate::ViewMode,
        output: (NonZeroU32, NonZeroU32),
        aspect: f32,
    ) -> Result<Option<crate::post::motion_blur::MotionBlurJob>, RenderError> {
        let blur = &camera.motion_blur;
        if !blur.is_on() || shown.scene_mode() != crate::ViewMode::lit || !shown.tonemapped() {
            return Ok(None);
        }
        let terms = blur
            .terms(output.0, crate::post::motion_blur::FRAME_SECONDS)
            .map_err(|e| RenderError::InvalidCamera(e.to_string()))?;
        Ok(Some(crate::post::motion_blur::MotionBlurJob {
            pipelines: self.pipelines.motion_blur(self.device.as_ref())?,
            terms,
            depth_terms: crate::temporal::depth_terms(&camera.projection.matrix(aspect)?),
        }))
    }

    /// This frame's temporal work for the current view, or `None` (temporal off, or a debug view,
    /// which show this frame's raw data); a view without it forgets its history.
    fn temporal_frame(
        &mut self,
        resolves: bool,
        output: (NonZeroU32, NonZeroU32),
        exposure: f32,
        proj: &concordia_core::math::Mat4,
    ) -> Result<Option<TemporalJob>, RenderError> {
        use crate::temporal::{FrameExposure, TemporalBackend, jitter, mip_bias};
        let settings = self.temporal;
        let scale = self.resolution_scale;
        let temporally = self.resolves_temporally();
        let Some(view) = self.current.as_mut() else {
            return Ok(None);
        };
        if !temporally || !resolves {
            view.pause();
            return Ok(None);
        }
        let mut settings = settings;
        if !settings.is_on() {
            settings.backend = TemporalBackend::own;
        }
        let wants_metalfx = settings.backend == crate::temporal::TemporalBackend::metalfx;
        if wants_metalfx && !self.device.caps().metalfx_temporal {
            settings.backend = crate::temporal::TemporalBackend::own;
            if !self.metalfx_noted {
                self.metalfx_noted = true;
                tracing::warn!(target: "concordia::render", "this device has no MetalFX temporal scaler: the own temporal resolve runs");
            }
        }
        let internal = scale.internal_size(output, settings.upscale);
        let size = |(w, h): (NonZeroU32, NonZeroU32)| (w.get(), h.get());
        let freed = view.fit(self.device.as_ref(), settings, size(output), size(internal))?;
        self.retired.textures.extend(freed.textures);
        self.retired.scalers.extend(freed.scaler);
        let has_history = view.has_history();
        let exposure = match (view.exposure, has_history) {
            (Some(e), true) => e.next(exposure),
            _ => FrameExposure::first(exposure),
        };
        view.exposure = Some(exposure);
        let phases = scale.phases(settings.upscale);
        let (jitter, mip_bias) = match self.subpixel {
            Some(s) => (s.offset, s.mip_bias),
            None => (jitter(view.frames, phases), mip_bias(internal.0, output.0)),
        };
        let Some(textures) = view.textures else {
            return Ok(None);
        };
        Ok(Some(TemporalJob {
            backend: settings.backend,
            scaler: view.scaler,
            textures,
            has_history,
            phase: view.frames,
            internal,
            output,
            jitter,
            mip_bias,
            exposure,
            max_count: phases as f32,
            depth_terms: crate::temporal::depth_terms(proj),
        }))
    }

    /// Takes `output`'s view state (made on first use) for the frame, with its motion history.
    fn enter_view(&mut self, output: Output) {
        use crate::temporal::history::{HistoryKey, ViewHistory};
        let key = match output {
            Output::Surface { surface, .. } => HistoryKey::Surface(surface),
            Output::Readback | Output::Offscreen => HistoryKey::Offscreen(self.offscreen),
        };
        let mut view = match self.histories.iter().position(|h| h.key == key) {
            Some(i) => self.histories.swap_remove(i),
            None => ViewHistory::new(key),
        };
        std::mem::swap(&mut self.motion, &mut view.motion);
        self.current = Some(view);
    }

    /// Returns the frame's view state, and frees views unused for [`HISTORY_IDLE_FRAMES`].
    fn leave_view(&mut self) {
        if let Some(mut view) = self.current.take() {
            std::mem::swap(&mut self.motion, &mut view.motion);
            view.last_used = self.frames;
            self.histories.push(view);
        }
        let now = self.frames;
        let (idle, kept): (Vec<_>, Vec<_>) = std::mem::take(&mut self.histories)
            .into_iter()
            .partition(|h| now.saturating_sub(h.last_used) > HISTORY_IDLE_FRAMES);
        self.histories = kept;
        for mut view in idle {
            self.retired
                .buffers
                .extend(view.metering.ring.take_buffers());
            let freed = view.take_textures();
            self.retired.textures.extend(freed.textures);
            self.retired.scalers.extend(freed.scaler);
        }
    }

    fn timeline(&mut self, device: &dyn Device) -> Result<concordia_rhi::Timeline, RenderError> {
        match self.timeline {
            Some(t) => Ok(t),
            None => {
                let t = device.create_timeline(0)?;
                self.timeline = Some(t);
                Ok(t)
            }
        }
    }

    fn record_overflow(&mut self, overflow: u32) {
        self.stats.cluster_overflow = overflow;
        if overflow > 0 {
            tracing::warn!(target: "concordia::render", overflow, "clusters overflowed; raise max_per_cluster or reduce light ranges or decal sizes");
        }
    }

    /// Retires finished presented frames; with `wait`, first waits until at most `keep` remain.
    fn retire(&mut self, keep: usize) -> Result<(), RenderError> {
        let device = self.device.clone();
        let start = std::time::Instant::now();
        if let (Some(timeline), Some(oldest)) = (
            self.timeline,
            self.in_flight
                .len()
                .checked_sub(keep + 1)
                .and_then(|i| self.in_flight.get(i)),
        ) {
            let ready = device.wait_timeline(timeline, oldest.value, FRAME_TIMEOUT)?;
            if !ready {
                return Err(RenderError::Gpu(concordia_rhi::RhiError::invalid(
                    "present",
                    "the GPU did not finish a frame within 10 s",
                )));
            }
        }
        self.gpu_wait = start.elapsed();
        let done = match self.timeline {
            Some(t) => device.timeline_value(t)?,
            None => return Ok(()),
        };
        // A pipelined frame numbered `f` signals `f + 1`.
        self.finished_frames = self.finished_frames.max(done);
        while self.in_flight.front().is_some_and(|f| f.value <= done) {
            let Some(f) = self.in_flight.pop_front() else {
                break;
            };
            let overflow = read_overflow(device.as_ref(), f.overflow, f.clusters);
            let culled = f.cull.as_ref().map(|c| self.read_cull(c)).transpose();
            let vsm = f.vsm.as_ref().map(|v| self.read_shadows(v)).transpose();
            f.resources.release(device.as_ref(), &mut self.recycle);
            self.record_overflow(overflow?);
            culled?;
            vsm?;
        }
        Ok(())
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        let _ = self.device.wait_idle();
        let _ = self.retire(0);
        std::mem::take(&mut self.retired).release(self.device.as_ref(), &mut self.recycle);
        self.recycle.clear(self.device.as_ref());
        self.assets.destroy(self.device.as_ref());
        self.garments.destroy(self.device.as_ref());
        self.ui_textures.destroy(self.device.as_ref());
        self.shadow_maps.destroy(self.device.as_ref());
        self.cascade_layers.destroy(self.device.as_ref());
        self.vsm_res.destroy(self.device.as_ref());
        self.environments.destroy(self.device.as_ref());
        self.visibility_buffer.destroy(self.device.as_ref());
        self.fog.release(self.device.as_ref());
        self.particles.destroy(self.device.as_ref());
        for view in self.histories.iter_mut().chain(self.current.as_mut()) {
            view.metering.ring.destroy(self.device.as_ref());
        }
        self.surfaces
            .drain(..)
            .for_each(|s| self.device.destroy_surface(s));
    }
}

/// Whether `shown` shows the picture the post stack finishes (tonemapped views other than the
/// `bloom` view, which shows the chain alone: no grade, no lens; M16 16.7a).
fn shows_picture(shown: crate::ViewMode) -> bool {
    shown.tonemapped() && shown.post_view() != Some(crate::view_mode::PostView::Bloom)
}

/// `camera`'s lens effects when one changes the picture `shown` (dirt counts only while bloom is
/// on).
fn lens_of(camera: &crate::Camera, shown: crate::ViewMode) -> Option<crate::Lens> {
    let on = camera.lens.is_on(camera.bloom.is_on());
    (shows_picture(shown) && on).then(|| camera.lens.clone())
}

/// `grading` when it changes the picture `shown`.
fn grading_of(grading: &crate::Grading, shown: crate::ViewMode) -> Option<crate::Grading> {
    let changes = grading.grades() || grading.applied_lut().is_some() || grading.display.adjusts();
    (shows_picture(shown) && changes).then(|| grading.clone())
}

/// `view` with its camera at `ev100` (auto-exposure's pick; compensation still applies).
fn exposed_at(view: &CameraView, ev100: f32) -> CameraView {
    CameraView {
        camera: crate::Camera {
            exposure_ev100: ev100,
            ..view.camera.clone()
        },
        ..view.clone()
    }
}

/// A camera at `view`, with the scene camera's settings (or defaults) and the view's projection.
fn editor_camera(world: &RenderWorld, view: &crate::View) -> Result<CameraView, RenderError> {
    let scene = world.camera(None).ok();
    let mut camera = scene.map(|c| c.camera.clone()).unwrap_or_default();
    camera.projection = view.projection;
    let entity = match scene {
        Some(c) => c.entity,
        None => EDITOR_VIEW
            .parse()
            .map_err(|e| RenderError::InvalidCamera(format!("editor view id: {e}")))?,
    };
    Ok(CameraView {
        entity,
        world: view.world_matrix()?,
        camera,
    })
}

/// Stands in for an entity id when an editor view renders a scene without cameras.
pub(crate) const EDITOR_VIEW: &str = "0193a1c2-7e40-7000-8000-00000000ed17";

fn check_size(request: &RenderRequest) -> Result<(NonZeroU32, NonZeroU32), RenderError> {
    let bad = || RenderError::InvalidSize {
        width: request.width,
        height: request.height,
        max: MAX_SIZE,
    };
    if request.width > MAX_SIZE || request.height > MAX_SIZE {
        return Err(bad());
    }
    Ok((
        NonZeroU32::new(request.width).ok_or_else(bad)?,
        NonZeroU32::new(request.height).ok_or_else(bad)?,
    ))
}

/// A single-mip texture description.
pub(crate) fn desc(
    size: (NonZeroU32, NonZeroU32),
    format: concordia_rhi::Format,
    samples: SampleCount,
    usage: TextureUsage,
    label: &str,
) -> TextureDesc {
    TextureDesc {
        width: size.0,
        height: size.1,
        mip_levels: NonZeroU32::MIN,
        samples,
        format,
        usage,
        label: label.into(),
        ..Default::default()
    }
}

/// The meshlet path's draw calls this frame; the GPU's counts arrive with the cull codes.
fn meshlet_counts(
    plan: &crate::meshlet::MeshletPlan<BucketKey>,
    route: crate::meshlet::Route,
) -> crate::MeshletCounts {
    let buckets = plan.buckets.iter().filter(|b| b.key.is_some()).count() as u64;
    let mesh = route == crate::meshlet::Route::MeshTasks;
    crate::MeshletCounts {
        indirect_draws: if mesh { 0 } else { buckets },
        mesh_draws: if mesh { buckets } else { 0 },
        ..crate::MeshletCounts::default()
    }
}

/// `tonemap.slang`'s mode bit writing sRGB-encoded display colour (M21 21.86).
const TONEMAP_ENCODED: u32 = 0x100;
/// `tonemap.slang`'s mode reading sRGB-encoded display colour and showing it (M21 21.86).
const TONEMAP_DECODE: u32 = 0x200;

/// Adds `draws`' post-process material passes over `color` in order; returns the last output.
fn add_post_passes(
    graph: &mut RenderGraph,
    device: &Arc<dyn Device>,
    color: GraphTexture,
    draws: Vec<crate::render_targets::PostDraw>,
) -> GraphTexture {
    draws.into_iter().fold(color, |color, d| {
        let size = graph.texture_desc(color);
        let size = [size.width.get(), size.height.get()];
        crate::render_targets::add_post_pass(graph, device.clone(), color, d.at(size))
    })
}

/// Editor overlay triangles uploaded for one frame.
struct OverlayDraw {
    pipeline: Pipeline,
    buffer: u32,
    vertices: u32,
    size: [f32; 2],
}

/// With `bloom` it reads the chain (its pass runs before, being added before this one):
/// composited, or alone under the `bloom` view (M16 16.7a); with `grade` (the grade buffer's
/// index) it grades and with `lens` adds the lens effects; without any, the push constants and
/// output are today's (`tonemap_post`'s family, M16 16.3b). `mode` is the tonemapper's shader
/// mode with `TONEMAP_ENCODED`, or `TONEMAP_DECODE` (M21 21.86).
fn add_tonemap(
    graph: &mut RenderGraph,
    (hdr, bloom, grade, lens): (
        GraphTexture,
        Option<crate::bloom::BloomFrame>,
        Option<u32>,
        Option<crate::post::lens::LensConstants>,
    ),
    out: GraphTexture,
    (pipeline, ui, overlay): (Pipeline, Option<UiDraw>, Option<OverlayDraw>),
    mode: u32,
    device: Arc<dyn Device>,
) {
    graph.add_pass_recorded(
        "tonemap",
        |p| {
            p.uses(hdr, Use::SampledRead);
            p.uses(out, Use::ColorWrite);
        },
        Some(Box::new(move |ctx: &mut PassContext<'_>| {
            let index = device.texture_index(ctx.texture(hdr))?.0;
            ctx.commands.push(Command::BeginRenderPass(RenderPassDesc {
                colors: vec![ColorAttachment {
                    texture: ctx.texture(out),
                    resolve: None,
                    load: LoadOp::DontCare,
                    store: StoreOp::Store,
                }],
                depth: None,
                extent: None,
            }));
            ctx.commands.push(Command::SetPipeline(pipeline));
            let composite = match &bloom {
                Some(b) => Some(crate::bloom::BloomCompositePush {
                    buffer: device.buffer_index(b.buffer)?.0,
                    ..b.composite()
                }),
                None => None,
            };
            let push = match (composite, grade, lens) {
                (None, None, None) => [index.to_le_bytes(), mode.to_le_bytes()].concat(),
                (composite, grade, lens) => TonemapPostPush::new(
                    (index, mode),
                    composite,
                    grade.unwrap_or(0),
                    lens.unwrap_or_default(),
                )
                .bytes(),
            };
            ctx.commands.push(Command::PushConstants(push));
            ctx.commands.push(Command::Draw {
                vertices: 0..3,
                instances: 0..1,
            });
            // The in-game UI in the same pass, in display space, under the editor overlays.
            if let Some(u) = &ui {
                u.record(ctx.commands);
            }
            // Editor overlays in the same pass, over the tonemapped image.
            if let Some(o) = &overlay {
                ctx.commands.push(Command::SetPipeline(o.pipeline));
                let mut push = o.buffer.to_le_bytes().to_vec();
                push.extend(o.size[0].to_le_bytes());
                push.extend(o.size[1].to_le_bytes());
                ctx.commands.push(Command::PushConstants(push));
                ctx.commands.push(Command::Draw {
                    vertices: 0..o.vertices,
                    instances: 0..1,
                });
            }
            ctx.commands.push(Command::EndRenderPass);
            Ok(())
        })),
    );
}

impl UiDraw {
    /// Records the UI's draws, one per blend run, in the open render pass.
    fn record(&self, commands: &mut concordia_rhi::CommandList) {
        for (pipeline, push, vertices) in &self.runs {
            commands.push(Command::SetPipeline(*pipeline));
            commands.push(Command::PushConstants(push.clone()));
            commands.push(Command::Draw {
                vertices: 0..*vertices,
                instances: 0..1,
            });
        }
    }
}

/// The UI drawn over `target`'s contents in a pass of its own: the sRGB blend space's encoded
/// canvas (M21 21.96).
fn add_ui_pass(graph: &mut RenderGraph, target: GraphTexture, ui: UiDraw) {
    graph.add_pass_recorded(
        "ui",
        |p| {
            p.uses(target, Use::ColorWrite);
        },
        Some(Box::new(move |ctx: &mut PassContext<'_>| {
            ctx.commands.push(Command::BeginRenderPass(RenderPassDesc {
                colors: vec![ColorAttachment {
                    texture: ctx.texture(target),
                    resolve: None,
                    load: LoadOp::Load,
                    store: StoreOp::Store,
                }],
                depth: None,
                extent: None,
            }));
            ui.record(ctx.commands);
            ctx.commands.push(Command::EndRenderPass);
            Ok(())
        })),
    );
}

/// Resources that live for one frame: buffers, textures and the transient heap.
#[derive(Default)]
struct FrameResources {
    buffers: Vec<Buffer>,
    textures: Vec<Texture>,
    scalers: Vec<concordia_rhi::TemporalScaler>,
    /// Pipelines replaced by a reload, destroyed with the frame.
    pipelines: Vec<Pipeline>,
    heap: Option<HeapEntry>,
}

impl FrameResources {
    /// Takes over `other`'s buffers and textures (freed with this frame's).
    fn adopt(&mut self, other: FrameResources) {
        debug_assert!(other.heap.is_none(), "only frames own heaps");
        self.buffers.extend(other.buffers);
        self.textures.extend(other.textures);
        self.scalers.extend(other.scalers);
        self.pipelines.extend(other.pipelines);
    }

    fn keep(&mut self, buffer: Buffer) -> Buffer {
        self.buffers.push(buffer);
        buffer
    }

    fn texture(&mut self, texture: Texture) -> Texture {
        self.textures.push(texture);
        texture
    }

    /// One heap sized by the graph's memory plan; each transient placed at its offset. Recycled
    /// heaps bring their placed textures, reused when the same texture lands at the same offset.
    fn place(
        &mut self,
        device: &dyn Device,
        graph: &RenderGraph,
        compiled: &crate::graph::CompiledGraph,
        recycle: &mut Recycler,
    ) -> Result<BTreeMap<GraphTexture, Texture>, RenderError> {
        let Some(size) = NonZeroU64::new(compiled.heap_size()) else {
            return Ok(BTreeMap::new());
        };
        let mut entry = match recycle
            .heaps
            .iter()
            .position(|h| h.size >= size && h.size.get() <= size.get() * 2)
        {
            Some(i) => recycle.heaps.swap_remove(i),
            None => {
                recycle.created += 1;
                HeapEntry {
                    heap: device.create_heap(&HeapDesc {
                        size,
                        label: "frame transients".into(),
                    })?,
                    size,
                    textures: Vec::new(),
                }
            }
        };
        let mut placed = BTreeMap::new();
        let mut used = Vec::new();
        for (t, placement) in compiled.placements() {
            let desc = graph.texture_desc(*t);
            let reuse = entry
                .textures
                .iter()
                .position(|(d, offset, _)| d == desc && *offset == placement.offset);
            let texture = match reuse {
                Some(i) => entry.textures.swap_remove(i),
                None => {
                    recycle.created += 1;
                    let texture =
                        device.create_placed_texture(entry.heap, placement.offset, desc)?;
                    (desc.clone(), placement.offset, texture)
                }
            };
            placed.insert(*t, texture.2);
            used.push(texture);
        }
        // Textures this frame did not need stay with the heap for later frames.
        entry.textures.extend(used);
        self.heap = Some(entry);
        Ok(placed)
    }

    /// Returns the frame's buffers and heap for reuse (the GPU must be done with them).
    fn release(self, device: &dyn Device, recycle: &mut Recycler) {
        self.textures
            .into_iter()
            .for_each(|t| device.destroy_texture(t));
        self.scalers
            .into_iter()
            .for_each(|s| device.destroy_temporal_scaler(s));
        self.pipelines
            .into_iter()
            .for_each(|p| device.destroy_pipeline(p));
        for buffer in self.buffers {
            let pooled = recycle
                .pool
                .lock()
                .is_ok_and(|mut p| p.give(device, buffer));
            if !pooled {
                device.destroy_buffer(buffer);
            }
        }
        if let Some(heap) = self.heap {
            recycle.heaps.push(heap);
            if recycle.heaps.len() > Renderer::MAX_FRAMES_IN_FLIGHT {
                let oldest = recycle.heaps.remove(0);
                oldest.destroy(device);
            }
        }
    }
}

/// A transient heap and the textures placed in it (kept across frames).
#[derive(Debug)]
struct HeapEntry {
    heap: concordia_rhi::Heap,
    size: NonZeroU64,
    textures: Vec<(TextureDesc, u64, Texture)>,
}

impl HeapEntry {
    fn destroy(self, device: &dyn Device) {
        self.textures
            .into_iter()
            .for_each(|(_, _, t)| device.destroy_texture(t));
        device.destroy_heap(self.heap);
    }
}

/// GPU memory retired frames hand back: pooled buffers and transient heaps.
#[derive(Debug, Default)]
struct Recycler {
    pool: SharedPool,
    heaps: Vec<HeapEntry>,
    /// Heaps and placed textures created so far.
    created: usize,
}

impl Recycler {
    /// Everything created so far (buffers, heaps, placed textures).
    fn created(&self) -> usize {
        self.created + self.pool.lock().map_or(0, |p| p.created)
    }

    /// A pooled buffer for `desc`.
    fn buffer(&self, device: &dyn Device, desc: &BufferDesc) -> Result<Buffer, RenderError> {
        let mut pool = self.pool.lock().map_err(|_| {
            RenderError::Gpu(concordia_rhi::RhiError::invalid("buffer pool", "poisoned"))
        })?;
        Ok(pool.take(device, desc)?)
    }

    fn clear(&mut self, device: &dyn Device) {
        self.heaps.drain(..).for_each(|h| h.destroy(device));
        if let Ok(mut pool) = self.pool.lock() {
            pool.clear(device);
        }
    }
}

/// How long a presented frame may take before the renderer reports the GPU stuck.
const FRAME_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// Sums the per-cluster overflow counts copied into `buffer`.
fn read_overflow(device: &dyn Device, buffer: Buffer, clusters: u64) -> Result<u32, RenderError> {
    let dropped = device.read_buffer(buffer, 0, clusters * 4)?;
    Ok(dropped
        .as_chunks::<4>()
        .0
        .iter()
        .map(|w| u32::from_le_bytes(*w))
        .sum())
}

/// The `lod` view mode's per-instance code: simulation level + 1 (0: none), plus 16 if instanced.
/// The instance's lod word bit that keeps decals off it (`forward.slang`'s `NO_DECALS`; M21 21.18).
const NO_DECALS: u32 = 32;

fn lod_code(sim_lod: Option<u8>, instanced: bool) -> u32 {
    let level = sim_lod.map_or(0, |l| u32::from(l.min(3)) + 1);
    level | if instanced { 16 } else { 0 }
}

fn hash_matrix(m: &Mat4, hasher: &mut impl std::hash::Hasher) {
    let mut bytes = [0; 64];
    for (at, v) in bytes
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(m.to_cols_array())
    {
        *at = v.to_bits().to_ne_bytes();
    }
    hasher.write(&bytes);
}

/// Hashes where the shadow casters among `order` are.
fn hash_casters(
    world: &RenderWorld,
    order: &[DrawOrder],
    placements: &[Placement],
    hasher: &mut impl std::hash::Hasher,
) {
    let mut parts: Vec<_> = concordia_core::wide::ranges(order.len())
        .map(|r| (r, 0))
        .collect();
    concordia_core::wide::each(&mut parts, order.len(), |(range, hash)| {
        let mut hasher = std::hash::DefaultHasher::new();
        let casts = |d: &&DrawOrder| world.draws[d.item].cast_shadows && d.caster.is_some();
        for d in order[range.clone()].iter().filter(casts) {
            hash_matrix(&placements[d.item].world, &mut hasher);
        }
        *hash = std::hash::Hasher::finish(&hasher);
    });
    parts.iter().for_each(|(_, hash)| hasher.write_u64(*hash));
}

/// Identifies the shadow maps' contents: the casters (meshes and world matrices), the cascades
/// and the maps themselves.
/// Appends `draw` (one instance) to `list`, extending the last draw when it is the same mesh's
/// next instance.
fn append_caster(list: &mut Vec<ShadowDraw>, draw: ShadowDraw) {
    match list.last_mut() {
        Some(c)
            if c.push.indices == draw.push.indices
                && c.push.positions == draw.push.positions
                && c.material == draw.material
                && c.push.instance + c.instances == draw.push.instance =>
        {
            c.instances += 1;
        }
        _ => list.push(draw),
    }
}

/// Where the frame's transmittance layers are (M10 10.3): VSM's plan and chunk list, or the
/// cascades' layer textures.
fn layer_rows(
    vsm: Option<&crate::vsm::VsmJob>,
    cascades: &[crate::shadow_layer::CascadeLayer],
) -> crate::frame::LayerRows {
    let mut rows = crate::frame::LayerRows::default();
    match vsm {
        Some(job) => {
            rows.sun = job.layers.sun;
            rows.vsm = job.layer.as_ref().map(|l| l.list);
        }
        None => {
            rows.sun = !cascades.is_empty();
            for (k, l) in cascades.iter().take(4).enumerate() {
                rows.depth[k] = l.depth.1;
                rows.optical[k] = l.optical.1;
            }
        }
    }
    rows
}

/// `render.stats.shadows`' cascade count and size from the frame's cascades (zeros without).
fn cascade_counts(cascades: Option<(usize, &CascadeSettings)>) -> (u32, u32) {
    cascades.map_or((0, 0), |(n, s)| {
        (u32::try_from(n).unwrap_or(u32::MAX), s.resolution)
    })
}

/// The world bounds of every shadow caster's box (draws, then `particles`), or a unit box when there
/// are none.
fn caster_bounds(
    world: &RenderWorld,
    placements: &[Placement],
    particles: &[crate::sparx::shadow::CasterBounds],
) -> (Vec3, Vec3) {
    let casters = |range: std::ops::Range<usize>| {
        let draws = world.draws[range.clone()].iter().zip(&placements[range]);
        draws
            .filter(|(d, _)| d.cast_shadows)
            .map(|(_, p)| (p.bounds, p.world))
    };
    let count = world.draws.len();
    let mut parts: Vec<_> = concordia_core::wide::ranges(count)
        .map(|range| (range, (Vec3::ZERO, Vec3::ZERO)))
        .collect();
    concordia_core::wide::each(&mut parts, count, |(range, bounds)| {
        *bounds = extents(casters(range.clone()));
    });
    let particles = extents(particles.iter().map(|b| (b.bounds, b.world)));
    let all = parts.iter().map(|(_, b)| *b);
    or_unit(all.fold(particles, |a, b| (a.0.min(b.0), a.1.max(b.1))))
}

/// Whether the first directional light casts shadows.
fn sun_casts(world: &RenderWorld) -> bool {
    world
        .lights
        .first()
        .is_some_and(|l| l.light.shadows.is_some())
}

/// The shadowed spot and point lights whose range the view sees, with their importance (M4 4.7c:
/// the range sphere's view coverage × candela; an orthographic view uses the field of view its
/// height spans at the light's distance).
fn local_candidates(
    world: &RenderWorld,
    view: &CameraView,
    view_proj: &Mat4,
) -> Vec<(EntityId, crate::vsm::local::SlotLight, f32)> {
    let frustum = crate::cull::Frustum::new(*view_proj);
    let eye = eye(&view.world);
    world
        .punctual
        .iter()
        .filter_map(|l| {
            let settings = l.shadows?;
            let r = Vec3::splat(l.range);
            if !frustum.sees(&Mat4::IDENTITY, l.position - r, l.position + r) {
                return None;
            }
            let fov = match view.camera.projection {
                concordia_render_types::Projection::Perspective { fov_y, .. } => fov_y,
                concordia_render_types::Projection::Orthographic { height, .. } => {
                    2.0 * (height / 2.0).atan2(l.position.distance(eye).max(1e-3))
                }
            };
            let importance =
                crate::shadow_select::importance(l.position, l.range, l.intensity_lumens, eye, fov);
            let spot = match l.kind {
                crate::PunctualKind::Spot { outer, .. } => Some(outer),
                crate::PunctualKind::Point => None,
            };
            let light = crate::vsm::local::SlotLight {
                position: l.position,
                direction: l.direction,
                range: l.range,
                spot,
                settings,
                source_radius: l.source_radius,
            };
            Some((l.entity, light, importance))
        })
        .collect()
}

/// Each draw's occurrence: which of its entity's draws of that mesh it is (the third part of a
/// [`crate::visibility::VisKey`]).
/// A draw's key in the motion history: its entity and instance (M21 21.11).
pub(crate) fn motion_key(draw: &crate::DrawItem) -> crate::motion::DrawKey {
    (draw.entity, draw.instance.map(|i| i.index))
}

/// The seed of a draw's `object_random`: its entity's, or its instance's (M21 21.11).
fn draw_seed(draw: &crate::DrawItem) -> u128 {
    let entity = draw.entity.as_uuid().as_u128();
    draw.instance
        .map_or(entity, |i| concordia_assets::instance_seed(entity, i.index))
}

/// How many draws of the same entity and mesh come before each draw.
fn occurrences(world: &RenderWorld) -> Vec<u32> {
    let draws = &world.draws;
    let pairs = draws.len().saturating_sub(1);
    let sorted = concordia_core::wide::all(pairs, |i| draws[i].entity <= draws[i + 1].entity);
    // Entities with more than one draw, wherever they are, are counted; the rest have one each.
    const COUNTED: u32 = u32::MAX;
    let same = |i: usize, j: Option<usize>| {
        let other = j.and_then(|j| draws.get(j));
        other.is_some_and(|d| d.entity == draws[i].entity)
    };
    let mut out = concordia_core::wide::collect(draws.len(), |i| match draws[i].instance {
        // An instance is its own occurrence, whichever of its entity's clusters are drawn.
        Some(instance) => instance.index | 1 << 31,
        None if sorted && !same(i, i.checked_sub(1)) && !same(i, Some(i + 1)) => 0,
        None => COUNTED,
    });
    let mut seen: BTreeMap<(EntityId, &AssetRef), u32> = BTreeMap::new();
    for (d, out) in draws.iter().zip(&mut out) {
        if *out == COUNTED && d.instance.is_none() {
            let n = seen.entry((d.entity, &d.mesh)).or_insert(0);
            *out = *n;
            *n += 1;
        }
    }
    out
}

fn shadow_key(casters: u64, cascades: &[Cascade], resolution: u32, maps: &[(Texture, u32)]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    casters.hash(&mut h);
    resolution.hash(&mut h);
    maps.hash(&mut h);
    cascades
        .iter()
        .for_each(|c| hash_matrix(&c.view_proj, &mut h));
    h.finish()
}

impl Renderer {
    /// The fragment stage of each particle material with a graph the frame's effects draw with
    /// (M21 21.47); one that doesn't compile is left out (warned), so it draws unshaded.
    fn particle_fragments(
        &mut self,
        device: &dyn Device,
        effects: &[concordia_sparx::engine::EffectInstance],
        decoded: &BTreeMap<concordia_assets::AssetRef, concordia_sparx::format::Effect>,
    ) -> BTreeMap<concordia_assets::AssetRef, crate::sparx::draw::ShadedFragment> {
        let mut out = BTreeMap::new();
        let used = effects
            .iter()
            .filter_map(|i| decoded.get(&i.effect))
            .flat_map(crate::assets::effect_materials);
        for reference in used {
            if out.contains_key(&reference) {
                continue;
            }
            let Some(shader) = self
                .programs
                .shape(&reference)
                .and_then(crate::shape::ProgramShape::shader)
                .cloned()
            else {
                continue;
            };
            match self.pipelines.sprite_fragment(device, &shader) {
                Ok(f) => {
                    out.insert(reference, f);
                }
                Err(e) => {
                    tracing::warn!(target: "concordia::vfx", material = %reference, error = %e, "particle material graph not compiled; drawn unshaded");
                }
            }
        }
        out
    }
}

/// Places each particle draw among the blended draws (after the opaque ones, which `draws` lists
/// first) by its instance's view depth, back to front as `instance_data` orders them; a particle
/// draw follows the surfaces at its own depth (V5).
fn merge_particles(
    draws: &mut Vec<Draw>,
    depths: &[f32],
    particles: Vec<crate::sparx::effects::ParticleDraw>,
) {
    let opaque = draws.iter().take_while(|d| !d.blend).count();
    let blended: Vec<(f32, Draw)> = depths[opaque..]
        .iter()
        .copied()
        .zip(draws.drain(opaque..))
        .collect();
    // Mesh particles are opaque: they join the opaque draws (after them, writing depth).
    let (solid, particles): (Vec<_>, Vec<_>) = particles.into_iter().partition(|p| p.opaque);
    draws.extend(solid.into_iter().map(|p| Draw {
        pipeline: p.pipeline,
        push: p.push,
        vertices: 0,
        instances: 0,
        batch: (p.pipeline, u32::MAX, u32::MAX, u32::MAX),
        first: 0,
        blend: false,
        command: Some(p.command),
    }));
    let mut particles: Vec<((f32, i32), Draw)> = particles
        .into_iter()
        .map(|p| {
            let draw = Draw {
                pipeline: p.pipeline,
                push: p.push,
                vertices: 0,
                instances: 0,
                batch: (p.pipeline, u32::MAX, u32::MAX, u32::MAX),
                first: 0,
                blend: true,
                command: Some(p.command),
            };
            ((p.depth, p.order), draw)
        })
        .collect();
    particles.sort_by(|a, b| a.0.0.total_cmp(&b.0.0).then(a.0.1.cmp(&b.0.1)));
    let mut particles = particles.into_iter().peekable();
    for (depth, draw) in blended {
        while let Some((_, p)) = particles.next_if(|((d, _), _)| *d < depth) {
            draws.push(p);
        }
        draws.push(draw);
    }
    draws.extend(particles.map(|(_, p)| p));
}

/// The diffuse ambient SH9 in nits: the environment's ambient light over its sky's SH9 (M21
/// 21.44).
fn ambient_sh(
    env: &concordia_render_types::Environment,
    l: &crate::environment::EnvLighting,
) -> [[f32; 3]; 9] {
    env.ambient.irradiance_sh(&l.sh, &l.upper, env.intensity)
}
