//! The render module: render components and `capture.screenshot` (headless, offscreen).

use std::sync::Arc;

use concordia_api::{
    ApiError, ApiErrorKind, Audience, CallCtx, EncodedImage, Engine, EngineModule, EntityRef,
    Method, MethodInfo, WorldSel,
};
use concordia_assets::AssetDb;

use crate::assets::AssetKind;
use concordia_command::Actor;
use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use concordia_rhi::RhiError;
use concordia_shaders::ShaderCompiler;
use concordia_terra::SimClock;
use serde::{Deserialize, Serialize};

use std::collections::{BTreeMap, BTreeSet};

use concordia_assets::AssetRef;

pub use crate::frame_log::FrameRecord;
use crate::frame_log::{FrameLog, push_frame, remove_frame, unix_ms};
use crate::orbit::{OrbitCamera, Preset};
use crate::thread::{RenderThread, SceneUpdate, TransientChanges, ViewportFrame};
use crate::{Image, MemoryAssets, RenderError, RenderRequest, RenderWorld, Renderer};
use crate::{SceneCache, SceneDelta};

/// Creates the GPU device on first use (so engines start without one).
pub use concordia_rhi::DeviceFactory;

/// Registers render components and `capture.screenshot`.
pub struct RenderModule {
    factory: DeviceFactory,
    /// Compiles (or, in a packaged game, looks up) every shader the renderer draws with (19.2).
    compiler: Arc<dyn ShaderCompiler>,
    /// The project's closure budget (None: the platform's).
    closure_budget: Option<crate::ClosureBudget>,
    /// Time each pass of every frame (`render.stats` `passes`).
    perf_mode: bool,
    /// Replay the particle draws in perf mode even where they're timed in place (M7 7.0b2).
    draw_replay: bool,
    /// Draw meshes with meshlets through the meshlet path (ADR-0100).
    meshlets: bool,
    /// The meshlet path's GPU culling (M4 4.4).
    culling: crate::Culling,
    /// Pixels of error a mesh's level of detail may show (`[render] mesh_lod_threshold`; 21.89).
    lod_threshold: f32,
    /// The fewest pixels across an object is drawn at (`[render] min_object_pixels`; M7 7.0d).
    min_object_pixels: f32,
    /// The temporal resolve (M4 4.6; `[render] temporal`, `upscale`).
    temporal: crate::temporal::Temporal,
    /// The sun's shadows (M4 4.7; `[render] shadows`, `[render.vsm]`).
    shadows: crate::vsm::Shadows,
    /// Diffuse GI (M4 4.8; `[render] gi`, `[render.probes]`).
    gi: crate::gi::Gi,
    /// The fog volume (M9 9.8a2; `[render.fog]`).
    fog: crate::fog::FogSettings,
    /// Where Sparx's read-back counts go (`vfx.stats`; M11 11.11b).
    vfx_telemetry: Option<Arc<crate::sparx::SparxTelemetry>>,
    /// What edit views ask for poses (M12 12.6a, ADR-0262).
    pose_sources: concordia_anim::PoseSources,
    /// What the rig overlay, control picks and control drags ask for rigs (M12 12.13a).
    rig_views: Option<Arc<dyn concordia_anim::RigViewSource>>,
    /// What lays out 3D text (M21 21.19; none: text is not drawn).
    text_layout: Option<Arc<dyn concordia_render_types::sprite::TextLayout>>,
}

impl std::fmt::Debug for RenderModule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RenderModule").finish_non_exhaustive()
    }
}

impl RenderModule {
    /// A module that renders on devices from `factory`, its shaders from `compiler` (the
    /// project's `slangc` behind its DDC in development, the pack's in a packaged game).
    pub fn new(factory: DeviceFactory, compiler: Arc<dyn ShaderCompiler>) -> Self {
        Self {
            factory,
            compiler,
            closure_budget: None,
            perf_mode: false,
            draw_replay: false,
            meshlets: true,
            culling: crate::Culling::default(),
            lod_threshold: concordia_render_types::DEFAULT_LOD_THRESHOLD,
            min_object_pixels: 0.0,
            temporal: Default::default(),
            shadows: Default::default(),
            gi: Default::default(),
            fog: Default::default(),
            vfx_telemetry: None,
            pose_sources: Default::default(),
            rig_views: None,
            text_layout: None,
        }
    }

    /// Lays out 3D text (`TextRender`) with `layout` (the UI's `WorldText`; M21 21.19).
    pub fn with_text_layout(
        self,
        layout: Arc<dyn concordia_render_types::sprite::TextLayout>,
    ) -> Self {
        Self {
            text_layout: Some(layout),
            ..self
        }
    }

    /// Adds `source` to what edit views ask for the poses of characters (e.g. solved rigs); play
    /// views never ask it.
    pub fn with_pose_source(self, source: Arc<dyn concordia_anim::PoseSource>) -> Self {
        Self {
            pose_sources: self.pose_sources.with(source),
            ..self
        }
    }

    /// Asks `source` for the rigs the rig overlay draws, `viewport.pick` hits and `viewport.gizmo`
    /// drags (M12 12.13a); without one, there are no rig views.
    pub fn with_rig_view_source(self, source: Arc<dyn concordia_anim::RigViewSource>) -> Self {
        Self {
            rig_views: Some(source),
            ..self
        }
    }

    /// Publishes Sparx's particle counts, read back two frames late, to `telemetry` (the same
    /// one the `vfx` module reads for `vfx.stats`).
    pub fn with_vfx_telemetry(self, telemetry: Arc<crate::sparx::SparxTelemetry>) -> Self {
        Self {
            vfx_telemetry: Some(telemetry),
            ..self
        }
    }

    /// Sets the fog volume (`[render.fog]`; on, 160 × 90 × 64 froxels to 100 m by default).
    pub fn with_fog(self, fog: crate::fog::FogSettings) -> Self {
        Self { fog, ..self }
    }

    /// Sets the sun's shadows (`[render] shadows`, `[render.vsm]`; `csm` by default).
    pub fn with_shadows(self, shadows: crate::vsm::Shadows) -> Self {
        Self { shadows, ..self }
    }

    /// Sets diffuse GI (`[render] gi`, `gi_tier`, `[render.probes]`; off by default).
    pub fn with_gi(self, gi: crate::gi::Gi) -> Self {
        Self { gi, ..self }
    }

    /// Sets the temporal resolve (`[render] temporal`, `upscale`; off by default).
    pub fn with_temporal(self, temporal: crate::temporal::Temporal) -> Self {
        Self { temporal, ..self }
    }

    /// Turns the meshlet path's GPU culling on (the default) or off (`[render] culling`).
    pub fn with_culling(self, on: bool) -> Self {
        let culling = match on {
            true => crate::Culling::default(),
            false => crate::Culling::OFF,
        };
        Self { culling, ..self }
    }

    /// Sets the pixels of error a mesh's level of detail may show at bias 1 (`[render]
    /// mesh_lod_threshold`; 1 by default, 0 draws every mesh in full; M21 21.89).
    pub fn with_lod_threshold(self, lod_threshold: f32) -> Self {
        Self {
            lod_threshold,
            ..self
        }
    }

    /// Sets the fewest pixels across an object is drawn at (`[render] min_object_pixels`; 0, the
    /// default, draws every size; M7 7.0d).
    pub fn with_min_object_pixels(self, min_object_pixels: f32) -> Self {
        Self {
            min_object_pixels,
            ..self
        }
    }

    /// Turns the meshlet path on (the default) or off (`[render] meshlets`).
    pub fn with_meshlets(self, meshlets: bool) -> Self {
        Self { meshlets, ..self }
    }

    /// Turns perf mode on: every frame's passes are timed (`concordia perf run`, perf tests).
    pub fn with_perf_mode(self, perf_mode: bool) -> Self {
        Self { perf_mode, ..self }
    }

    /// In perf mode, replays the particle draws to time them even where the device times them
    /// in place (`[render] draw_replay`; checking M7 7.0b2's replay against the in-place spans).
    pub fn with_draw_replay(self, draw_replay: bool) -> Self {
        Self {
            draw_replay,
            ..self
        }
    }

    /// Lowers the platform's closure budget to the project's (`[render] closure_budget`); a
    /// budget above the platform's is ignored with a warning.
    pub fn with_closure_budget(self, closure_budget: Option<crate::ClosureBudget>) -> Self {
        Self {
            closure_budget,
            ..self
        }
    }
}

