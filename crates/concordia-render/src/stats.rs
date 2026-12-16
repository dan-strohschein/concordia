//! `render.stats`: the last frame the renderer drew (a capture or a viewport frame), recorded by
//! the render thread. Its GPU time arrives later from the device, possibly before the record.

use std::sync::{Arc, Mutex};

use concordia_api::{ApiError, Audience, CallCtx, Engine, Method};
use concordia_reflect::Reflect;
use serde::{Deserialize, Serialize};

use crate::module::RenderState;
use concordia_assets::AssetRef;
use concordia_material::{ClosureReport, MergeKind};
use concordia_rhi::GpuTiming;

use crate::{RenderRequest, RenderStats, ViewMode};

/// What the renderer did for one frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct FrameStats {
    /// The renderer's frame number (counts captures and viewport frames).
    pub frame: u64,
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// How it was drawn.
    pub view_mode: ViewMode,
    /// CPU time to prepare, record and submit it (ms).
    pub cpu_ms: f64,
    /// GPU time of its commands (ms); null until measured, or when the device cannot tell.
    pub gpu_ms: Option<f64>,
    /// Whether its passes were timed: `off` unless perf mode is on, `unsupported` when the device
    /// cannot time passes.
    pub pass_timing: crate::perf::PassTiming,
    /// Each timed pass's GPU time, in order (empty unless `pass_timing` is `measured`, and until
    /// the GPU reports).
    pub passes: Vec<crate::perf::PassTime>,
    /// Meshes drawn.
    pub draws: u64,
    /// Meshes outside the camera's view (not drawn).
    pub culled: u64,
    /// Forward-pass draw calls (repeats are instanced).
    pub draw_calls: u64,
    /// Triangles drawn (both paths).
    pub triangles: u64,
    /// How opaque static geometry reached the rasterizer: `forward`, or `compute_indirect` or
    /// `mesh_shader` when meshes with meshlets took a meshlet path (ADR-0100).
    pub raster_path: RasterPath,
    /// What the meshlet path drew in the forward pass.
    pub meshlets: MeshletCounts,
    /// Point and spot lights in the world.
    pub punctual_lights: u64,
    /// Decals drawn (M21 21.18).
    pub decals: u64,
    /// Decals past the frame's cap, not drawn.
    pub dropped_decals: u64,
    /// Instanced meshes' instances and clusters (M21 21.11).
    pub instances: InstanceCounts,
    /// The sun's shadow maps were reused from the previous frame.
    pub shadows_cached: bool,
    /// GPU memory the device has allocated, in bytes (null if the device cannot tell).
    pub memory_bytes: Option<u64>,
    /// Bytes of asset data uploaded: new meshes, textures and LUTs, and transient assets'
    /// range and region updates.
    pub asset_upload_bytes: u64,
    /// Closures a pixel may evaluate (the platform's budget, or the project's lower one).
    pub closure_budget: u8,
    /// This frame's materials that were simplified to fit the closure budget.
    pub downgraded_materials: Vec<MaterialDowngrade>,
    /// What the temporal resolve did: the backend that ran, the internal and output sizes, the
    /// jitter phase, and whether history started fresh (M4 4.6).
    pub temporal: crate::temporal::TemporalStats,
    /// The sun's shadows: the technique that ran (and why `vsm` fell back) and the virtual shadow
    /// maps' page counts (M4 4.7).
    pub shadows: crate::vsm::ShadowStats,
    /// Garments: how many the GPU deformed, their vertices and what was uploaded (M8 8.10a).
    pub cloth: crate::ClothStats,
    /// Diffuse GI: the technique that ran, whether it traced with ray queries, and its passes
    /// (M9 9.0b2).
    pub gi: crate::gi::GiStats,
    /// Particles (M11 11.11b): totals only, null when the frame had no effects (`vfx.stats`
    /// has each instance).
    pub vfx: Option<VfxFrameStats>,
    /// The post stack (M16 16.7a): each `post.*` pass's GPU time against the 0.8 ms `post` line
    /// (reported, never asserted; timed in perf mode) and the camera's live post settings.
    pub post: crate::post_stats::PostStats,
}

/// A frame's particle totals.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub struct VfxFrameStats {
    /// Effect instances simulated.
    pub instances: u64,
    /// Instance emitters simulated.
    pub emitters: u64,
    /// Particles alive, as last read back (null until the first read, two frames in).
    pub alive: Option<u64>,
    /// Spawns refused for want of a slot so far, summed over the instances last read back.
    pub dropped: Option<u64>,
    /// The frame `alive` and `dropped` describe.
    pub counts_frame: Option<u64>,
    /// The particle work's GPU time (whole µs), each part when the frame was timed (perf mode).
    pub gpu_us: VfxGpuTime,
}

/// A frame's particle GPU time (whole µs, since `RenderStats` is `Eq`): the passes, and the draws
/// inside the forward pass.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub struct VfxGpuTime {
    /// `sparx.simulate`.
    pub simulate: Option<u64>,
    /// `sparx.sort`.
    pub sort: Option<u64>,
    /// The particle draws (sprites, ribbons, meshes): the sum of their spans in the forward pass
    /// when `draw_timing` is `measured`, the replay pass's time when it is `replayed`.
    pub draw: Option<u64>,
    /// How the draws were timed: `measured` in place, `replayed` in a pass of their own (devices
    /// that can't time inside a pass, M7 7.0b2), `unsupported`, or `off`.
    pub draw_timing: concordia_sparx::engine::DrawTiming,
}