/// Engine-lifetime state: the device factory and, once something renders, the render thread.
pub(crate) struct RenderState {
    factory: DeviceFactory,
    compiler: Arc<dyn ShaderCompiler>,
    closure_budget: Option<crate::ClosureBudget>,
    perf_mode: bool,
    draw_replay: bool,
    meshlets: bool,
    culling: crate::Culling,
    lod_threshold: f32,
    min_object_pixels: f32,
    /// The temporal resolve, as set by the project or `render.set_temporal`.
    temporal: crate::temporal::Temporal,
    /// The player's resolution scale, as applied (M21 21.33).
    resolution_scale: crate::temporal::ResolutionScale,
    /// The player's quality, as applied (M19): a ceiling on `gi` and the drawn resolution.
    quality: crate::Quality,
    /// Paces play-viewport redraws to the applied frame-rate limit (M21 21.33).
    pacer: crate::pacing::FramePacer,
    /// The sun's shadows, as set by the project or `render.set_shadows`.
    shadows: crate::vsm::Shadows,
    /// Diffuse GI, as set by the project.
    gi: crate::gi::Gi,
    /// The fog volume, as set by the project or `render.set_fog`.
    fog: crate::fog::FogSettings,
    /// Where Sparx's read-back counts go.
    vfx_telemetry: Option<Arc<crate::sparx::SparxTelemetry>>,
    /// What edit views ask for poses.
    pose_sources: Arc<concordia_anim::PoseSources>,
    /// What rig overlays, control picks and control drags ask for rigs.
    pub(crate) rig_views: Option<Arc<dyn concordia_anim::RigViewSource>>,
    /// What lays out 3D text.
    text_layout: Option<Arc<dyn concordia_render_types::sprite::TextLayout>>,
    thread: Option<RenderThread>,
    /// Whether a host attached the editor's native viewport.
    surface: bool,
    /// Meshes and textures already sent to the render thread (it keeps them).
    shipped: BTreeSet<AssetRef>,
    /// Each imported asset sent, with its kind and asset generation then (re-sent when it moves).
    generations: BTreeMap<AssetRef, (AssetKind, u64)>,
    /// What the render thread last saw of the edit and play worlds, and the material preview.
    scenes: [SceneCache; crate::thread::SCENE_SLOTS],
    /// Recent native-viewport frames (for `viewport.stats`), keyed by frame number.
    frames: FrameLog,
    /// Queued perf frames (`render.perf_frame`, `render.perf_results`; M8 8.13).
    perf_log: crate::perf_frames::PerfLog,
    next_frame: Arc<std::sync::atomic::AtomicU64>,
    /// The editor's camera (`viewport.navigate`).
    pub(crate) camera: SharedCamera,
    /// The native viewport's last size and world, so navigation can re-present it.
    pub(crate) viewport: Option<(u32, u32, Option<WorldSel>)>,
    /// The native viewport's last scale factor (physical per logical pixel).
    pub(crate) viewport_scale: f32,
    /// What the native viewport is drawn from (the editor camera, or a scene camera).
    pub(crate) source: Source,
    /// What the editor draws over the viewport (`viewport.overlays`).
    pub(crate) overlays: crate::Overlays,
    /// Where the gizmo is (its entity and world position), shared with `ViewportControl`.
    pub(crate) anchor: GizmoAnchor,
    /// The gizmo drag in progress (`viewport.gizmo`).
    pub(crate) gizmo: Option<crate::gizmo::GizmoDrag>,
    /// The last frame drawn (`render.stats`), recorded by the render thread.
    pub(crate) last: crate::stats::LastFrame,
}

impl EngineModule for RenderModule {
    fn name(&self) -> &'static str {
        "render"
    }

    fn register_types(
        &self,
        registry: &mut concordia_reflect::TypeRegistry,
    ) -> Result<(), concordia_reflect::RegistryError> {
        crate::register_types(registry)
    }

    fn templates(&self) -> Vec<concordia_api::Template> {
        crate::templates::templates()
    }

    fn methods(&self) -> Vec<MethodInfo> {
        vec![
            MethodInfo::of::<CaptureScreenshot>(),
            MethodInfo::of::<crate::preview::MaterialPreview>(),
            MethodInfo::of::<crate::preview::AnimRender>(),
            MethodInfo::of::<crate::preview::AnimGraphPreview>(),
            MethodInfo::of::<ViewportPick>(),
            MethodInfo::of::<ViewportDrop>(),
            MethodInfo::of::<ViewportPresent>(),
            MethodInfo::of::<ViewportStats>(),
            MethodInfo::of::<ViewportNavigate>(),
            MethodInfo::of::<crate::pointer::ViewportPointerRay>(),
            MethodInfo::of::<ViewportOverlays>(),
            MethodInfo::of::<crate::gizmo::ViewportGizmo>(),
            MethodInfo::of::<crate::stats::RenderStatsGet>(),
            MethodInfo::of::<crate::temporal::RenderSetTemporal>(),
            MethodInfo::of::<crate::vsm::RenderSetShadows>(),
            MethodInfo::of::<crate::gi::RenderSetGi>(),
            MethodInfo::of::<crate::fog::RenderSetFog>(),
            MethodInfo::of::<crate::perf_frames::RenderPerfFrame>(),
            MethodInfo::of::<crate::perf_frames::RenderPerfResults>(),
        ]
    }

    /// A native viewport showing the play world redraws on every simulation tick (the render
    /// thread keeps the frame-rate limit).
    fn after_sim(&self, engine: &mut Engine) {
        let Some(state) = engine.state::<RenderState>() else {
            return;
        };
        let Some((width, height, Some(WorldSel::play))) = state.viewport.filter(|_| state.surface)
        else {
            return;
        };
        let look = look_for(&state.source, state.camera.view());
        let scale = state.viewport_scale;
        let target = PresentTarget {
            width,
            height,
            world: Some(WorldSel::play),
            seq: None,
            input_time_ms: None,
            tick: play_tick(engine),
            scale,
        };
        if let Err(e) = queue_present(engine, look, target) {
            tracing::warn!(target: "concordia::render", error = %e.message, "play viewport redraw failed");
        }
    }

    /// Gives the play world a GPU draw queue (M21 21.57): its material draws into render
    /// targets run on the render thread's device instead of the UI module's CPU painter.
    fn start_play(
        &self,
        world: &mut concordia_terra::World,
    ) -> Result<concordia_api::PlaySetup, ApiError> {
        world.insert_resource(concordia_assets::GpuDraws::default());
        Ok(concordia_api::PlaySetup::default())
    }

    /// Frees the ended play session's transient assets on the render thread (M21 21.8).
    fn stop_play(&self, engine: &mut Engine, _: &mut concordia_terra::World) {
        let Some(state) = engine.state_mut::<RenderState>() else {
            return;
        };
        let released = crate::transient::take_all(&mut state.generations, &mut state.shipped);
        if released.is_empty() {
            return;
        }
        if let Some(Err(e)) = state.thread.as_ref().map(|t| t.release(released)) {
            tracing::warn!(target: "concordia::render", error = %e, "freeing the play session's transient assets failed");
        }
    }

    fn engine_state(&self) -> Option<Box<dyn std::any::Any + Send>> {
        Some(Box::new(RenderState {
            factory: self.factory.clone(),
            compiler: Arc::clone(&self.compiler),
            closure_budget: self.closure_budget,
            perf_mode: self.perf_mode,
            draw_replay: self.draw_replay,
            meshlets: self.meshlets,
            culling: self.culling,
            lod_threshold: self.lod_threshold,
            min_object_pixels: self.min_object_pixels,
            temporal: self.temporal,
            resolution_scale: Default::default(),
            quality: Default::default(),
            pacer: Default::default(),
            shadows: self.shadows,
            gi: self.gi,
            fog: self.fog,
            vfx_telemetry: self.vfx_telemetry.clone(),
            pose_sources: Arc::new(self.pose_sources.clone()),
            rig_views: self.rig_views.clone(),
            text_layout: self.text_layout.clone(),
            thread: None,
            surface: false,
            shipped: BTreeSet::new(),
            generations: BTreeMap::new(),
            scenes: Default::default(),
            frames: FrameLog::default(),
            perf_log: crate::perf_frames::PerfLog::default(),
            next_frame: Arc::default(),
            camera: SharedCamera::default(),
            viewport: None,
            viewport_scale: 1.0,
            source: Source::Editor,
            overlays: crate::Overlays::default(),
            anchor: GizmoAnchor::default(),
            gizmo: None,
            last: {
                let last = crate::stats::LastFrame::default();
                if let (Some(t), Ok(mut l)) = (&self.vfx_telemetry, last.lock()) {
                    l.set_telemetry(Arc::clone(t));
                }
                last
            },
        }))
    }
}

/// Render a camera's view offscreen at any size (independent of any window) and return a PNG.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct CaptureScreenshot;

/// `capture.screenshot` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct CaptureScreenshotParams {
    /// Camera entity; default: the highest-priority Camera.
    #[serde(default)]
    pub camera: Option<EntityRef>,
    /// Render from this viewpoint instead of a camera entity (the editor's view).
    #[serde(default)]
    pub view: Option<crate::View>,
    /// Width in pixels (default 768 × 432, sized for an agent's context; ask for more when detail matters).
    #[serde(default = "default_width")]
    #[reflect(default = 768, range(min = 1.0, max = 8192.0))]
    pub width: u32,
    /// Height in pixels.
    #[serde(default = "default_height")]
    #[reflect(default = 432, range(min = 1.0, max = 8192.0))]
    pub height: u32,
    /// Which world to render: edit (default) or play.
    #[serde(default)]
    pub world: Option<WorldSel>,
    /// Who is asking (attribution in the log only).
    #[serde(default)]
    pub actor: Option<Actor>,
    /// Draw a debug view instead of the lit image, e.g. "wireframe" or "normals" (see ViewMode).
    #[serde(default)]
    pub view_mode: Option<crate::ViewMode>,
    /// Draw the editor overlays (`viewport.overlays`: selection, gizmo) on top.
    #[serde(default)]
    pub overlays: Option<bool>,
    /// Draw every posed skeleton's bones on top (play world), whatever the editor overlays are.
    #[serde(default)]
    pub skeleton: Option<bool>,
    /// Draw rig controls, chains and targets on top (e.g. {"entities": ["<id>"], "show":
    /// ["controls", "chains"]}), in place of the editor overlays' rig overlay.
    #[serde(default)]
    pub rig: Option<crate::RigOverlay>,
    /// Debug layers to draw on top, e.g. ["navmesh"]; an unknown name's error lists the layers.
    #[serde(default)]
    pub debug: Option<Vec<String>>,
    /// Draw the in-game UI (default true).
    #[serde(default)]
    pub ui: Option<bool>,
    /// The UI's pixels per logical pixel (0.25..=8; default 1).
    #[serde(default)]
    #[reflect(range(min = 0.25, max = 8.0))]
    pub ui_scale: Option<f32>,
    /// With temporal on, frames rendered at this pose before reading back (default: a whole
    /// jitter cycle, so the image is converged; 1: one frame).
    #[serde(default)]
    #[reflect(range(min = 1.0, max = 256.0))]
    pub temporal_frames: Option<u32>,
    /// Continue offscreen view `history`'s temporal history (and its virtual shadow maps' view)
    /// instead of settling a fresh one: `temporal_frames` frames (default 1) at this pose, each
    /// building on the last capture of the same view. For measuring temporal artefacts, such as a
    /// moving shadow's trail, and for a second view (M10 10.0).
    #[serde(default)]
    pub history: Option<u64>,
}

fn default_width() -> u32 {
    768
}

/// What a capture draws on top: the editor overlays if asked, plus the skeletons and its own rig
/// overlay if asked.
fn capture_overlays(engine: &Engine, p: &CaptureScreenshotParams) -> Option<crate::Overlays> {
    let mut overlays = (p.overlays == Some(true))
        .then(|| engine.state::<RenderState>().map(|s| s.overlays.clone()))
        .flatten();
    if p.skeleton == Some(true) {
        overlays
            .get_or_insert_with(crate::Overlays::default)
            .skeleton = true;
    }
    if let Some(rig) = &p.rig {
        overlays.get_or_insert_with(crate::Overlays::default).rig = Some(rig.clone());
    }
    overlays
}

fn default_height() -> u32 {
    432
}

/// Unknown debug layer names, as an `InvalidParams` error listing the known ones.
fn check_layers(engine: &Engine, names: &[String]) -> Result<(), ApiError> {
    let known = engine.debug_layers();
    match names.iter().find(|n| !known.contains(&n.as_str())) {
        Some(name) => Err(ApiError::new(
            ApiErrorKind::InvalidParams,
            format!("unknown debug layer {name:?}; the layers are {known:?}"),
        )
        .at("/debug")),
        None => Ok(()),
    }
}

/// The geometry of each named layer (once each, in order) in `world`; unknown names are skipped.
fn layer_geometry(
    engine: &Engine,
    names: &[String],
    world: WorldSel,
) -> Vec<concordia_api::DebugGeometry> {
    let mut seen = std::collections::BTreeSet::new();
    names
        .iter()
        .filter(|n| seen.insert(n.as_str()))
        .filter_map(|n| engine.debug_geometry(n, world))
        .collect()
}

/// A capture's in-game UI: none when `ui` is false, else every module's at `ui_scale`.
fn capture_ui(
    engine: &mut Engine,
    p: &CaptureScreenshotParams,
) -> Result<concordia_api::UiDrawList, ApiError> {
    if p.ui == Some(false) {
        return Ok(concordia_api::UiDrawList::default());
    }
    let scale = p.ui_scale.unwrap_or(1.0);
    if !(scale.is_finite() && (0.25..=8.0).contains(&scale)) {
        return Err(ApiError::new(
            ApiErrorKind::InvalidParams,
            format!("ui_scale {scale} must be in [0.25, 8]"),
        )
        .at("/ui_scale"));
    }
    let layers = capture_layers(engine, p);
    let world = p.world.unwrap_or_default();
    let clip_from_world = {
        let w = engine.world(world)?;
        let requested = p.camera.as_ref().map(|c| c.resolve(w)).transpose()?;
        crate::pointer::ui_camera(w, requested, p.view.as_ref(), p.width, p.height)
    };
    let frame = concordia_api::UiFrame {
        width: p.width,
        height: p.height,
        scale,
        bounds: layers.iter().any(|l| l == concordia_api::UI_BOUNDS_LAYER),
        clip_from_world,
        gpu_materials: true,
    };
    Ok(engine.ui_draw(world, &frame))
}

/// A capture's layers: its own `debug`, plus the viewport's when it draws the editor overlays.
fn capture_layers(engine: &Engine, p: &CaptureScreenshotParams) -> Vec<String> {
    let mut names = p.debug.clone().unwrap_or_default();
    if p.overlays == Some(true)
        && let Some(state) = engine.state::<RenderState>()
    {
        names.extend(state.overlays.debug.iter().cloned());
    }
    names
}

/// `capture.screenshot` result (MCP returns `image` as image content).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct CaptureScreenshotResult {
    /// The PNG.
    pub image: EncodedImage,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// The rendered world's simulation tick (0 for the edit world).
    pub sim_tick: u64,
    /// Captures rendered by this engine so far (this one included).
    pub frame: u64,
}

impl Method for CaptureScreenshot {
    const NAME: &'static str = "capture.screenshot";
    const MUTATES: bool = false;
    type Params = CaptureScreenshotParams;
    type Result = CaptureScreenshotResult;

    fn call(
        engine: &mut Engine,
        ctx: &CallCtx,
        p: CaptureScreenshotParams,
    ) -> Result<CaptureScreenshotResult, ApiError> {
        let (image, sim_tick, frame) = capture_image(engine, &p)?;
        let actor = ctx
            .actor
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default();
        tracing::debug!(target: "concordia::render", actor, width = p.width, height = p.height, sim_tick, frame, "captured screenshot");
        Ok(CaptureScreenshotResult {
            image: encoded(&image)?,
            width: image.width,
            height: image.height,
            sim_tick,
            frame,
        })
    }
}

/// Renders a capture offscreen: the image, the world's sim tick and the renderer's frame.
fn capture_image(
    engine: &mut Engine,
    p: &CaptureScreenshotParams,
) -> Result<(Image, u64, u64), ApiError> {
    if p.camera.is_some() && p.view.is_some() {
        return Err(ApiError::new(
            ApiErrorKind::InvalidParams,
            "pass either camera or view, not both",
        )
        .at("/view"));
    }
    p.view.as_ref().map(check_view).transpose()?;
    if p.history == Some(crate::renderer::CAPTURE_VIEW) {
        return Err(ApiError::new(
            ApiErrorKind::InvalidParams,
            "history u64::MAX is the settled captures' own view; pick another",
        )
        .at("/history"));
    }
    check_layers(engine, p.debug.as_deref().unwrap_or_default())?;
    let debug = layer_geometry(
        engine,
        &capture_layers(engine, p),
        p.world.unwrap_or_default(),
    );
    let ui = capture_ui(engine, p)?;
    let overlays = capture_overlays(engine, p);
    let rigs = crate::rig_views::for_overlays(engine, overlays.as_ref(), p.world);
    let world = engine.world(p.world.unwrap_or_default())?;
    let camera = p.camera.as_ref().map(|c| c.resolve(world)).transpose()?;
    let sim_tick = world.resource::<SimClock>().map_or(0, |c| c.tick.0);
    let request = RenderRequest {
        camera,
        view: p.view.clone(),
        width: p.width,
        height: p.height,
        overlays,
        view_mode: p.view_mode.unwrap_or_default(),
        debug,
        rigs,
        ui,
    };
    let scene = scene_update(engine, p.world.unwrap_or_default(), None)?;
    let slot = scene.slot;
    let captured = render_thread(engine).and_then(|t| {
        t.capture(scene, request, (p.temporal_frames, p.history))
            .map_err(api_error)
    });
    let (image, frame) = captured.inspect_err(|_| forget_scene(engine, slot))?;
    Ok((image, sim_tick, frame))
}

/// Sets the renderer's temporal resolve for the rest of the session (`render.set_temporal`).
pub(crate) fn set_temporal(
    engine: &mut Engine,
    temporal: crate::temporal::Temporal,
) -> Result<(), ApiError> {
    let state = engine
        .state_mut::<RenderState>()
        .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "the render module has no state"))?;
    state.temporal = temporal;
    match &state.thread {
        Some(thread) => thread.set_temporal(temporal).map_err(api_error),
        None => Ok(()),
    }
}

/// Sets the player's resolution scale (0.25 to 2; above 1 renders natively) for the rest of the
/// session (M21 21.33; Unreal's `SetResolutionScaleNormalized`, applied by the app from the play
/// world's applied settings).
pub fn set_resolution_scale(engine: &mut Engine, scale: f32) -> Result<(), ApiError> {
    let scale = crate::temporal::ResolutionScale::new(scale)
        .map_err(|e| ApiError::new(ApiErrorKind::InvalidParams, e.to_string()))?;
    let state = engine
        .state_mut::<RenderState>()
        .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "the render module has no state"))?;
    state.resolution_scale = scale;
    state.send_scale()
}

/// Sets the player's quality level (0 low to 4 cinematic) for the rest of the session: a ceiling
/// on the project's GI tier and, at low and medium, on a dense display's resolution (M19).
pub fn set_quality(engine: &mut Engine, level: u8) -> Result<(), ApiError> {
    let quality = crate::Quality::new(level)
        .map_err(|e| ApiError::new(ApiErrorKind::InvalidParams, e.to_string()))?;
    let state = engine
        .state_mut::<RenderState>()
        .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "the render module has no state"))?;
    if state.quality == quality {
        return Ok(());
    }
    state.quality = quality;
    state.send_gi()?;
    state.send_fog()?;
    state.send_scale()
}

/// The quality level in effect.
pub fn quality(engine: &Engine) -> Option<crate::Quality> {
    engine.state::<RenderState>().map(|s| s.quality)
}

impl RenderState {
    /// The scale frames render at: the player's, as the quality limits it on this display.
    fn drawn_scale(&self) -> crate::temporal::ResolutionScale {
        self.quality
            .limit_scale(self.resolution_scale, self.viewport_scale)
    }

    fn send_scale(&self) -> Result<(), ApiError> {
        match &self.thread {
            Some(thread) => thread
                .set_resolution_scale(self.drawn_scale())
                .map_err(api_error),
            None => Ok(()),
        }
    }

    /// Sends the renderer the GI that runs: the project's, as the quality limits it.
    fn send_gi(&self) -> Result<(), ApiError> {
        match &self.thread {
            Some(thread) => thread
                .set_gi(self.quality.limit_gi(self.gi))
                .map_err(api_error),
            None => Ok(()),
        }
    }