/// How the frame's opaque static geometry reached the rasterizer (ADR-0100).
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum RasterPath {
    /// Every draw went through the M1 forward path (no draw took the meshlet path).
    #[default]
    forward,
    /// Meshlets were expanded by a compute pass and drawn with indirect draws.
    compute_indirect,
    /// Meshlets were drawn by object and mesh shaders (mesh-task draws).
    mesh_shader,
}

/// Instanced meshes in a frame (M21 21.11): their instances (each also a draw, counted in
/// `draws` or `culled`) and the clusters the CPU frustum test classified.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub struct InstanceCounts {
    /// Instances drawn or culled this frame.
    pub instances: u64,
    /// Clusters of instances.
    pub clusters: u64,
    /// Clusters no view needed: outside the camera's view and casting no shadow into it (their
    /// instances culled without a test each).
    pub clusters_culled: u64,
    /// Instances expanded into draws for the frame's views (the rest cost nothing per instance).
    pub expanded: u64,
}

/// What the meshlet path drew in the frame's forward pass, and what GPU culling removed on the way
/// (M4 4.4). The GPU's counts come from the latest frame read back (a viewport frame's arrive
/// when it retires).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub struct MeshletCounts {
    /// Instances with at least one meshlet drawn (in the camera's view).
    pub instances: u64,
    /// Meshlets drawn.
    pub meshlets: u64,
    /// Triangles in those meshlets (not the padded draws).
    pub triangles: u64,
    /// Indirect draws issued (one per pipeline and material, on the compute path).
    pub indirect_draws: u64,
    /// Mesh-task draws issued (one per pipeline and material, on the mesh-shader path).
    pub mesh_draws: u64,
    /// Meshlets of every instance in the camera's buckets, before culling.
    pub candidates: u64,
    /// Candidates whose instance's box is in the camera's view.
    pub after_instance_frustum: u64,
    /// Those whose own sphere is in the view too.
    pub after_frustum: u64,
    /// Those with a triangle that may face the camera (the normal-cone test).
    pub after_cone: u64,
    /// Those not hidden behind the HZB (two-pass occlusion; `after_cone` without it).
    pub after_occlusion: u64,
    /// Meshlets drawn in pass 1 (all of them without two-pass occlusion).
    pub drawn_early: u64,
    /// Meshlets drawn in pass 2 (two-pass occlusion).
    pub drawn_late: u64,
    /// Meshlets drawn into the sun's shadow cascades (each culled for its cascade).
    pub shadow_meshlets: u64,
}

/// A material simplified to fit the closure budget.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct MaterialDowngrade {
    /// The material asset.
    pub material: String,
    /// Closures before.
    pub before: u64,
    /// Closures after.
    pub after: u64,
    /// Merges in the order they were made.
    pub merges: Vec<ClosureMergeStats>,
}

/// One merge: the operator node made into a slab, the two slabs it combined and what was lost.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct ClosureMergeStats {
    /// The operator node.
    pub node: String,
    /// The operator collapsed: horizontal (a mix) or vertical (a layer).
    pub kind: MergedOperator,
    /// The merged slabs: `[a, b]` or `[top, bottom]`.
    pub slabs: Vec<String>,
    /// Inputs that could not be kept, as `node.field`.
    pub dropped: Vec<String>,
}

/// The operator a merge collapsed.
#[allow(non_camel_case_types)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub enum MergedOperator {
    /// A horizontal mix.
    horizontal,
    /// A vertical layer.
    vertical,
}

/// The last frame's stats, its timed passes' names, and GPU timing that arrived before its frame
/// was recorded.
#[derive(Debug, Default)]
pub(crate) struct Last {
    frame: Option<FrameStats>,
    timed_passes: Vec<String>,
    early_gpu: Option<(u64, GpuTiming)>,
    /// Where the particle passes' times also go (`vfx.stats`).
    telemetry: Option<Arc<crate::sparx::SparxTelemetry>>,
}

impl Last {
    /// Fills the recorded frame's GPU time and pass times from `timing`.
    fn apply(&mut self, timing: &GpuTiming) {
        if let Some(frame) = self.frame.as_mut() {
            frame.gpu_ms = timing.total_ms;
            frame.passes = crate::perf::pass_times(&self.timed_passes, timing);
            frame.post.time(&frame.passes);
            let pass = |name: &str| {
                frame
                    .passes
                    .iter()
                    .find(|p| p.name == name)
                    .map(|p| p.gpu_ms * 1000.0)
            };
            let (simulate, sort) = (
                pass(crate::sparx::SIMULATE_PASS),
                pass(crate::sparx::SORT_PASS),
            );
            if let Some(vfx) = frame.vfx.as_mut() {
                let timing = vfx.gpu_us.draw_timing;
                // A timed frame with no particle draw in view drew nothing: 0 µs.
                let draw = match timing {
                    concordia_sparx::engine::DrawTiming::measured => {
                        Some(pass(crate::sparx::DRAW_SPAN).unwrap_or(0.0))
                    }
                    concordia_sparx::engine::DrawTiming::replayed => {
                        Some(pass(crate::sparx::REPLAY_PASS).unwrap_or(0.0))
                    }
                    _ => None,
                };
                let whole = |us: Option<f64>| us.map(|us| us.round() as u64);
                vfx.gpu_us.simulate = whole(simulate);
                vfx.gpu_us.sort = whole(sort);
                vfx.gpu_us.draw = whole(draw);
                if let Some(t) = &self.telemetry {
                    t.set_timing(simulate, sort, draw, timing);
                }
            }
        }
    }