    /// Sends the renderer the fog volume that runs: the session's, as the quality limits it.
    fn send_fog(&self) -> Result<(), ApiError> {
        match &self.thread {
            Some(thread) => thread
                .set_fog(self.quality.limit_fog(self.fog))
                .map_err(api_error),
            None => Ok(()),
        }
    }
}

/// Limits the viewport's frames to `fps` per second (0: no limit) for the rest of the
/// session (M21 21.33; Unreal's `SetFrameRateLimit`).
pub fn set_frame_rate_limit(engine: &mut Engine, fps: f32) -> Result<(), ApiError> {
    let state = engine
        .state_mut::<RenderState>()
        .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "the render module has no state"))?;
    state
        .pacer
        .set_limit(fps)
        .map_err(|e| ApiError::new(ApiErrorKind::InvalidParams, e.to_string()))?;
    match &state.thread {
        Some(thread) => thread.set_pace(state.pacer).map_err(api_error),
        None => Ok(()),
    }
}

/// The primary GPU's name, once something has rendered (M21 21.58; Unreal's
/// `GetPrimaryGPUBrand`).
pub fn gpu_name(engine: &Engine) -> Option<String> {
    let state = engine.state::<RenderState>()?;
    state.thread.as_ref().map(|t| t.gpu().to_owned())
}

/// The play view as PNG bytes (M21 21.58; Unreal's `FScreenshotRequest::RequestScreenshot`):
/// `world`'s scene camera with its in-game UI, at the native viewport's last size (1280×720
/// without one).
pub fn capture_view_png(engine: &mut Engine, world: WorldSel) -> Result<Vec<u8>, ApiError> {
    let (width, height) = engine
        .state::<RenderState>()
        .and_then(|s| s.viewport)
        .map_or((1280, 720), |(w, h, _)| {
            (w.clamp(1, 8192), h.clamp(1, 8192))
        });
    let params = CaptureScreenshotParams {
        camera: None,
        view: None,
        width,
        height,
        world: Some(world),
        actor: None,
        view_mode: None,
        overlays: None,
        skeleton: None,
        rig: None,
        debug: None,
        ui: Some(true),
        ui_scale: None,
        temporal_frames: None,
        history: None,
    };
    let (image, _, _) = capture_image(engine, &params)?;
    concordia_api::png_rgba8(image.width, image.height, &image.rgba)
        .map_err(|e| ApiError::new(ApiErrorKind::Internal, e))
}

/// The resolution scale and frame-rate limit in effect.
pub fn display_settings(engine: &Engine) -> Option<(f32, f32)> {
    let state = engine.state::<RenderState>()?;
    Some((state.resolution_scale.get(), state.pacer.limit()))
}

/// The fog volume as the session runs it.
pub(crate) fn fog(engine: &mut Engine) -> Result<crate::fog::FogSettings, ApiError> {
    engine
        .state_mut::<RenderState>()
        .map(|s| s.fog)
        .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "the render module has no state"))
}

/// Sets the fog volume for the rest of the session (`render.set_fog`).
pub(crate) fn set_fog(engine: &mut Engine, fog: crate::fog::FogSettings) -> Result<(), ApiError> {
    let state = engine
        .state_mut::<RenderState>()
        .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "the render module has no state"))?;
    state.fog = fog;
    state.send_fog()
}

/// Diffuse GI as the session runs it.
pub(crate) fn gi(engine: &mut Engine) -> Result<crate::gi::Gi, ApiError> {
    engine
        .state_mut::<RenderState>()
        .map(|s| s.gi)
        .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "the render module has no state"))
}

/// Sets diffuse GI for the rest of the session (`render.set_gi`); returns what now runs.
pub(crate) fn set_gi(
    engine: &mut Engine,
    technique: crate::gi::GiTechnique,
    tier: Option<crate::gi::GiTier>,
    settings: Option<crate::gi::GiSettings>,
) -> Result<crate::gi::Gi, ApiError> {
    let state = engine
        .state_mut::<RenderState>()
        .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "the render module has no state"))?;
    state.gi.technique = technique;
    state.gi.tier = tier;
    if let Some(s) = settings {
        state.gi.settings = s;
    }
    state.send_gi()?;
    Ok(state.gi)
}

/// Sets the sun's shadow technique, and sized lights' soft shadows when given, for the rest of the
/// session (`render.set_shadows`).
pub(crate) fn set_shadow_technique(
    engine: &mut Engine,
    technique: crate::vsm::ShadowTechnique,
    soft: Option<crate::vsm::SoftShadows>,
) -> Result<(), ApiError> {
    let state = engine
        .state_mut::<RenderState>()
        .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "the render module has no state"))?;
    state.shadows.technique = technique;
    if let Some(soft) = soft {
        state.shadows.vsm.soft_shadows = soft;
    }
    match &state.thread {
        Some(thread) => thread.set_shadows(state.shadows).map_err(api_error),
        None => Ok(()),
    }
}

/// Whether perf mode is on, and the queued perf frames' log.
pub(crate) fn perf_state(
    engine: &mut Engine,
) -> Result<(bool, crate::perf_frames::PerfLog), ApiError> {
    engine
        .state_mut::<RenderState>()
        .map(|s| (s.perf_mode, s.perf_log.clone()))
        .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "the render module has no state"))
}

/// The render thread, started on first use (with its device and renderer).
pub(crate) fn render_thread(engine: &mut Engine) -> Result<&RenderThread, ApiError> {
    let ddc = engine.project().join(".concordia/ddc");
    let state = engine
        .state_mut::<RenderState>()
        .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "the render module has no state"))?;
    if state.thread.is_none() {
        let (factory, budget) = (state.factory.clone(), state.closure_budget);
        let compiler = Arc::clone(&state.compiler);
        let switches = (
            state.perf_mode,
            state.meshlets,
            state.culling,
            state.temporal,
            state.shadows,
            state.quality.limit_gi(state.gi),
            state.quality.limit_fog(state.fog),
        );
        let last = state.last.clone();
        let telemetry = state.vfx_telemetry.clone();
        let draw_replay = state.draw_replay;
        let lod_threshold = state.lod_threshold;
        let min_object_pixels = state.min_object_pixels;
        let resolution_scale = state.drawn_scale();
        let text_layout = state.text_layout.clone();
        state.thread = Some(
            RenderThread::spawn(
                move || {
                    let mut renderer = make_renderer(&factory, compiler, ddc, budget, switches)?;
                    renderer.set_draw_replay(draw_replay);
                    renderer.set_lod_threshold(lod_threshold)?;
                    renderer.set_min_object_pixels(min_object_pixels)?;

                    renderer.set_resolution_scale(resolution_scale);
                    if let Some(t) = telemetry {
                        renderer.set_vfx_telemetry(t);
                    }
                    if let Some(layout) = text_layout {
                        renderer.set_text_layout(layout);
                    }
                    Ok(renderer)
                },
                last,
            )
            .map_err(api_error)?,
        );
        if let Some(thread) = &state.thread {
            thread.set_pace(state.pacer).map_err(api_error)?;
        }
    }
    state
        .thread
        .as_ref()
        .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "the render thread did not start"))
}

/// A renderer compiling through `compiler`, its generated sources in the project's DDC (`ddc`),
/// with the project's closure budget.
fn make_renderer(
    factory: &DeviceFactory,
    compiler: Arc<dyn ShaderCompiler>,
    ddc: std::path::PathBuf,
    closure_budget: Option<crate::ClosureBudget>,
    (perf_mode, meshlets, culling, temporal, shadows, gi, fog): (
        bool,
        bool,
        crate::Culling,
        crate::temporal::Temporal,
        crate::vsm::Shadows,
        crate::gi::Gi,
        crate::fog::FogSettings,
    ),
) -> Result<Renderer, RenderError> {
    let device = factory().map_err(RenderError::Gpu)?;
    let mut renderer = Renderer::new(Arc::from(device), Box::new(compiler))?;
    renderer.set_closure_budget(closure_budget);
    renderer.set_perf_mode(perf_mode);
    renderer.set_meshlets(meshlets);
    renderer.set_culling(culling);
    renderer.set_temporal(temporal);
    renderer.set_shadows(shadows.technique);
    renderer.set_vsm_settings(shadows.vsm)?;
    renderer.set_gi(gi)?;
    renderer.set_fog(fog)?;
    renderer.set_material_shader_dir(
        concordia_core::ddc::Ddc::new(ddc.clone())
            .root()
            .join("material-shaders"),
    );
    renderer.set_sparx_kernel_store(concordia_sparx::codegen::KernelStore::in_ddc(
        &concordia_core::ddc::Ddc::new(ddc),
    ));
    Ok(renderer)
}

/// The changes to world `sel` since the render thread last saw it, with the asset data they need.
/// On error the scene is forgotten, so the next update is complete.
pub(crate) fn scene_update(
    engine: &mut Engine,
    sel: WorldSel,
    tick: Option<std::time::Duration>,
) -> Result<SceneUpdate, ApiError> {
    let slot = match sel {
        WorldSel::edit => 0,
        WorldSel::play => 1,
    };
    let mut cache = engine
        .state_mut::<RenderState>()
        .map(|s| std::mem::take(&mut s.scenes[slot]))
        .unwrap_or_default();
    let poses = edit_poses(engine, sel);
    let delta = engine
        .world(sel)
        .map(|w| cache.update_with(w, poses.as_deref().map(|p| p as _)));
    if let Some(state) = engine.state_mut::<RenderState>() {
        state.scenes[slot] = cache;
    }
    let delta = delta?;
    let steps = particle_steps(engine, sel);
    let time = engine
        .world(sel)
        .ok()
        .and_then(|w| w.resource::<concordia_terra::SimClock>())
        .map_or(0.0, |c| c.time as f32);
    let mut update = shipped_update(
        engine,
        slot,
        delta,
        tick,
        steps,
        &mut MemoryAssets::default(),
    )?;
    update.time = time;
    Ok(update)
}

/// A world's delta as a render-thread update: with the asset data it needs that the thread
/// lacks, looked up in `extra` (assets of the caller's own, such as a preview's) before the
/// project's. A failure forgets the slot, so the next update is complete.
pub(crate) fn shipped_update(
    engine: &mut Engine,
    slot: usize,
    delta: SceneDelta,
    tick: Option<std::time::Duration>,
    particle_steps: (Vec<concordia_sparx::engine::ParticleStep>, usize),
    extra: &mut MemoryAssets,
) -> Result<SceneUpdate, ApiError> {
    let changed = match &delta {
        SceneDelta::Full(items) => RenderWorld::assemble(items.values().map(|i| &**i)),
        SceneDelta::Changes { upserts, .. } => {
            RenderWorld::assemble(upserts.iter().map(|(_, i)| &**i))
        }
    };
    match ship(engine, slot, &changed, extra) {
        Ok((assets, transient)) => Ok(SceneUpdate {
            slot,
            delta,
            assets,
            tick,
            time: 0.0,
            particle_steps,
            transient,
        }),
        Err(e) => {
            forget_scene(engine, slot);
            Err(e)
        }
    }
}

/// The scene cache of `slot`, taken out of the module's state (put it back with
/// [`put_scene_cache`]).
pub(crate) fn take_scene_cache(engine: &mut Engine, slot: usize) -> SceneCache {
    engine
        .state_mut::<RenderState>()
        .map(|s| std::mem::take(&mut s.scenes[slot]))
        .unwrap_or_default()
}

/// Puts `slot`'s scene cache back.
pub(crate) fn put_scene_cache(engine: &mut Engine, slot: usize, cache: SceneCache) {
    if let Some(state) = engine.state_mut::<RenderState>() {
        state.scenes[slot] = cache;
    }
}

/// The pose sources world `sel`'s views ask: the module's for the edit world (when it has any),
/// none for play, whose poses are its own.
fn edit_poses(engine: &Engine, sel: WorldSel) -> Option<Arc<concordia_anim::PoseSources>> {
    let sources = &engine.state::<RenderState>()?.pose_sources;
    (sel == WorldSel::edit && !sources.is_empty()).then(|| Arc::clone(sources))
}

/// The play world's particle steps since the last update, and the catch-up limit (M11 11.8);
/// none for the edit world, which never simulates particles.
fn particle_steps(
    engine: &Engine,
    sel: WorldSel,
) -> (Vec<concordia_sparx::engine::ParticleStep>, usize) {
    let play = match sel {
        WorldSel::play => engine.play_state::<concordia_sparx::engine::VfxPlay>(),
        WorldSel::edit => None,
    };
    match play {
        Some(play) => (
            play.take_frame().steps,
            play.max_catch_up_ticks().get() as usize,
        ),
        None => (Vec::new(), 0),
    }
}

/// Drops what the render thread is believed to hold of a world (its next update is complete).
pub(crate) fn forget_scene(engine: &mut Engine, slot: usize) {
    if let Some(state) = engine.state_mut::<RenderState>() {
        state.scenes[slot] = SceneCache::default();
    }
}

/// The asset data `world` needs that the render thread has not been sent yet, plus imported
/// meshes, materials and textures whose content changed since they were sent (hot reload,
/// `material.set`, `asset.import`), and, for the play world, its transient assets' changes
/// (M21 21.8: released ones, range updates, and changed ones re-sent whole).
fn ship(
    engine: &mut Engine,
    slot: usize,
    world: &RenderWorld,
    extra: &mut MemoryAssets,
) -> Result<(MemoryAssets, TransientChanges), ApiError> {
    let (mut shipped, mut generations) = engine
        .state_mut::<RenderState>()
        .map(|s| {
            (
                std::mem::take(&mut s.shipped),
                std::mem::take(&mut s.generations),
            )
        })
        .unwrap_or_default();
    let (db, play) = engine.state_and_play_mut::<AssetDb>();
    let draws = play
        .as_deref()
        .filter(|_| slot == crate::thread::PLAY_SLOT)
        .and_then(|w| w.resource::<concordia_assets::GpuDraws>())
        .map(concordia_assets::GpuDraws::take)
        .unwrap_or_default();
    let transient = play
        .filter(|_| slot == crate::thread::PLAY_SLOT)
        .and_then(|w| w.resource::<concordia_assets::TransientSession>())
        .map(|s| &s.assets);
    let (mut changes, stale) = match transient {
        Some(t) => crate::transient::changes(&mut generations, &mut shipped, t),
        None => Default::default(),
    };
    let held = |r: &AssetRef| shipped.contains(r);
    let sources = Sources {
        extra,
        db,
        transient,
    };
    let resolved = sources.resolve((world, &draws), &held, &mut generations, stale);
    changes.draws = draws;
    if let Ok(assets) = &resolved {
        shipped.extend(assets.refs().cloned());
    }
    if let Some(state) = engine.state_mut::<RenderState>() {
        state.shipped = shipped;
        state.generations = generations;
    }
    resolved.map(|a| (a, changes)).map_err(api_error)
}

/// Where a scene update's assets come from, first to last: the caller's own (a preview's), the
/// play world's transient assets, then the project's (or only the built-ins without one).
struct Sources<'a> {
    extra: &'a mut MemoryAssets,
    db: Option<&'a mut AssetDb>,
    transient: Option<&'a concordia_assets::TransientAssets>,
}

impl Sources<'_> {
    /// What `world` and render-target `draws` need that isn't `held`, plus `stale` assets and the imported ones whose
    /// content moved on, re-sent; notes each one's generation in `generations`.
    fn resolve(
        mut self,
        (world, draws): (&RenderWorld, &[concordia_assets::MaterialDraw]),
        held: &dyn Fn(&AssetRef) -> bool,
        generations: &mut crate::transient::Generations,
        mut stale: Vec<(AssetRef, AssetKind)>,
    ) -> Result<MemoryAssets, RenderError> {
        if let Some(db) = self.db.as_deref() {
            stale.extend(stale_assets(generations, db));
        }
        let assets = {
            let mut builtins = concordia_assets::Builtin;
            let base: &mut dyn crate::AssetSource = match self.db.as_deref_mut() {
                Some(db) => db,
                None => &mut builtins,
            };
            let mut over;
            let rest: &mut dyn crate::AssetSource = match self.transient {
                Some(t) => {
                    over = t.over(base);
                    &mut over
                }
                None => base,
            };
            let mut source = crate::assets::Layered {
                top: self.extra,
                rest: &mut *rest,
            };
            let mut assets = crate::resolve(world, &mut source, held)?;
            crate::assets::add_draws(&mut assets, draws, &mut source, held)?;
            let changed = crate::assets::reload(&stale, rest, &|r| held(r) || assets.contains(r))?;
            assets.merge(changed);
            assets
        };
        note_generations(&assets, self.db.as_deref(), self.transient, generations);
        Ok(assets)
    }
}

/// Sent assets whose asset was re-imported with new content.
fn stale_assets(
    generations: &BTreeMap<AssetRef, (AssetKind, u64)>,
    db: &AssetDb,
) -> Vec<(AssetRef, AssetKind)> {
    generations
        .iter()
        .filter(|(r, (_, sent))| asset_id(r).is_some_and(|id| db.generation(id) != *sent))
        .map(|(r, (kind, _))| (r.clone(), *kind))
        .collect()
}

/// Records the kind and generation of every imported or transient asset in `assets`.
fn note_generations(
    assets: &MemoryAssets,
    db: Option<&AssetDb>,
    transient: Option<&concordia_assets::TransientAssets>,
    into: &mut BTreeMap<AssetRef, (AssetKind, u64)>,
) {
    for (reference, kind) in assets.kinds() {
        let generation = match (asset_id(reference), db) {
            (Some(id), Some(db)) => Some(db.generation(id)),
            _ => crate::transient::generation(transient, reference),
        };
        if let Some(generation) = generation {
            into.insert(reference.clone(), (kind, generation));
        }
    }
}

fn asset_id(reference: &AssetRef) -> Option<concordia_core::id::AssetId> {
    reference.id()
}

/// Deterministic PNG bytes (RGBA8, default compression).
/// The image as a PNG result.
pub(crate) fn encoded(image: &Image) -> Result<EncodedImage, ApiError> {
    EncodedImage::from_rgba8(image.width, image.height, &image.rgba)
        .map_err(|e| ApiError::new(ApiErrorKind::Internal, e))
}

/// Maps renderer errors to API errors agents can act on.
pub(crate) fn api_error(error: RenderError) -> ApiError {
    let message = error.to_string();
    match error {
        RenderError::NoCamera => ApiError::new(ApiErrorKind::InvalidParams, message)
            .suggest(["spawn an entity with Transform and Camera components".to_owned()]),
        RenderError::UnknownCamera(_) => ApiError::new(ApiErrorKind::InvalidParams, message)
            .suggest(["query.run with {\"with\": [\"Camera\"]} lists cameras".to_owned()])
            .at("/camera"),
        RenderError::InvalidSize { .. } => {
            ApiError::new(ApiErrorKind::InvalidParams, message).at("/width")
        }
        RenderError::InvalidCamera(_) | RenderError::Asset { .. } => {
            ApiError::new(ApiErrorKind::ValueInvalid, message)
        }
        RenderError::Gpu(RhiError::NoDevice { .. }) => {
            ApiError::new(ApiErrorKind::GpuUnavailable, message).suggest([
                "run `concordia gpu-probe`; rendering needs Metal (macOS) in M1".to_owned(),
            ])
        }
        _ => ApiError::new(ApiErrorKind::Internal, message),
    }
}