    /// Particle pass times also go to `telemetry`.
    pub(crate) fn set_telemetry(&mut self, telemetry: Arc<crate::sparx::SparxTelemetry>) {
        self.telemetry = Some(telemetry);
    }
}

/// Shared between the engine (reads) and the render thread (writes).
pub(crate) type LastFrame = Arc<Mutex<Last>>;

/// Records frame `number`, drawn for `request` in `cpu_ms`.
pub(crate) fn record(
    last: &LastFrame,
    number: u64,
    request: &RenderRequest,
    stats: RenderStats,
    cpu_ms: f64,
    renderer: &crate::Renderer,
) {
    let Ok(mut last) = last.lock() else { return };
    let early = match last.early_gpu.take() {
        Some((n, timing)) if n == number => Some(timing),
        _ => None,
    };
    last.timed_passes = stats.timed_passes;
    last.frame = Some(FrameStats {
        frame: number,
        width: request.width,
        height: request.height,
        view_mode: request.view_mode,
        cpu_ms,
        gpu_ms: None,
        pass_timing: stats.pass_timing,
        passes: Vec::new(),
        draws: stats.draws as u64,
        culled: stats.culled as u64,
        draw_calls: stats.draw_calls as u64,
        triangles: stats.triangles,
        raster_path: stats.raster_path,
        meshlets: stats.meshlets,
        punctual_lights: stats.punctual_lights as u64,
        decals: stats.decals as u64,
        dropped_decals: stats.dropped_decals as u64,
        instances: stats.instances,
        shadows_cached: stats.shadows_cached,
        memory_bytes: stats.memory_bytes,
        asset_upload_bytes: stats.asset_upload_bytes,
        closure_budget: renderer.closure_budget().get(),
        downgraded_materials: renderer
            .closure_reports()
            .iter()
            .map(|(material, report)| downgrade(material, report))
            .collect(),
        temporal: stats.temporal,
        shadows: stats.shadows,
        cloth: stats.cloth,
        gi: stats.gi,
        vfx: stats.vfx,
        post: crate::post_stats::PostStats::new(&renderer.post_settings()),
    });
    if let Some(timing) = early {
        last.apply(&timing);
    }
}

fn downgrade(material: &AssetRef, report: &ClosureReport) -> MaterialDowngrade {
    MaterialDowngrade {
        material: material.to_string(),
        before: report.before as u64,
        after: report.after as u64,
        merges: report
            .merges
            .iter()
            .map(|m| ClosureMergeStats {
                node: m.node.clone(),
                kind: match m.kind {
                    MergeKind::Horizontal => MergedOperator::horizontal,
                    MergeKind::Vertical => MergedOperator::vertical,
                },
                slabs: m.slabs.to_vec(),
                dropped: m.dropped.clone(),
            })
            .collect(),
    }
}

/// Fills in frame `number`'s GPU time when the device reports it.
pub(crate) fn gpu_callback(last: LastFrame, number: u64) -> concordia_rhi::GpuTimeCallback {
    Box::new(move |timing| {
        let Ok(mut last) = last.lock() else { return };
        match last.frame.as_ref() {
            Some(f) if f.frame == number => last.apply(&timing),
            _ => last.early_gpu = Some((number, timing)),
        }
    })
}

/// Report the last frame the renderer drew (a capture or the editor viewport): its size, view
/// mode, CPU and GPU time, draws, culled meshes, triangles and GPU memory.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RenderStatsGet;

/// `render.stats` params.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
#[serde(deny_unknown_fields)]
pub struct RenderStatsParams {}

/// `render.stats` result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Reflect)]
pub struct RenderStatsResult {
    /// The last frame (null before the first capture or viewport frame).
    pub frame: Option<FrameStats>,
}

impl Method for RenderStatsGet {
    const NAME: &'static str = "render.stats";
    const MUTATES: bool = false;
    const AUDIENCE: Audience = Audience::agent;
    type Params = RenderStatsParams;
    type Result = RenderStatsResult;

    fn call(
        engine: &mut Engine,
        _: &CallCtx,
        _: RenderStatsParams,
    ) -> Result<RenderStatsResult, ApiError> {
        let frame = engine
            .state::<RenderState>()
            .and_then(|s| s.last.lock().ok().and_then(|l| l.frame.clone()));
        Ok(RenderStatsResult { frame })
    }
}