/// The entity whose mesh is under pixel (x, y) of a width×height image rendered from `view` (nearest first; bounds-based).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ViewportPick;

/// `viewport.pick` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ViewportPickParams {
    /// The viewpoint.
    pub view: crate::View,
    /// Pixel column (0 = left).
    pub x: u32,
    /// Pixel row (0 = top).
    pub y: u32,
    /// Image width in pixels.
    #[reflect(range(min = 1.0, max = 8192.0))]
    pub width: u32,
    /// Image height in pixels.
    #[reflect(range(min = 1.0, max = 8192.0))]
    pub height: u32,
    /// Which world: edit (default) or play.
    #[serde(default)]
    pub world: Option<WorldSel>,
}

/// `viewport.pick` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ViewportPickResult {
    /// The entity hit, or null.
    pub entity: Option<String>,
    /// Its depth along the view direction from the eye.
    pub distance: Option<f32>,
    /// The rig control hit (drawn by the rig overlay; it hits before the meshes), or null.
    #[serde(default)]
    pub control: Option<PickedControl>,
}

/// A rig control `viewport.pick` hit (M12 12.13a).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct PickedControl {
    /// The character.
    pub entity: String,
    /// The control's name.
    pub control: String,
}

impl Method for ViewportPick {
    const NAME: &'static str = "viewport.pick";
    const MUTATES: bool = false;
    type Params = ViewportPickParams;
    type Result = ViewportPickResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: ViewportPickParams,
    ) -> Result<ViewportPickResult, ApiError> {
        check_view(&p.view)?;
        check_pixel(p.x, p.y, p.width, p.height)?;
        if let Some(hit) =
            crate::rig_views::pick(engine, &p.view, (p.x, p.y), (p.width, p.height), p.world)
        {
            return Ok(ViewportPickResult {
                entity: Some(hit.entity.to_string()),
                distance: Some(hit.depth),
                control: Some(PickedControl {
                    entity: hit.entity.to_string(),
                    control: hit.control,
                }),
            });
        }
        let hit = with_bounds(engine, p.world, |snapshot, bounds| {
            crate::pick(snapshot, &p.view, (p.x, p.y), (p.width, p.height), bounds)
        })?;
        Ok(ViewportPickResult {
            entity: hit.map(|h| h.entity.to_string()),
            distance: hit.map(|h| h.depth),
            control: None,
        })
    }
}

/// Where an item dropped at pixel (x, y) of a width×height image from `view` lands: on the mesh under it (bounds-based), else on the ground plane (y = 0), else at the view's focus distance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ViewportDrop;

/// `viewport.drop` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ViewportDropResult {
    /// The landing point in world space.
    pub position: [f32; 3],
    /// The entity it lands on, or null (the ground or empty space).
    pub entity: Option<String>,
}

impl Method for ViewportDrop {
    const NAME: &'static str = "viewport.drop";
    const MUTATES: bool = false;
    type Params = ViewportPickParams;
    type Result = ViewportDropResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: ViewportPickParams,
    ) -> Result<ViewportDropResult, ApiError> {
        check_view(&p.view)?;
        check_pixel(p.x, p.y, p.width, p.height)?;
        let landing = with_bounds(engine, p.world, |snapshot, bounds| {
            crate::landing(snapshot, &p.view, (p.x, p.y), (p.width, p.height), bounds)
        })?;
        Ok(ViewportDropResult {
            position: landing.point.to_array(),
            entity: landing.entity.map(|e| e.to_string()),
        })
    }
}

/// A pixel outside the image is a parameter error at `/x`.
fn check_pixel(x: u32, y: u32, width: u32, height: u32) -> Result<(), ApiError> {
    match x < width && y < height {
        true => Ok(()),
        false => Err(ApiError::new(
            ApiErrorKind::InvalidParams,
            format!("pixel ({x}, {y}) is outside the {width}×{height} image"),
        )
        .at("/x")),
    }
}

/// Runs `f` on a snapshot of `world` with a mesh-bounds lookup (the project's assets, else built-ins).
fn with_bounds<R>(
    engine: &mut Engine,
    world: Option<WorldSel>,
    f: impl FnOnce(
        &RenderWorld,
        &mut dyn FnMut(&AssetRef) -> Option<(Vec3, Vec3)>,
    ) -> Result<R, RenderError>,
) -> Result<R, ApiError> {
    let snapshot = RenderWorld::extract(engine.world(world.unwrap_or_default())?);
    let mut memory = MemoryAssets::default();
    let mut bounds = |mesh: &AssetRef| {
        let data = match engine.state_mut::<AssetDb>() {
            Some(db) => crate::AssetSource::mesh(db, mesh),
            None => crate::AssetSource::mesh(&mut memory, mesh),
        };
        data.ok()
            .map(|m| (Vec3::from_array(m.aabb.0), Vec3::from_array(m.aabb.1)))
    };
    f(&snapshot, &mut bounds).map_err(api_error)
}

/// A view that cannot be used is a parameter error at `/view`.
pub(crate) fn check_view(view: &crate::View) -> Result<(), ApiError> {
    view.world_matrix()
        .and_then(|_| Ok(view.projection.matrix(1.0)?))
        .map(|_| ())
        .map_err(|e| ApiError::new(ApiErrorKind::InvalidParams, e.to_string()).at("/view"))
}

/// Attaches a native window layer as the editor viewport that `viewport.present` draws into
/// (in-process hosts only; run it on the engine thread, e.g. through `EngineHandle::run`).
///
/// # Safety
/// The native object behind `target` must stay alive until [`detach_surface`] returns or the
/// engine is dropped.
pub unsafe fn attach_surface(
    engine: &mut Engine,
    target: concordia_rhi::SurfaceTarget,
) -> Result<(), ApiError> {
    // SAFETY: forwarded from the caller (the engine owns the render thread).
    unsafe { render_thread(engine)?.attach(target) }.map_err(api_error)?;
    if let Some(state) = engine.state_mut::<RenderState>() {
        state.surface = true;
    }
    Ok(())
}

/// How many frames a game's window overlaps: the GPU works on one while the next is prepared, for
/// a higher frame rate at up to a frame more input delay than the editor's one.
pub const GAME_FRAMES_IN_FLIGHT: usize = 2;

/// Sets how many presented frames may overlap (1, the default, has the least input delay).
pub fn set_frames_in_flight(engine: &mut Engine, frames: usize) -> Result<(), ApiError> {
    if !(1..=crate::Renderer::MAX_FRAMES_IN_FLIGHT).contains(&frames) {
        return Err(ApiError::new(
            ApiErrorKind::InvalidParams,
            format!(
                "frames in flight must be 1 to {}, not {frames}",
                crate::Renderer::MAX_FRAMES_IN_FLIGHT
            ),
        ));
    }
    render_thread(engine)?
        .set_frames_in_flight(frames)
        .map_err(api_error)
}

/// Tells the renderer the refresh rate (Hz) of the screen its window is on, so a game too heavy
/// for a fast screen's full rate shows evenly spaced frames; 0 means unknown.
pub fn set_display_refresh(engine: &mut Engine, hz: f64) -> Result<(), ApiError> {
    if !hz.is_finite() || hz < 0.0 {
        return Err(ApiError::new(
            ApiErrorKind::InvalidParams,
            format!("a refresh rate must be 0 (unknown) or more, not {hz}"),
        ));
    }
    render_thread(engine)?.set_refresh(hz).map_err(api_error)
}

/// Releases the native viewport surface (before its window goes away); harmless without one.
pub fn detach_surface(engine: &mut Engine) -> Result<(), ApiError> {
    let state = engine
        .state_mut::<RenderState>()
        .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "the render module has no state"))?;
    state.surface = false;
    match &state.thread {
        Some(thread) => thread.detach().map_err(api_error),
        None => Ok(()),
    }
}

/// Draw `view` into the editor's native viewport (needs a host-attached window surface; elsewhere use capture.screenshot).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ViewportPresent;

/// `viewport.present` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ViewportPresentParams {
    /// The editor's viewpoint; without one, the scene camera `camera` (or the highest-priority one).
    #[serde(default)]
    pub view: Option<crate::View>,
    /// Camera entity to draw from when there is no `view` (default: the highest-priority Camera).
    #[serde(default)]
    pub camera: Option<EntityRef>,
    /// Width in physical pixels.
    #[reflect(range(min = 1.0, max = 8192.0))]
    pub width: u32,
    /// Height in physical pixels.
    #[reflect(range(min = 1.0, max = 8192.0))]
    pub height: u32,
    /// Which world: edit (default) or play.
    #[serde(default)]
    pub world: Option<WorldSel>,
    /// Caller's tag for this view, echoed in `viewport.stats`.
    #[serde(default)]
    pub seq: Option<u64>,
    /// When the input behind this view happened (Unix ms), for input-to-photon latency.
    #[serde(default)]
    pub input_time_ms: Option<f64>,
    /// Physical pixels per logical pixel (the window's scale factor, 0.25..=8; default 1), so
    /// the in-game UI draws at the display's density.
    #[serde(default)]
    #[reflect(range(min = 0.25, max = 8.0))]
    pub scale: Option<f32>,
}

/// `viewport.present` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ViewportPresentResult {
    /// The frame is queued for the render thread, which presents the newest queued view at
    /// display pace (see `viewport.stats` for what reached the screen).
    pub presented: bool,
}

impl Method for ViewportPresent {
    const NAME: &'static str = "viewport.present";
    const MUTATES: bool = false;
    const AUDIENCE: Audience = Audience::editor;
    type Params = ViewportPresentParams;
    type Result = ViewportPresentResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: ViewportPresentParams,
    ) -> Result<ViewportPresentResult, ApiError> {
        let look = present_look(engine, &p)?;
        if !engine.state::<RenderState>().is_some_and(|s| s.surface) {
            return Err(ApiError::new(
                ApiErrorKind::InvalidRequest,
                "no native viewport is attached",
            )
            .suggest(["use capture.screenshot (the editor streams it in a browser)".to_owned()]));
        }
        let target = PresentTarget {
            width: p.width,
            height: p.height,
            world: p.world,
            seq: p.seq,
            input_time_ms: p.input_time_ms,
            tick: None,
            scale: present_scale(p.scale)?,
        };
        queue_present(engine, look, target)?;
        Ok(ViewportPresentResult { presented: true })
    }
}

/// Where and why a native-viewport frame is drawn.
pub(crate) struct PresentTarget {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) world: Option<WorldSel>,
    pub(crate) seq: Option<u64>,
    pub(crate) input_time_ms: Option<f64>,
    /// Set for redraws after a simulation tick of this length.
    pub(crate) tick: Option<std::time::Duration>,
    /// Physical pixels per logical pixel (the window's scale factor), for the UI.
    pub(crate) scale: f32,
}

/// Redraws the attached native viewport (if any) at its last size, tagged with an input.
pub(crate) fn redraw_viewport(
    engine: &mut Engine,
    seq: Option<u64>,
    input_time_ms: Option<f64>,
) -> Result<(), ApiError> {
    let Some(state) = engine.state::<RenderState>() else {
        return Ok(());
    };
    let Some((width, height, world)) = state.viewport.filter(|_| state.surface) else {
        return Ok(());
    };
    let look = look_for(&state.source, state.camera.view());
    let target = PresentTarget {
        width,
        height,
        world,
        seq,
        input_time_ms,
        tick: None,
        scale: state.viewport_scale,
    };
    queue_present(engine, look, target)
}

/// A present's UI scale: 1 unless given, refused outside 0.25..=8.
fn present_scale(scale: Option<f32>) -> Result<f32, ApiError> {
    let scale = scale.unwrap_or(1.0);
    match scale.is_finite() && (0.25..=8.0).contains(&scale) {
        true => Ok(scale),
        false => Err(ApiError::new(
            ApiErrorKind::InvalidParams,
            format!("scale {scale} must be in [0.25, 8]"),
        )
        .at("/scale")),
    }
}

/// The viewport's debug layers (`viewport.overlays`).
fn viewport_layers(engine: &Engine) -> Vec<String> {
    engine
        .state::<RenderState>()
        .map(|s| s.overlays.debug.clone())
        .unwrap_or_default()
}

/// Snapshots the world and queues a frame of `view` on the render thread.
pub(crate) fn queue_present(
    engine: &mut Engine,
    look: Look,
    t: PresentTarget,
) -> Result<(), ApiError> {
    refresh_anchor(engine);
    let scene = scene_update(engine, t.world.unwrap_or_default(), t.tick)?;
    let slot = scene.slot;
    let (camera, view, source) = match look {
        Look::View(view) => (None, Some(view), Source::Editor),
        Look::Camera(id) => (id, None, Source::Scene(id)),
    };
    let layers = viewport_layers(engine);
    let clip_from_world = engine
        .world(t.world.unwrap_or_default())
        .ok()
        .and_then(|w| crate::pointer::ui_camera(w, camera, view.as_ref(), t.width, t.height));
    let ui_frame = concordia_api::UiFrame {
        width: t.width,
        height: t.height,
        scale: t.scale,
        bounds: layers.iter().any(|l| l == concordia_api::UI_BOUNDS_LAYER),
        clip_from_world,
        gpu_materials: true,
    };
    let ui = engine.ui_draw(t.world.unwrap_or_default(), &ui_frame);
    let overlays = engine.state::<RenderState>().map(|s| s.overlays.clone());
    let rigs = crate::rig_views::for_overlays(engine, overlays.as_ref(), t.world);
    let request = RenderRequest {
        camera,
        view,
        width: t.width,
        height: t.height,
        overlays,
        view_mode: engine
            .state::<RenderState>()
            .map(|s| s.overlays.view_mode)
            .unwrap_or_default(),
        debug: layer_geometry(engine, &layers, t.world.unwrap_or_default()),
        rigs,
        ui,
    };
    let (log, id) = queue_record(engine, &t);
    if let Some(state) = engine.state_mut::<RenderState>() {
        state.viewport = Some((t.width, t.height, t.world));
        let drawn = state.drawn_scale();
        state.viewport_scale = t.scale;
        if state.drawn_scale() != drawn {
            state.send_scale()?;
        }
        state.source = source;
    }
    let frame = ViewportFrame {
        scene,
        request,
        log: log.clone(),
        id,
    };
    if let Err(e) = render_thread(engine).and_then(|t| t.present(frame).map_err(api_error)) {
        remove_frame(&log, id);
        forget_scene(engine, slot);
        return Err(e);
    }
    Ok(())
}

/// Logs a newly queued native-viewport frame.
fn queue_record(engine: &mut Engine, p: &PresentTarget) -> (FrameLog, u64) {
    let Some(state) = engine.state_mut::<RenderState>() else {
        return (FrameLog::default(), 0);
    };
    let id = state
        .next_frame
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        + 1;
    let record = FrameRecord {
        seq: p.seq,
        input_time_ms: p.input_time_ms,
        queued_ms: unix_ms(std::time::SystemTime::now()),
        cpu_ms: 0.0,
        submitted_ms: None,
        presented_ms: None,
        gpu_ms: None,
    };
    push_frame(&state.frames, id, record);
    (state.frames.clone(), id)
}

/// Recent native-viewport frames: input tag, CPU time, submission and display times.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ViewportStats;

/// `viewport.stats` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ViewportStatsParams {
    /// Empty the record after reading it.
    #[serde(default)]
    pub clear: Option<bool>,
}

/// `viewport.stats` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ViewportStatsResult {
    /// Oldest first (at most 4096).
    pub frames: Vec<FrameRecord>,
}

impl Method for ViewportStats {
    const NAME: &'static str = "viewport.stats";
    const MUTATES: bool = false;
    const AUDIENCE: Audience = Audience::editor;
    type Params = ViewportStatsParams;
    type Result = ViewportStatsResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: ViewportStatsParams,
    ) -> Result<ViewportStatsResult, ApiError> {
        let log = engine
            .state::<RenderState>()
            .map(|s| s.frames.clone())
            .unwrap_or_default();
        let mut list = log
            .lock()
            .map_err(|_| ApiError::new(ApiErrorKind::Internal, "viewport frame log poisoned"))?;
        let frames = list.iter().map(|(_, f)| f.clone()).collect();
        if p.clear == Some(true) {
            list.clear();
        }
        Ok(ViewportStatsResult { frames })
    }
}

/// Move the editor's camera (orbit, pan, zoom, presets, focus) and return its view; the native
/// viewport, if attached, is redrawn. Pass no fields to read the current view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ViewportNavigate;

/// `viewport.navigate` params (applied in order: preset, toggle_ortho, focus, orbit, look, pan, zoom,
/// fly).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct ViewportNavigateParams {
    /// Jump to a named view.
    #[serde(default)]
    pub preset: Option<Preset>,
    /// Switch between perspective and orthographic.
    #[serde(default)]
    pub toggle_ortho: Option<bool>,
    /// Orbit around this point from now on.
    #[serde(default)]
    pub focus: Option<concordia_core::math::Vec3>,
    /// Orbit by a pointer drag of [dx, dy] pixels.
    #[serde(default)]
    pub orbit: Option<[f32; 2]>,
    /// Turn the view about the eye by a pointer drag of [dx, dy] pixels (fly mode).
    #[serde(default)]
    pub look: Option<[f32; 2]>,
    /// Pan by a pointer drag of [dx, dy] pixels (needs `height`).
    #[serde(default)]
    pub pan: Option<[f32; 2]>,
    /// Viewport height in pixels, for panning.
    #[serde(default)]
    #[reflect(range(min = 1.0, max = 16384.0))]
    pub height: Option<f32>,
    /// Zoom steps: positive zooms out.
    #[serde(default)]
    pub zoom: Option<f32>,
    /// Move eye and target by [right, up, forward] metres: forward along the view, up along +Y.
    #[serde(default)]
    pub fly: Option<[f32; 3]>,
    /// Caller's input tag, echoed in `viewport.stats` for the redrawn frame.
    #[serde(default)]
    pub seq: Option<u64>,
    /// When the input happened (Unix ms).
    #[serde(default)]
    pub input_time_ms: Option<f64>,
}

/// `viewport.navigate` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ViewportNavigateResult {
    /// The camera's view after the move.
    pub view: crate::View,
}

impl Method for ViewportNavigate {
    const NAME: &'static str = "viewport.navigate";
    const MUTATES: bool = false;
    const AUDIENCE: Audience = Audience::editor;
    type Params = ViewportNavigateParams;
    type Result = ViewportNavigateResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: ViewportNavigateParams,
    ) -> Result<ViewportNavigateResult, ApiError> {
        Ok(ViewportNavigateResult {
            view: navigate(engine, &p)?,
        })
    }
}

/// Applies `p` to the editor camera, redraws the native viewport if one is attached, and returns
/// the new view (for in-process hosts' native input, and `viewport.navigate`).
pub fn navigate(engine: &mut Engine, p: &ViewportNavigateParams) -> Result<crate::View, ApiError> {
    let state = engine
        .state_mut::<RenderState>()
        .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "the render module has no state"))?;
    let view = state.camera.apply(p)?;
    let redraw = state.surface.then_some(state.viewport).flatten();
    if let Some((width, height, world)) = redraw {
        let target = PresentTarget {
            width,
            height,
            world,
            seq: p.seq,
            input_time_ms: p.input_time_ms,
            tick: None,
            scale: state.viewport_scale,
        };
        queue_present(engine, Look::View(view.clone()), target)?;
    }
    Ok(view)
}

/// The editor camera, shared with [`ViewportControl`] (which moves it off the engine thread).
#[derive(Debug, Clone, Default)]
pub(crate) struct SharedCamera(Arc<std::sync::Mutex<OrbitCamera>>);

impl SharedCamera {
    /// The current view.
    pub(crate) fn view(&self) -> crate::View {
        self.0
            .lock()
            .map(|c| c.view())
            .unwrap_or_else(|e| e.into_inner().view())
    }

    /// Applies a navigation (in order: preset, toggle_ortho, focus, orbit, pan, zoom).
    fn apply(&self, p: &ViewportNavigateParams) -> Result<crate::View, ApiError> {
        let pan_height = match (p.pan, p.height) {
            (Some(_), Some(h)) if h.is_finite() && h >= 1.0 => h,
            (Some(_), _) => {
                return Err(ApiError::new(
                    ApiErrorKind::InvalidParams,
                    "pan needs the viewport height in pixels (≥ 1)",
                )
                .at("/height"));
            }
            _ => 1.0,
        };
        let mut camera = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(preset) = p.preset {
            camera.preset(preset);
        }
        if p.toggle_ortho == Some(true) {
            camera.ortho = !camera.ortho;
        }
        if let Some(point) = p.focus.filter(|v| v.is_finite()) {
            camera.target = point;
        }
        if let Some([dx, dy]) = p.orbit {
            camera.orbit(dx, dy);
        }
        if let Some([dx, dy]) = p.look {
            camera.look(dx, dy);
        }
        if let Some([dx, dy]) = p.pan {
            camera.pan(dx, dy, pan_height);
        }
        if let Some(steps) = p.zoom {
            camera.zoom(steps);
        }
        if let Some(step) = p.fly {
            camera.fly(step);
        }
        Ok(camera.view())
    }
}

/// Moves the editor camera and redraws the native viewport without the engine thread, so a busy
/// engine (a long agent query, a big transaction) never delays navigation. The render thread
/// redraws its latest scene; world changes still arrive through the engine as usual.
#[derive(Clone)]
pub struct ViewportControl {
    camera: SharedCamera,
    anchor: GizmoAnchor,
    redraw: crate::thread::Redrawer,
    frames: FrameLog,
    next_frame: Arc<std::sync::atomic::AtomicU64>,
}

impl std::fmt::Debug for ViewportControl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ViewportControl").finish_non_exhaustive()
    }
}

impl ViewportControl {
    /// The gizmo handle under (x, y) in a `width`×`height` viewport (points), with its entity.
    pub fn gizmo_hit(
        &self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
    ) -> Option<(concordia_core::id::EntityId, crate::GizmoAxis)> {
        let anchor = (*self.anchor.lock().ok()?)?;
        crate::gizmo_pick_in(
            anchor.mode,
            &self.camera.view(),
            anchor.at,
            &anchor.basis,
            [x, y],
            (width, height),
        )
        .map(|axis| (anchor.entity, axis))
    }

    /// Like `viewport.navigate`, from any thread.
    pub fn navigate(&self, p: &ViewportNavigateParams) -> Result<crate::View, ApiError> {
        let view = self.camera.apply(p)?;
        let id = self
            .next_frame
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            + 1;
        let record = FrameRecord {
            seq: p.seq,
            input_time_ms: p.input_time_ms,
            queued_ms: unix_ms(std::time::SystemTime::now()),
            cpu_ms: 0.0,
            submitted_ms: None,
            presented_ms: None,
            gpu_ms: None,
        };
        push_frame(&self.frames, id, record);
        if self
            .redraw
            .redraw(view.clone(), self.frames.clone(), id)
            .is_err()
        {
            remove_frame(&self.frames, id);
        }
        Ok(view)
    }
}

/// The engine's [`ViewportControl`] (starting the render thread if needed).
pub fn viewport_control(engine: &mut Engine) -> Result<ViewportControl, ApiError> {
    let redraw = render_thread(engine)?.redrawer();
    let state = engine
        .state::<RenderState>()
        .ok_or_else(|| ApiError::new(ApiErrorKind::Internal, "the render module has no state"))?;
    Ok(ViewportControl {
        camera: state.camera.clone(),
        anchor: state.anchor.clone(),
        redraw,
        frames: state.frames.clone(),
        next_frame: state.next_frame.clone(),
    })
}

/// The play world's tick length, if it has a clock.
fn play_tick(engine: &Engine) -> Option<std::time::Duration> {
    let clock = engine.world(WorldSel::play).ok()?.resource::<SimClock>()?;
    Some(std::time::Duration::from_secs_f64(
        1.0 / f64::from(clock.rate.hz()),
    ))
}

/// Set what the engine draws over the editor viewport (selection outlines, the gizmo, the grid)
/// and its view mode. The native viewport redraws; captures include the overlays with
/// `overlays: true`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ViewportOverlays;

/// `viewport.overlays` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ViewportOverlaysResult {
    /// The overlays now drawn.
    pub overlays: crate::Overlays,
    /// Every debug layer the engine's modules draw (names for `debug`).
    pub layers: Vec<String>,
}

impl Method for ViewportOverlays {
    const NAME: &'static str = "viewport.overlays";
    const MUTATES: bool = false;
    const AUDIENCE: Audience = Audience::editor;
    type Params = crate::Overlays;
    type Result = ViewportOverlaysResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        p: crate::Overlays,
    ) -> Result<ViewportOverlaysResult, ApiError> {
        check_layers(engine, &p.debug)?;
        let state = engine.state_mut::<RenderState>().ok_or_else(|| {
            ApiError::new(ApiErrorKind::Internal, "the render module has no state")
        })?;
        state.overlays = p.clone();
        refresh_anchor(engine);
        redraw_viewport(engine, None, None)?;
        Ok(ViewportOverlaysResult {
            overlays: p,
            layers: engine
                .debug_layers()
                .into_iter()
                .map(str::to_owned)
                .collect(),
        })
    }
}

/// Where the shown gizmo is, shared with [`ViewportControl`] for native hit-tests.
pub(crate) type GizmoAnchor = Arc<std::sync::Mutex<Option<Anchor>>>;

/// The shown gizmo's entity, world position, mode and axes (a control's space's for a control).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Anchor {
    pub(crate) entity: concordia_core::id::EntityId,
    pub(crate) at: concordia_core::math::Vec3,
    pub(crate) mode: crate::GizmoMode,
    pub(crate) basis: crate::GizmoBasis,
}

/// Updates the shared gizmo anchor from the overlays and the viewport's world.
pub(crate) fn refresh_anchor(engine: &mut Engine) {
    let Some(state) = engine.state::<RenderState>() else {
        return;
    };
    let (anchor, gizmo) = (state.anchor.clone(), state.overlays.gizmo.clone());
    let sel = state.viewport.and_then(|(_, _, w)| w).unwrap_or_default();
    let at = gizmo.and_then(|g| {
        let (at, basis) = match &g.control {
            Some(control) => crate::rig_views::control_frame(engine, sel, g.entity, control)?,
            None => {
                let world = engine.world(sel).ok()?;
                let m = concordia_scene::builtin::world_transform(world, g.entity)?;
                (
                    m.transform_point3(concordia_core::math::Vec3::ZERO),
                    crate::WORLD_BASIS,
                )
            }
        };
        Some(Anchor {
            entity: g.entity,
            at,
            mode: g.mode,
            basis,
        })
    });
    if let Ok(mut a) = anchor.lock() {
        *a = at;
    }
}

/// What the native viewport is drawn from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    /// The editor camera (`viewport.navigate`).
    Editor,
    /// A scene camera: this one, or the highest-priority one.
    Scene(Option<concordia_core::id::EntityId>),
}

/// One frame's viewpoint.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Look {
    /// An explicit view (the editor's).
    View(crate::View),
    /// A scene camera: this one, or the highest-priority one.
    Camera(Option<concordia_core::id::EntityId>),
}

/// The viewpoint a redraw uses: the editor's `view`, or the scene camera last presented.
pub(crate) fn look_for(source: &Source, editor: crate::View) -> Look {
    match source {
        Source::Editor => Look::View(editor),
        Source::Scene(id) => Look::Camera(*id),
    }
}

/// `viewport.present`'s viewpoint: its `view`, else its (checked) scene camera.
fn present_look(engine: &Engine, p: &ViewportPresentParams) -> Result<Look, ApiError> {
    match (&p.view, &p.camera) {
        (Some(_), Some(_)) => Err(ApiError::new(
            ApiErrorKind::InvalidParams,
            "pass either view or camera, not both",
        )
        .at("/view")),
        (Some(view), None) => check_view(view).map(|()| Look::View(view.clone())),
        (None, camera) => {
            let world = engine.world(p.world.unwrap_or_default())?;
            let id = camera.as_ref().map(|c| c.resolve(world)).transpose()?;
            crate::pointer::scene_camera(world, id).map_err(api_error)?;
            Ok(Look::Camera(id))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redraws_keep_the_last_presented_source() {
        let editor = crate::View {
            eye: concordia_core::math::Vec3::Z,
            target: concordia_core::math::Vec3::ZERO,
            projection: crate::Projection::default(),
        };
        assert_eq!(
            look_for(&Source::Editor, editor.clone()),
            Look::View(editor.clone())
        );
        assert_eq!(
            look_for(&Source::Scene(None), editor.clone()),
            Look::Camera(None)
        );
        let id: concordia_core::id::EntityId =
            "018bcfe5-6800-7000-a424-0000000000a0".parse().unwrap();
        assert_eq!(
            look_for(&Source::Scene(Some(id)), editor),
            Look::Camera(Some(id))
        );
    }
}
