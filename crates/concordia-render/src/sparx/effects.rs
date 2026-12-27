//! Sparx in the frame (M11 11.8): the renderer's effects. Each frame, the extracted
//! `EffectInstance`s and the queued particle steps (`VfxPlay::take_frame`, carried by the scene
//! update) become `sparx.simulate` (11.6b's [`SparxSim`]), `sparx.sort` and one indirect sprite
//! draw per visible instance and renderer, placed among the translucent pass's blended draws by
//! the instance's bounds centroid (V5). Definitions are generated and compiled on first sight,
//! through the renderer's shader compiler (so its cache). An edited effect (a re-import) is a new
//! definition that replaces the emitter's last one (11.11b): with the same layout it adopts the
//! old pool, so particles carry on under the new kernels; otherwise the old pool is freed and the
//! emitter restarts empty. An emitter whose new content fails keeps its last good definition (or,
//! never having had one, is reported once and left out). Each frame's counters go to the
//! telemetry ring. A frame without effects records nothing here.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use concordia_assets::{AssetRef, Material};
use concordia_core::id::EntityId;
use concordia_core::math::{Mat4, Vec3};
use concordia_material::{ClosureBudget, ClosureReport};
use concordia_rhi::{
    Buffer, BufferDesc, BufferUsage, Command, Device, MemoryLocation, Pipeline, SampleCount,
    Texture,
};
use concordia_shaders::ShaderCompiler;
use concordia_sparx::Effect;
use concordia_sparx::codegen::{KernelInputs, KernelStore, ModuleCode};
use concordia_sparx::engine::{EffectInstance, ParticleStep, instance_inputs};
use concordia_sparx::format::{Blend, RendererDesc, SimSpace, SortMode, Value};
use concordia_sparx::interface::{
    FrameData, InstanceInputs, SceneDepthInputs, SdfClipmapInputs, TransformHistory,
};
use concordia_sparx::module_import::ProjectModule;

use super::draw::{SparxDrawPush, SpritePipelines, SpriteRow, SpriteStyle};
use super::pool::{all_access, barrier, draw_access};
use super::ribbon::{RibbonInput, RibbonPasses, ribbon_row, slice_draw as ribbon_draw};
use super::sort::{SortPipelines, SparxSortPush};
use super::{
    DefinitionId, FrameInput, InterfaceResources, SimInstance, SparxKernelCompiler, SparxSim,
};
use crate::RenderError;
use crate::cull::Frustum;
use crate::gpu::Uploads;

/// The graph pass that sorts particles (after `sparx.simulate`, before the forward pass).
pub const SORT_PASS: &str = "sparx.sort";
/// The timer spans around runs of particle draws inside the forward pass (perf mode, on devices
/// that time draws): one summed entry in the frame's pass times, nested in `forward`, and
/// `gpu_us.draw`.
pub const DRAW_SPAN: &str = "sparx.draw";

/// How sprite draws are issued: by the finalized indirect arguments, or (the vertex-pulling
/// check, V2; tests only) directly with alive counts read back first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpriteDraws {
    /// `DrawIndirect` (the runtime's only path).
    #[default]
    Indirect,
    /// `Draw` with each slice's alive count, read back before recording (a host wait).
    Direct,
}

/// What the frame's particles add: the simulation's and the sort's commands, the draws and the
/// buffers to keep until the GPU is done.
#[derive(Debug, Default)]
pub(crate) struct ParticleFrame {
    pub(crate) simulate: Vec<Command>,
    pub(crate) sort: Vec<Command>,
    pub(crate) draws: Vec<ParticleDraw>,
    pub(crate) keep: Vec<Buffer>,
    /// Replaced definitions' pipelines, destroyed when this frame retires.
    pub(crate) retired_pipelines: Vec<Pipeline>,
    /// The frame's totals for `render.stats`.
    pub(crate) stats: crate::stats::VfxFrameStats,
    /// The draws casting into the lights' transmittance layers (M10 10.3b).
    pub(crate) casters: Vec<super::shadow::ParticleCaster>,
}

/// One instance's sprites of one renderer, ready to join the blended draws.
#[derive(Debug, Clone)]
pub(crate) struct ParticleDraw {
    /// The view-space z of the instance's bounds centroid (the blended draws' sort key).
    pub(crate) depth: f32,
    pub(crate) pipeline: Pipeline,
    pub(crate) push: Vec<u8>,
    pub(crate) command: Command,
    /// An opaque mesh particle: drawn with the opaque draws (it writes depth), not among the
    /// blended (a blended mesh joins them; M21 21.75).
    pub(crate) opaque: bool,
    /// Its renderer's sort order among the instance's draws: at equal depth, higher draws later.
    pub(crate) order: i32,
}

/// A draw before the frame's rows buffer exists.
struct PendingDraw {
    row: u32,
    material: u32,
    pipeline: Pipeline,
    depth: f32,
    command: Command,
    opaque: bool,
    /// The instance's entity and the renderer's sort order among its emitters.
    order: (EntityId, i32),
}

/// One mesh renderer of an emitter.
struct MeshJob<'a> {
    mesh: &'a str,
    material: &'a str,
    lighting: concordia_sparx::format::Lighting,
    orient: concordia_sparx::format::Orient,
    pose: super::draw::MeshPose,
    blend: Blend,
    soft_fade: Option<f32>,
    /// The list it draws through and its stride (the sorted list when it sorts).
    list: (u32, u32),
}

/// The frame's effects and what defining them needs.
#[derive(Clone, Copy)]
pub(crate) struct EffectSet<'a> {
    pub(crate) shared: &'a Arc<dyn Device>,
    pub(crate) device: &'a dyn Device,
    pub(crate) compiler: &'a dyn ShaderCompiler,
    pub(crate) effects: &'a [EffectInstance],
    pub(crate) decoded: &'a BTreeMap<AssetRef, Effect>,
    pub(crate) modules: &'a BTreeMap<AssetRef, ProjectModule>,
}

/// This frame's camera prepass depth: the texture, its bindless index and size.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SceneDepth {
    pub(crate) texture: Texture,
    pub(crate) index: u32,
    pub(crate) size: (u32, u32),
}

/// What [`Particles::prepare`] needs from the frame.
pub(crate) struct ParticleInput<'a> {
    pub(crate) set: EffectSet<'a>,
    pub(crate) view_proj: Mat4,
    pub(crate) view: Mat4,
    pub(crate) eye: Vec3,
    /// Each material's first row in the frame's materials buffer.
    pub(crate) materials: &'a BTreeMap<AssetRef, u32>,
    /// The frame block's and the materials buffer's bindless indices.
    pub(crate) tables: (u32, u32),
    pub(crate) samples: SampleCount,
    /// An overdraw view: every particle adds one step, untested.
    pub(crate) counts: bool,
    /// The camera prepass's depth, when soft-faded sprites or the `scene_depth` interface asked
    /// for it (drawn before `sparx.simulate`, so the simulation reads this frame's).
    pub(crate) scene_depth: Option<SceneDepth>,
    /// The renderer's meshes (mesh particles).
    pub(crate) meshes: &'a BTreeMap<AssetRef, crate::gpu::GpuMesh>,
    /// Texture assets by reference (the `texture` interface).
    pub(crate) textures: &'a BTreeMap<String, Texture>,
    /// Photon's global distance field: its level rows and levels (the `scene_sdf` interface).
    pub(crate) sdf: Option<(Buffer, SdfClipmapInputs)>,
    /// The renderer's number for this frame, and how many frames are known finished (frames
    /// numbered below it): the telemetry ring's clock.
    pub(crate) frame: (u64, u64),
    /// Some light keeps a transmittance layer: casting sprites cast (M10 10.3b).
    pub(crate) shadows: bool,
    /// Particle materials with a graph: the fragment stage running it (M21 21.47).
    pub(crate) shaded: &'a BTreeMap<AssetRef, super::draw::ShadedFragment>,
}

/// The asset a renderer's material names, if it parses.
fn material_ref(material: &str) -> Option<AssetRef> {
    material.parse().ok()
}

/// The renderer's effects: the simulation (made on the first effect), definitions by effect and
/// emitter, queued particle steps and the draw pipelines.
pub(crate) struct Particles {
    sim: Option<SparxSim>,
    sort: Option<SortPipelines>,
    sprites: SpritePipelines,
    /// Ribbon pipelines (the sprites' with `sparx_ribbon_vs`) and passes, made on first use.
    ribbons: SpritePipelines,
    ribbon_passes: Option<RibbonPasses>,
    /// By effect, its content's hash (an edited effect is a new definition) and emitter.
    definitions: BTreeMap<(AssetRef, u64, String), Option<DefinitionId>>,
    steps: VecDeque<ParticleStep>,
    max_steps: usize,
    store: KernelStore,
    mode: SpriteDraws,
    /// Each effect entity's world matrix this tick and last (the `transform` interface).
    history: TransformHistory,
    /// Emitters left out for want of a resource, reported once.
    unbound: BTreeSet<(AssetRef, String)>,
    /// The definition each effect emitter runs now (its last good one).
    current: BTreeMap<(AssetRef, String), DefinitionId>,
    /// Replaced definitions' pool buffers, freed with the next frame.
    released: Vec<Buffer>,
    /// Replaced definitions' kernel pipelines, destroyed with the next frame.
    released_kernels: Vec<Pipeline>,
    /// The counters' readback ring.
    telemetry: super::telemetry::TelemetryRing,
    /// This frame's particle materials over the closure budget of 1: the fitted copy's reference
    /// and ADR-0068's report, by the material's reference.
    downgraded: BTreeMap<AssetRef, (AssetRef, ClosureReport)>,
    /// Materials whose downgrade was logged.
    warned: BTreeSet<AssetRef>,
    /// The particle shadow pipelines, made on first use (M10 10.3b).
    shadow_pipelines: Option<super::shadow::ShadowPipelines>,
}

impl std::fmt::Debug for Particles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Particles")
            .field("definitions", &self.definitions.len())
            .field("steps", &self.steps.len())
            .finish()
    }
}

impl Default for Particles {
    fn default() -> Self {
        Self {
            sim: None,
            sort: None,
            sprites: SpritePipelines::default(),
            ribbons: SpritePipelines::with_vertex("sparx_ribbon_vs"),
            ribbon_passes: None,
            definitions: BTreeMap::new(),
            steps: VecDeque::new(),
            max_steps: 4,
            store: KernelStore::new(std::env::temp_dir().join("concordia-sparx-kernels")),
            mode: SpriteDraws::Indirect,
            history: TransformHistory::default(),
            unbound: BTreeSet::new(),
            current: BTreeMap::new(),
            released: Vec::new(),
            released_kernels: Vec::new(),
            telemetry: super::telemetry::TelemetryRing::default(),
            downgraded: BTreeMap::new(),
            warned: BTreeSet::new(),
            shadow_pipelines: None,
        }
    }
}

impl Particles {
    /// Where generated kernels are written (the project DDC's `sparx-kernels`).
    pub(crate) fn set_store(&mut self, store: KernelStore) {
        self.store = store;
    }

    /// The particle shadow pipelines (compiled on first use).
    pub(crate) fn shadow_pipelines(
        &mut self,
        device: &dyn Device,
        compiler: &dyn ShaderCompiler,
    ) -> Result<super::shadow::ShadowPipelines, RenderError> {
        if let Some(p) = self.shadow_pipelines {
            return Ok(p);
        }
        let p = super::shadow::ShadowPipelines::create(device, compiler)?;
        self.shadow_pipelines = Some(p);
        Ok(p)
    }

    /// Publishes read-back counts to `sink` (`vfx.stats`).
    pub(crate) fn set_telemetry(&mut self, sink: Arc<super::telemetry::SparxTelemetry>) {
        self.telemetry.set_sink(sink);
    }

    /// The definition each effect emitter runs, by effect and emitter (tests).
    pub(crate) fn current_definitions(&self) -> &BTreeMap<(AssetRef, String), DefinitionId> {
        &self.current
    }

    /// The simulation (once an effect was seen).
    pub(crate) fn sim(&self) -> Option<&SparxSim> {
        self.sim.as_ref()
    }

    /// Every current definition's slices' counters, read back after the GPU is idle (tests: the
    /// telemetry's reference), by effect, emitter and slice.
    pub(crate) fn read_counters(
        &self,
        device: &dyn Device,
    ) -> Result<Vec<super::telemetry::SliceCounters>, RenderError> {
        let Some(sim) = &self.sim else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for ((effect, emitter), id) in &self.current {
            let Some(pool) = sim.definition(*id).and_then(|d| d.pool()) else {
                continue;
            };
            let words = download(
                device,
                pool.counters,
                u64::from(pool.slices) * u64::from(super::pool::COUNTER_WORDS) * 4,
            )?;
            for s in 0..pool.slices {
                let at = (s * super::pool::COUNTER_WORDS) as usize;
                let mut c = [0u32; 8];
                c.copy_from_slice(&words[at..at + 8]);
                out.push((effect.clone(), emitter.clone(), s, c));
            }
        }
        Ok(out)
    }

    /// Frees the telemetry ring (the GPU is idle).
    pub(crate) fn destroy(&mut self, device: &dyn Device) {
        self.telemetry.destroy(device);
    }

    /// How sprites are drawn.
    pub(crate) fn set_mode(&mut self, mode: SpriteDraws) {
        self.mode = mode;
    }

    /// How many steps are queued.
    pub(crate) fn queued_steps(&self) -> usize {
        self.steps.len()
    }

    /// Takes the queued steps (auto-exposure's priming frame draws without stepping).
    pub(crate) fn take_steps(&mut self) -> VecDeque<ParticleStep> {
        std::mem::take(&mut self.steps)
    }

    /// Puts back steps taken by [`Particles::take_steps`] ahead of any queued since.
    pub(crate) fn restore_steps(&mut self, mut steps: VecDeque<ParticleStep>) {
        steps.append(&mut self.steps);
        self.steps = steps;
    }

    /// Queues particle steps for the next frame with effects, keeping the newest `max`.
    pub(crate) fn queue_steps(&mut self, steps: &[ParticleStep], max: usize) {
        self.max_steps = max.max(1);
        self.steps.extend(steps.iter().copied());
        while self.steps.len() > self.max_steps {
            self.steps.pop_front();
        }
    }

    /// Whether some effect in `effects` draws soft-faded sprites (the frame then keeps the
    /// camera prepass's depth for them).
    pub(crate) fn wants_scene_depth(
        effects: &[EffectInstance],
        decoded: &BTreeMap<AssetRef, Effect>,
    ) -> bool {
        effects
            .iter()
            .filter_map(|i| decoded.get(&i.effect))
            .flat_map(|e| e.emitters.values())
            .flat_map(|e| &e.renderers)
            .any(|r| {
                matches!(
                    r,
                    RendererDesc::Sprite {
                        soft_fade: Some(_),
                        ..
                    } | RendererDesc::Mesh {
                        soft_fade: Some(_),
                        ..
                    }
                )
            })
    }

    /// Whether some effect in `effects` draws lit, non-additive sprites (the frame then fills the
    /// lighting volume for them, as for blended surfaces; M11 11.8.2).
    pub(crate) fn wants_volume_light(
        effects: &[EffectInstance],
        decoded: &BTreeMap<AssetRef, Effect>,
    ) -> bool {
        effects
            .iter()
            .filter_map(|i| decoded.get(&i.effect))
            .flat_map(|e| e.emitters.values())
            .flat_map(|e| &e.renderers)
            .any(|r| {
                matches!(
                    r,
                    RendererDesc::Sprite { lighting: concordia_sparx::format::Lighting::Lit, blend, .. }
                        | RendererDesc::Ribbon { lighting: concordia_sparx::format::Lighting::Lit, blend, .. }
                        if *blend != Blend::Additive
                )
            })
    }

    /// Fits every particle material in `materials` to a closure budget of 1 (ADR-0068's
    /// deterministic downgrade: mixes, then layers, merged by parameter blending): a material over
    /// it gets a fitted copy under its own reference, which the particles draw with, and a warning
    /// once (M11 11.8.3, open question 9).
    pub(crate) fn fit_materials(
        &mut self,
        materials: &mut BTreeMap<AssetRef, Material>,
        effects: &[EffectInstance],
        decoded: &BTreeMap<AssetRef, Effect>,
    ) -> Result<(), RenderError> {
        self.downgraded.clear();
        let budget = ClosureBudget::new(1).map_err(|e| RenderError::Sparx(e.to_string()))?;
        let used: BTreeSet<AssetRef> = effects
            .iter()
            .filter_map(|i| decoded.get(&i.effect))
            .flat_map(crate::assets::effect_materials)
            .collect();
        for reference in used {
            let Some(material) = materials.get(&reference) else {
                continue;
            };
            let (fitted, report) =
                concordia_material::fit_budget(material, budget).map_err(|e| {
                    RenderError::Asset {
                        reference: reference.to_string(),
                        message: e.to_string(),
                    }
                })?;
            if !report.downgraded() {
                continue;
            }
            if self.warned.insert(reference.clone()) {
                tracing::warn!(target: "concordia::vfx", material = %reference, closures = report.before, "particle material over the closure budget of 1: downgraded");
            }
            let copy = particle_copy(&reference);
            materials.insert(copy.clone(), fitted);
            self.downgraded.insert(reference, (copy, report));
        }
        Ok(())
    }

    /// This frame's downgraded particle materials and their reports.
    pub(crate) fn downgrades(&self) -> Vec<(AssetRef, ClosureReport)> {
        self.downgraded
            .iter()
            .map(|(r, (_, report))| (r.clone(), report.clone()))
            .collect()
    }

    /// The frame's particles, or `None` when no effect is in it.
    pub(crate) fn prepare(
        &mut self,
        input: &ParticleInput<'_>,
        up: &mut Uploads,
    ) -> Result<Option<ParticleFrame>, RenderError> {
        if input.set.effects.is_empty() {
            return Ok(None);
        }
        let (frame, finished) = input.frame;
        self.telemetry.publish(
            input.set.device,
            frame,
            crate::readback::finished_before(finished),
        )?;
        let emitters = self.define(&input.set)?;
        self.observe_transforms(input.set.effects);
        let bindable: Vec<&Emitted> = emitters
            .iter()
            .filter(|e| self.bindable(e, input))
            .collect();
        let owned: Vec<OwnedInstance> = bindable
            .into_iter()
            .filter_map(|e| OwnedInstance::new(e, input.set.decoded, &self.history))
            .collect();
        let instances: Vec<SimInstance> = owned.iter().map(OwnedInstance::sim).collect();
        let steps: Vec<ParticleStep> = self.steps.drain(..).collect();
        let Some(mut sim) = self.sim.take() else {
            return Ok(None);
        };
        let recorded = self.record(input, up, &mut sim, &owned, &instances, &steps);
        self.sim = Some(sim);
        let mut frame = recorded?;
        frame.stats = self.totals(&owned);
        Ok(Some(frame))
    }

    /// This frame's instances and emitters, with the alive and dropped totals last read back.
    fn totals(&self, owned: &[OwnedInstance]) -> crate::stats::VfxFrameStats {
        let latest = self.telemetry.latest();
        let sum = |f: fn(&concordia_sparx::engine::EmitterCounts) -> u32| {
            latest
                .as_ref()
                .map(|t| t.emitters.iter().map(|e| u64::from(f(e))).sum::<u64>())
        };
        crate::stats::VfxFrameStats {
            instances: owned
                .iter()
                .map(|o| o.entity)
                .collect::<BTreeSet<_>>()
                .len() as u64,
            emitters: owned.len() as u64,
            alive: sum(|e| e.alive),
            dropped: sum(|e| e.dropped),
            counts_frame: latest.map(|t| t.counts_frame),
            gpu_us: crate::stats::VfxGpuTime::default(),
        }
    }

    /// Records the simulation, the sorts and the draws of `owned`'s instances.
    fn record(
        &mut self,
        input: &ParticleInput<'_>,
        up: &mut Uploads,
        sim: &mut SparxSim,
        owned: &[OwnedInstance],
        instances: &[SimInstance<'_>],
        steps: &[ParticleStep],
    ) -> Result<ParticleFrame, RenderError> {
        let data = FrameData {
            depth: input.scene_depth.map(|d| SceneDepthInputs {
                width: d.size.0,
                height: d.size.1,
                view_proj: input.view_proj,
                camera: input.eye.to_array(),
                cpu: None,
            }),
            sdf: input.sdf.as_ref().map(|(_, levels)| levels.clone()),
            ..FrameData::default()
        };
        let resources = InterfaceResources {
            data: &data,
            scene_depth: input.scene_depth.map(|d| d.texture),
            sdf_levels: input.sdf.as_ref().map(|(buffer, _)| *buffer),
            textures: input.textures,
        };
        let frame = sim.frame(&FrameInput {
            steps,
            instances,
            view_proj: Some(input.view_proj),
            interfaces: Some(&resources),
        })?;
        let mut out = ParticleFrame {
            keep: frame.keep,
            ..ParticleFrame::default()
        };
        out.keep.append(&mut self.released);
        out.retired_pipelines.append(&mut self.released_kernels);
        let mut pools = Vec::new();
        for d in sim.definitions() {
            if let Some(pool) = d.pool() {
                pools.extend(pool.buffers());
            }
        }
        // The last frame's draws read the pools before this frame's passes write them.
        out.simulate
            .push(barrier(&pools, draw_access(), all_access()));
        out.simulate.extend(frame.commands.commands);
        let counted = counted_slices(sim, owned);
        let counters: Vec<Buffer> = counted.iter().map(|c| c.counters).collect();
        let copies = self
            .telemetry
            .record(input.set.device, input.frame.0, counted)?;
        if !copies.is_empty() {
            out.simulate
                .push(barrier(&counters, all_access(), all_access()));
            out.simulate.extend(copies);
        }
        let frustum = Frustum::new(input.view_proj);
        let counts = match self.mode {
            SpriteDraws::Direct => Some(read_drawn(input.set.device, sim)?),
            SpriteDraws::Indirect => None,
        };
        let mut rows: Vec<u32> = Vec::new();
        let mut draws = Vec::new();
        let mut casters = Vec::new();
        for definition in owned.iter().map(|o| o.definition).collect::<BTreeSet<_>>() {
            let Some(d) = sim.definition(definition) else {
                continue;
            };
            let (Some(pool), Some(alive)) = (d.pool(), d.alive_list()) else {
                continue;
            };
            let users: Vec<&OwnedInstance> = owned
                .iter()
                .filter(|o| o.definition == definition)
                .collect();
            // `Local` particles live in the emitter's space and move with it; `World` ones are
            // drawn where they are.
            let mut matrices = vec![0u8; pool.slices as usize * 64];
            for o in &users {
                if let Some(s) = d.slice_of(o.key) {
                    let at = s as usize * 64;
                    let placed = match o.emitter.sim_space {
                        SimSpace::Local => o.world,
                        SimSpace::World => Mat4::IDENTITY,
                    };
                    let bytes: Vec<u8> = placed
                        .to_cols_array()
                        .iter()
                        .flat_map(|f| f.to_le_bytes())
                        .collect();
                    matrices[at..at + 64].copy_from_slice(&bytes);
                }
            }
            let instances = up.buffer(input.set.device, &matrices, "sparx instance matrices")?;
            out.keep.push(instances);
            let index = |b: Buffer| input.set.device.buffer_index(b).map(|i| i.0);
            let emitter = &users[0].emitter;
            let layout = d.layout();
            let pool_words = (pool.pool_bytes / 4) as u32;
            let mut sorted: Option<(u32, u32)> = None;
            for renderer in &emitter.renderers {
                if let RendererDesc::Mesh {
                    mesh,
                    material,
                    lighting,
                    orient,
                    sort,
                    blend,
                    soft_fade,
                    rotation,
                    scale,
                    spin_axis,
                } = renderer
                {
                    let list = self.drawn_list(
                        input,
                        up,
                        &mut out,
                        (pool, alive, instances),
                        layout,
                        (*sort, *blend),
                        &mut sorted,
                    )?;
                    let job = MeshJob {
                        mesh,
                        material: material
                            .as_deref()
                            .unwrap_or(crate::assets::MESH_PARTICLE_MATERIAL),
                        lighting: *lighting,
                        orient: *orient,
                        pose: super::draw::MeshPose::new(*rotation, *scale, *spin_axis),
                        blend: *blend,
                        soft_fade: *soft_fade,
                        list,
                    };
                    let place = (pool, instances, layout);
                    let slices: Vec<(u32, &OwnedInstance)> = users
                        .iter()
                        .filter_map(|o| d.slice_of(o.key).map(|s| (s, *o)))
                        .collect();
                    self.mesh_draws(
                        input, up, &mut out, job, place, &slices, &mut rows, &mut draws,
                    )?;
                    continue;
                }
                if let RendererDesc::Ribbon { .. } = renderer {
                    let at = RibbonAt {
                        pool,
                        alive,
                        instances,
                        layout,
                        users: &users,
                        frustum: &frustum,
                        definition: d,
                    };
                    draws
                        .extend(self.record_ribbon(input, up, &mut out, &at, renderer, &mut rows)?);
                    continue;
                }
                let RendererDesc::Sprite {
                    material,
                    blend,
                    lighting,
                    facing,
                    sort,
                    size_attr,
                    color_attr,
                    flipbook,
                    soft_fade,
                    pivot,
                    sort_order,
                    param_attr,
                    ..
                } = renderer
                else {
                    continue;
                };
                let material_name = material.as_str();
                let Some(material) = material
                    .parse::<AssetRef>()
                    .ok()
                    .map(|m| self.downgraded.get(&m).map_or(m, |(copy, _)| copy.clone()))
                    .and_then(|m| input.materials.get(&m).copied())
                else {
                    tracing::warn!(target: "concordia::render", %material, "sprite material not loaded; not drawn");
                    continue;
                };
                let (list, list_stride) = self.drawn_list(
                    input,
                    up,
                    &mut out,
                    (pool, alive, instances),
                    layout,
                    (*sort, *blend),
                    &mut sorted,
                )?;
                let row = SpriteRow {
                    attributes: index(pool.attributes)?,
                    list,
                    list_stride,
                    instances: index(instances)?,
                    scene_depth: input.scene_depth.map(|d| d.index),
                    capacity: pool.capacity,
                    pool_words,
                    attrs: SpriteRow::attribute_words(layout, size_attr, color_attr),
                    params: SpriteRow::attribute_word(layout, param_attr),
                    style: SpriteStyle {
                        blend: *blend,
                        lighting: *lighting,
                        facing: *facing,
                        flipbook: *flipbook,
                        soft_fade: *soft_fade,
                        pivot: *pivot,
                    },
                    mesh: None,
                };
                let row_index = (rows.len() / super::draw::SPRITE_ROW_WORDS) as u32;
                rows.extend(row.words());
                let shaded = material_ref(material_name).and_then(|m| input.shaded.get(&m));
                let pipeline = self.sprites.get(
                    input.set.device,
                    input.set.compiler,
                    (*blend, input.counts),
                    input.samples,
                    shaded,
                )?;
                if input.shadows && super::shadow::casts(renderer) {
                    // Every instance casts, seen or not: its shadow may fall in view.
                    let counters = index(pool.counters)?;
                    for o in &users {
                        if let Some(slice) = d.slice_of(o.key) {
                            let b = emitter.bounds;
                            let bounds = (Vec3::from_array(b.min), Vec3::from_array(b.max));
                            casters.push(super::shadow::ParticleCaster {
                                rows: 0,
                                row: row_index,
                                material,
                                counters,
                                slice,
                                capacity: pool.capacity,
                                sphere: crate::vsm::world_sphere(bounds, &o.world),
                            });
                        }
                    }
                }
                for o in &users {
                    let Some(slice) = d.slice_of(o.key) else {
                        continue;
                    };
                    let b = emitter.bounds;
                    let (lo, hi) = (Vec3::from_array(b.min), Vec3::from_array(b.max));
                    if !frustum.sees(&o.world, lo, hi) {
                        continue;
                    }
                    let centre = o.world.transform_point3((lo + hi) / 2.0);
                    let command = match &counts {
                        Some(c) => super::draw::slice_draw_direct(
                            slice,
                            pool.capacity,
                            c.get(&(definition, slice)).copied().unwrap_or(0),
                        ),
                        None => super::draw::slice_draw(pool.draws, slice),
                    };
                    draws.push(PendingDraw {
                        row: row_index,
                        material,
                        pipeline,
                        depth: input.view.transform_point3(centre).z,
                        command,
                        opaque: false,
                        order: (o.entity, *sort_order),
                    });
                }
            }
            out.sort
                .push(barrier(&pool.buffers(), all_access(), draw_access()));
        }
        if draws.is_empty() && casters.is_empty() {
            return Ok(out);
        }
        let bytes: Vec<u8> = rows.iter().flat_map(|w| w.to_le_bytes()).collect();
        let rows_buffer = up.buffer(input.set.device, &bytes, "sparx sprite rows")?;
        out.keep.push(rows_buffer);
        let rows_index = input.set.device.buffer_index(rows_buffer)?.0;
        out.casters = casters
            .into_iter()
            .map(|c| super::shadow::ParticleCaster {
                rows: rows_index,
                ..c
            })
            .collect();
        for d in ordered(draws) {
            let push = SparxDrawPush {
                frame: input.tables.0,
                materials: input.tables.1,
                material: d.material,
                rows: rows_index,
                row: d.row,
            };
            out.draws.push(ParticleDraw {
                depth: d.depth,
                pipeline: d.pipeline,
                push: push.bytes(),
                command: d.command,
                opaque: d.opaque,
                order: d.order.1,
            });
        }
        Ok(out)
    }

    /// The data interfaces the frame's emitters use (defining any not yet seen), so the frame
    /// can draw what they read before `sparx.simulate`.
    pub(crate) fn interfaces(
        &mut self,
        set: &EffectSet<'_>,
    ) -> Result<BTreeSet<String>, RenderError> {
        let emitted = self.define(set)?;
        let Some(sim) = &self.sim else {
            return Ok(BTreeSet::new());
        };
        Ok(emitted
            .iter()
            .filter_map(|e| sim.definition(e.definition))
            .flat_map(|d| d.interfaces().iter().flatten().cloned())
            .collect())
    }

    /// Records every effect entity's world matrix on this frame's last particle tick.
    fn observe_transforms(&mut self, effects: &[EffectInstance]) {
        let Some(step) = self.steps.back().copied() else {
            return;
        };
        for i in effects {
            self.history.observe(i.entity, step.tick, step.dt, i.world);
        }
        let live: BTreeSet<_> = effects.iter().map(|i| i.entity).collect();
        self.history.retain(|e| live.contains(&e));
    }

    /// Whether the frame offers what `e`'s kernels bind (the SDF clipmap exists only under
    /// Photon); emitters it can't bind are left out and reported once.
    fn bindable(&mut self, e: &Emitted<'_>, input: &ParticleInput<'_>) -> bool {
        let Some(d) = self.sim.as_ref().and_then(|s| s.definition(e.definition)) else {
            return false;
        };
        let needs = |name: &str| d.interfaces().iter().flatten().any(|i| i == name);
        let missing = match () {
            _ if needs("scene_sdf") && input.sdf.is_none() => Some("the SDF clipmap (Photon off)"),
            _ if needs("scene_depth") && input.scene_depth.is_none() => Some("the scene depth"),
            _ => None,
        };
        let Some(missing) = missing else {
            return true;
        };
        if self
            .unbound
            .insert((e.instance.effect.clone(), e.emitter.clone()))
        {
            tracing::warn!(target: "concordia::vfx", effect = %e.instance.effect, emitter = %e.emitter, missing, "emitter not simulated: its data interface has nothing to bind");
        }
        false
    }

    /// Generates and compiles every effect emitter not yet seen (an edited effect is new
    /// content); returns the frame's emitters with the definition each runs: the new one when it
    /// built, else the emitter's last good one.
    fn define<'a>(&mut self, input: &EffectSet<'a>) -> Result<Vec<Emitted<'a>>, RenderError> {
        if self.sim.is_none() {
            self.sim = Some(SparxSim::new(input.shared.clone(), input.compiler)?);
            self.sort = Some(SortPipelines::new(input.device, input.compiler)?);
        }
        let mut out = Vec::new();
        for instance in input.effects {
            let Some(effect) = input.decoded.get(&instance.effect) else {
                continue;
            };
            let content = content_hash(effect, input.modules);
            for name in effect.emitters.keys() {
                let key = (instance.effect.clone(), content, name.clone());
                let slot = (instance.effect.clone(), name.clone());
                if !self.definitions.contains_key(&key) {
                    let defined = self.define_one(input, &instance.effect, effect, name);
                    let id = match defined {
                        Ok(id) => Some(id),
                        Err(e) => {
                            match self.current.contains_key(&slot) {
                                true => {
                                    tracing::warn!(target: "concordia::vfx", effect = %instance.effect, emitter = %name, error = %e, "edited emitter failed to build; the last good kernels keep running")
                                }
                                // In a packaged game nothing compiles: a script's constant
                                // descriptions were cooked, any other lacks its kernels (D3, D16).
                                false if matches!(instance.effect, AssetRef::Transient(_)) => {
                                    tracing::error!(target: "concordia::vfx", effect = %instance.effect, emitter = %name, error = %e, "emitter not simulated: a script built this effect at run time; a packaged game has shaders only for effects described by constants")
                                }
                                false => {
                                    tracing::error!(target: "concordia::vfx", effect = %instance.effect, emitter = %name, error = %e, "emitter not simulated")
                                }
                            }
                            None
                        }
                    };
                    self.definitions.insert(key.clone(), id);
                }
                let id = match self.definitions.get(&key).copied().flatten() {
                    Some(id) => {
                        self.switch_to(&slot, id);
                        Some(id)
                    }
                    None => self.current.get(&slot).copied(),
                };
                if let Some(id) = id {
                    out.push(Emitted {
                        instance,
                        emitter: name,
                        definition: id,
                    });
                }
            }
        }
        Ok(out)
    }

    /// Makes `id` the definition `slot` runs: the last one's pool moves to it when the layouts
    /// match (particles carry on), else it is released and the emitter restarts empty. The last
    /// one's kernels are destroyed with the next frame, and its content forgotten, so going back
    /// to that content defines it anew.
    fn switch_to(&mut self, slot: &(AssetRef, String), id: DefinitionId) {
        let Some(old) = self.current.insert(slot.clone(), id) else {
            return;
        };
        let Some(sim) = self.sim.as_mut() else {
            return;
        };
        if old == id {
            return;
        }
        let kept = sim.adopt(old, id);
        if !kept {
            self.released.extend(sim.retire(old));
        }
        self.released_kernels.extend(sim.release_kernels(old));
        self.definitions.retain(|_, d| *d != Some(old));
        tracing::info!(target: "concordia::vfx", effect = %slot.0, emitter = %slot.1, particles_kept = kept, "emitter kernels swapped");
    }

    fn define_one(
        &mut self,
        input: &EffectSet<'_>,
        reference: &AssetRef,
        effect: &Effect,
        emitter: &str,
    ) -> Result<DefinitionId, RenderError> {
        let inputs = kernel_inputs(effect, input.modules);
        let compiler = SparxKernelCompiler::new(CompilerRef(input.compiler));
        let Some(sim) = self.sim.as_mut() else {
            return Err(RenderError::Sparx("no simulation".into()));
        };
        sim.define(
            &reference.to_string(),
            effect,
            emitter,
            &inputs,
            &self.store,
            &compiler,
        )
    }

    /// Records one ribbon renderer of a pool (11.9): its sort and strip passes into the frame's
    /// sort commands, its row into `rows`, and one draw per visible instance.
    fn record_ribbon(
        &mut self,
        input: &ParticleInput<'_>,
        up: &mut Uploads,
        out: &mut ParticleFrame,
        at: &RibbonAt<'_>,
        renderer: &RendererDesc,
        rows: &mut Vec<u32>,
    ) -> Result<Vec<PendingDraw>, RenderError> {
        let RendererDesc::Ribbon {
            material,
            blend,
            lighting,
            sort_order,
            ..
        } = renderer
        else {
            return Ok(Vec::new());
        };
        let shaded = material_ref(material).and_then(|m| input.shaded.get(&m));
        let Some(material) = material
            .parse::<AssetRef>()
            .ok()
            .and_then(|m| input.materials.get(&m).copied())
        else {
            tracing::warn!(target: "concordia::render", %material, "ribbon material not loaded; not drawn");
            return Ok(Vec::new());
        };
        let passes = match self.ribbon_passes {
            Some(p) => p,
            None => {
                let p = RibbonPasses::new(input.set.device, input.set.compiler)?;
                self.ribbon_passes = Some(p);
                p
            }
        };
        let made = passes.record(
            input.set.device,
            up,
            &RibbonInput {
                pool: at.pool,
                alive: at.alive,
                instances: at.instances,
                layout: at.layout,
                renderer,
                eye: input.eye,
            },
            &mut out.sort,
            &mut out.keep,
        )?;
        let index = |b: Buffer| input.set.device.buffer_index(b).map(|i| i.0);
        let row = (rows.len() / super::draw::SPRITE_ROW_WORDS) as u32;
        rows.extend(ribbon_row(
            index(made.strips)?,
            made.padded,
            *blend,
            *lighting,
        ));
        let pipeline = self.ribbons.get(
            input.set.device,
            input.set.compiler,
            (*blend, input.counts),
            input.samples,
            shaded,
        )?;
        let mut draws = Vec::new();
        for o in at.users {
            let Some(slice) = at.definition.slice_of(o.key) else {
                continue;
            };
            let b = o.emitter.bounds;
            let (lo, hi) = (Vec3::from_array(b.min), Vec3::from_array(b.max));
            if !at.frustum.sees(&o.world, lo, hi) {
                continue;
            }
            let centre = o.world.transform_point3((lo + hi) / 2.0);
            draws.push(PendingDraw {
                row,
                material,
                pipeline,
                depth: input.view.transform_point3(centre).z,
                command: ribbon_draw(made.draws, slice),
                opaque: false,
                order: (o.entity, *sort_order),
            });
        }
        Ok(draws)
    }

    /// One mesh renderer's draws (M11 11.8.3): `sparx_mesh_args` turns the pool's finalized draw
    /// arguments into indexed ones, and each visible instance gets a `DrawIndexedIndirect` over
    /// the mesh's indices (one instance per particle).
    #[allow(clippy::too_many_arguments)]
    fn mesh_draws(
        &mut self,
        input: &ParticleInput<'_>,
        up: &mut Uploads,
        out: &mut ParticleFrame,
        job: MeshJob<'_>,
        (pool, instances, layout): (
            &super::pool::PoolBuffers,
            Buffer,
            &concordia_sparx::layout::AttributeLayout,
        ),
        slices: &[(u32, &OwnedInstance)],
        rows: &mut Vec<u32>,
        draws: &mut Vec<PendingDraw>,
    ) -> Result<(), RenderError> {
        let device = input.set.device;
        let Some(gpu) = job
            .mesh
            .parse::<AssetRef>()
            .ok()
            .and_then(|m| input.meshes.get(&m))
        else {
            tracing::warn!(target: "concordia::vfx", mesh = %job.mesh, "particle mesh not loaded; not drawn");
            return Ok(());
        };
        let Some(indices) = gpu.index_buffer() else {
            return Ok(());
        };
        let Some(material) = job
            .material
            .parse::<AssetRef>()
            .ok()
            .map(|m| self.downgraded.get(&m).map_or(m, |(copy, _)| copy.clone()))
            .and_then(|m| input.materials.get(&m).copied())
        else {
            tracing::warn!(target: "concordia::vfx", material = %job.material, "mesh particle material not loaded; not drawn");
            return Ok(());
        };
        let Some(pipelines) = self.sort else {
            return Err(RenderError::Sparx("no sort pipelines".into()));
        };
        let args = up.alloc(
            device,
            &BufferDesc {
                size: std::num::NonZeroU64::new(
                    u64::from(pool.slices) * concordia_rhi::DRAW_INDEXED_INDIRECT_BYTES,
                )
                .unwrap_or(std::num::NonZeroU64::MIN),
                usage: BufferUsage::STORAGE | BufferUsage::BINDLESS | BufferUsage::INDIRECT,
                memory: MemoryLocation::GpuOnly,
                label: "sparx mesh arguments".into(),
            },
        )?;
        out.keep.push(args);
        let index = |b: Buffer| device.buffer_index(b).map(|i| i.0);
        let push = super::sort::SparxMeshArgsPush {
            draws: index(pool.draws)?,
            out: index(args)?,
            slices: pool.slices,
            indices: gpu.count,
            capacity: pool.capacity,
        };
        out.sort.extend([
            barrier(&pool.buffers(), all_access(), all_access()),
            Command::SetPipeline(pipelines.mesh_args),
            Command::PushConstants(push.bytes()),
            Command::Dispatch {
                groups: super::sim::groups(pool.slices),
            },
            barrier(&[args], all_access(), draw_access()),
        ]);
        let row = SpriteRow {
            attributes: index(pool.attributes)?,
            list: job.list.0,
            list_stride: job.list.1,
            instances: index(instances)?,
            scene_depth: input.scene_depth.map(|d| d.index),
            capacity: pool.capacity,
            pool_words: (pool.pool_bytes / 4) as u32,
            attrs: SpriteRow::attribute_words(layout, "size", "color"),
            params: SpriteRow::attribute_word(layout, concordia_sparx::format::PARAM_ATTR),
            style: SpriteStyle {
                blend: job.blend,
                lighting: job.lighting,
                facing: concordia_sparx::format::Facing::Camera,
                flipbook: None,
                soft_fade: job.soft_fade,
                pivot: concordia_sparx::format::CENTRE,
            },
            mesh: Some(super::draw::MeshStreams {
                positions: gpu.positions,
                normals: gpu.normals,
                uvs: gpu.uvs,
                orient: job.orient,
                pose: job.pose,
            }),
        };
        let row_index = (rows.len() / super::draw::SPRITE_ROW_WORDS) as u32;
        rows.extend(row.words());
        let shaded = material_ref(job.material).and_then(|m| input.shaded.get(&m));
        let pipeline = self.sprites.mesh(
            device,
            input.set.compiler,
            (job.blend, input.counts, input.samples),
            shaded,
        )?;
        let frustum = Frustum::new(input.view_proj);
        for &(slice, o) in slices {
            let b = o.emitter.bounds;
            let (lo, hi) = (Vec3::from_array(b.min), Vec3::from_array(b.max));
            if !frustum.sees(&o.world, lo, hi) {
                continue;
            }
            draws.push(PendingDraw {
                row: row_index,
                material,
                pipeline,
                depth: input
                    .view
                    .transform_point3(o.world.transform_point3((lo + hi) / 2.0))
                    .z,
                command: super::draw::slice_mesh_draw(indices, args, slice),
                opaque: job.blend == Blend::AlphaClip && !input.counts,
                order: (o.entity, 0),
            });
        }
        Ok(())
    }

    /// The list a renderer draws through and its stride: premultiplied draws sorted by view
    /// depth read the pool's sorted list (sorted once per pool, kept in `sorted`), the rest the
    /// alive list.
    #[allow(clippy::too_many_arguments)]
    fn drawn_list(
        &self,
        input: &ParticleInput<'_>,
        up: &mut Uploads,
        out: &mut ParticleFrame,
        (pool, alive, instances): (&super::pool::PoolBuffers, Buffer, Buffer),
        layout: &concordia_sparx::layout::AttributeLayout,
        (sort, blend): (SortMode, Blend),
        sorted: &mut Option<(u32, u32)>,
    ) -> Result<(u32, u32), RenderError> {
        if (sort, blend) != (SortMode::ViewDepth, Blend::PremultipliedAlpha) {
            let alive = input.set.device.buffer_index(alive)?.0;
            return Ok((alive, pool.capacity));
        }
        if let Some(s) = sorted {
            return Ok(*s);
        }
        let s = self.sort_pool(input, up, out, (pool, alive, instances), layout)?;
        *sorted = Some(s);
        Ok(s)
    }

    /// Sorts every slice of `pool` back to front; returns the sorted list and its stride.
    fn sort_pool(
        &self,
        input: &ParticleInput<'_>,
        up: &mut Uploads,
        out: &mut ParticleFrame,
        (pool, alive, instances): (&super::pool::PoolBuffers, Buffer, Buffer),
        layout: &concordia_sparx::layout::AttributeLayout,
    ) -> Result<(u32, u32), RenderError> {
        let Some(pipelines) = self.sort else {
            return Err(RenderError::Sparx("no sort pipelines".into()));
        };
        let padded = super::sort::padded(pool.capacity);
        let entries = u64::from(pool.slices) * u64::from(padded);
        let scratch = |words: u64, label: &str| {
            up.alloc(
                input.set.device,
                &BufferDesc {
                    size: std::num::NonZeroU64::new(words * 4).unwrap_or(std::num::NonZeroU64::MIN),
                    usage: BufferUsage::STORAGE | BufferUsage::BINDLESS,
                    memory: MemoryLocation::GpuOnly,
                    label: label.into(),
                },
            )
        };
        let keys = scratch(entries * 2, "sparx sort keys")?;
        let values = scratch(entries, "sparx sort values")?;
        out.keep.extend([keys, values]);
        let index = |b: Buffer| input.set.device.buffer_index(b).map(|i| i.0);
        let word = |name: &str| layout.region(name).map_or(0, |r| (r.offset / 4) as u32);
        let forward = -Vec3::new(
            input.view.x_axis.z,
            input.view.y_axis.z,
            input.view.z_axis.z,
        );
        let push = SparxSortPush {
            attributes: index(pool.attributes)?,
            counters: index(pool.counters)?,
            alive: index(alive)?,
            instances: index(instances)?,
            keys: index(keys)?,
            values: index(values)?,
            capacity: pool.capacity,
            padded,
            pool_words: (pool.pool_bytes / 4) as u32,
            position: word("position"),
            id: word("id"),
            slices: pool.slices,
            ..SparxSortPush::default()
        }
        .with_view(input.eye, forward);
        let mut buffers = pool.buffers();
        buffers.extend([keys, values]);
        out.sort
            .extend(super::sort::commands(pipelines, push, &buffers));
        out.sort
            .push(barrier(&[keys, values], all_access(), draw_access()));
        Ok((index(values)?, padded))
    }
}

/// The pool a ribbon renderer draws from, and the instances using it.
struct RibbonAt<'a> {
    pool: &'a super::pool::PoolBuffers,
    alive: Buffer,
    instances: Buffer,
    layout: &'a concordia_sparx::layout::AttributeLayout,
    users: &'a [&'a OwnedInstance],
    frustum: &'a Frustum,
    definition: &'a super::sim::Definition,
}

/// One effect emitter in the frame with its definition.
struct Emitted<'a> {
    instance: &'a EffectInstance,
    emitter: &'a String,
    definition: DefinitionId,
}

/// A [`SimInstance`]'s owned inputs.
struct OwnedInstance {
    key: u64,
    entity: EntityId,
    effect: AssetRef,
    definition: DefinitionId,
    world: Mat4,
    params: BTreeMap<String, Value>,
    seed: u64,
    playing: bool,
    cull: concordia_sparx::engine::EffectCull,
    bursts: Vec<(u64, u32)>,
    emitter: concordia_sparx::Emitter,
    inputs: InstanceInputs,
    prewarm: bool,
    /// The same instance's source emitter's key (`SpawnRule::FromParticles`).
    source: Option<u64>,
}

impl OwnedInstance {
    fn new(
        e: &Emitted<'_>,
        decoded: &BTreeMap<AssetRef, Effect>,
        history: &TransformHistory,
    ) -> Option<Self> {
        let effect = decoded.get(&e.instance.effect)?;
        let (previous, tick_dt) = history
            .get(e.instance.entity)
            .map_or((e.instance.world, 0.0), |(_, previous, dt)| (previous, dt));
        let inputs = instance_inputs(effect, e.instance, previous, tick_dt);
        let params = inputs.params.clone();
        Some(Self {
            key: instance_key(e.instance, e.emitter),
            entity: e.instance.entity,
            effect: e.instance.effect.clone(),
            definition: e.definition,
            world: e.instance.world,
            params,
            seed: e.instance.emitter_seed(e.emitter),
            playing: e.instance.playing,
            cull: e.instance.cull,
            bursts: e
                .instance
                .runtime
                .bursts
                .iter()
                .filter(|b| &b.emitter == e.emitter)
                .map(|b| (b.step, b.count))
                .collect(),
            source: effect
                .emitters
                .get(e.emitter)?
                .source()
                .map(|s| instance_key(e.instance, s)),
            emitter: effect.emitters.get(e.emitter)?.clone(),
            inputs,
            prewarm: e.instance.prewarm,
        })
    }

    fn sim(&self) -> SimInstance<'_> {
        SimInstance {
            key: self.key,
            definition: self.definition,
            world: self.world,
            params: &self.params,
            seed: self.seed,
            playing: self.playing,
            cull: self.cull,
            bursts: &self.bursts,
            first_id: 0,
            inputs: Some(&self.inputs),
            prewarm: self.prewarm,
            source: self.source,
        }
    }
}

/// `draws` with the blended draws of an instance whose renderers set a sort order at one depth
/// (their mean), so they keep that order among themselves (Niagara's Sort Order Hint).
fn ordered(mut draws: Vec<PendingDraw>) -> Vec<PendingDraw> {
    let mut groups: BTreeMap<EntityId, (f32, u32, bool)> = BTreeMap::new();
    for d in draws.iter().filter(|d| !d.opaque) {
        let g = groups.entry(d.order.0).or_insert((0.0, 0, false));
        g.0 += d.depth;
        g.1 += 1;
        g.2 |= d.order.1 != 0;
    }
    for d in draws.iter_mut().filter(|d| !d.opaque) {
        if let Some(&(sum, n, true)) = groups.get(&d.order.0) {
            d.depth = sum / n as f32;
        }
    }
    draws
}

/// Every simulated instance slice, for the telemetry ring.
fn counted_slices(sim: &SparxSim, owned: &[OwnedInstance]) -> Vec<super::telemetry::CountedSlice> {
    owned
        .iter()
        .filter_map(|o| {
            let d = sim.definition(o.definition)?;
            let pool = d.pool()?;
            Some(super::telemetry::CountedSlice {
                entity: o.entity,
                effect: o.effect.clone(),
                emitter: d.emitter_name().to_owned(),
                capacity: pool.capacity,
                counters: pool.counters,
                slice: d.slice_of(o.key)?,
            })
        })
        .collect()
}

/// The reference a particle material's fitted copy lives under (`…/sparx-budget-1` below it).
fn particle_copy(reference: &AssetRef) -> AssetRef {
    match reference {
        AssetRef::Asset { id, sub } => AssetRef::Asset {
            id: *id,
            sub: Some(match sub {
                Some(s) => format!("{s}/sparx-budget-1"),
                None => "sparx-budget-1".to_owned(),
            }),
        },
        builtin => builtin.clone(),
    }
}

/// The built-ins plus every `asset:` module `effect`'s stacks name that `modules` holds: what its
/// kernels are assembled from (the renderer's and the cook's, M19 19.2).
pub(crate) fn kernel_inputs(
    effect: &Effect,
    modules: &BTreeMap<AssetRef, ProjectModule>,
) -> KernelInputs {
    let mut inputs = KernelInputs::builtins();
    for module in effect
        .emitters
        .values()
        .flat_map(|e| e.spawn_stack.iter().chain(&e.update_stack))
        .map(|m| &m.module)
        .filter(|m| m.starts_with("asset:"))
    {
        if let Some(code) = module
            .parse::<AssetRef>()
            .ok()
            .and_then(|r| modules.get(&r))
        {
            inputs = inputs.with_module(module.clone(), ModuleCode::project(code, module.clone()));
        }
    }
    inputs
}

/// A hash of an effect's content: its postcard encoding and that of every project module it
/// uses, so editing only a module's `.slang` is new content too (11.11b).
fn content_hash(effect: &Effect, modules: &BTreeMap<AssetRef, ProjectModule>) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    postcard::to_allocvec(effect)
        .unwrap_or_default()
        .hash(&mut h);
    for module in crate::assets::effect_modules(effect) {
        if let Some(code) = modules.get(&module) {
            module.to_string().hash(&mut h);
            postcard::to_allocvec(code).unwrap_or_default().hash(&mut h);
        }
    }
    h.finish()
}

/// An instance's key: its entity, emitter and generation (a restart is a new, empty instance).
fn instance_key(instance: &EffectInstance, emitter: &str) -> u64 {
    let mut h = std::hash::DefaultHasher::new();
    instance.entity.hash(&mut h);
    emitter.hash(&mut h);
    instance.runtime.generation.hash(&mut h);
    h.finish()
}

/// A shader compiler borrowed for the kernel adapter.
struct CompilerRef<'a>(&'a dyn ShaderCompiler);

impl concordia_shaders::ShaderCompiler for CompilerRef<'_> {
    fn compile(
        &self,
        request: &concordia_shaders::CompileRequest,
    ) -> Result<concordia_shaders::ShaderModule, concordia_shaders::ShaderError> {
        self.0.compile(request)
    }

    fn version(&self) -> &str {
        self.0.version()
    }
}

/// Each slice's drawn count from the last frame's finalized draw arguments, read back (the
/// vertex-pulling check only: a host wait the runtime never makes).
fn read_drawn(
    device: &dyn Device,
    sim: &SparxSim,
) -> Result<BTreeMap<(DefinitionId, u32), u32>, RenderError> {
    let mut out = BTreeMap::new();
    for (i, d) in sim.definitions().iter().enumerate() {
        let Some(pool) = d.pool() else {
            continue;
        };
        let words = download(device, pool.draws, u64::from(pool.slices) * 16)?;
        for s in 0..pool.slices {
            out.insert((DefinitionId(i), s), words[(s * 4 + 1) as usize]);
        }
    }
    Ok(out)
}

/// The first `bytes` of `buffer` as words, after the GPU is idle.
fn download(device: &dyn Device, buffer: Buffer, bytes: u64) -> Result<Vec<u32>, RenderError> {
    let readback = device.create_buffer(&BufferDesc {
        size: std::num::NonZeroU64::new(bytes).unwrap_or(std::num::NonZeroU64::MIN),
        usage: BufferUsage::COPY_DST,
        memory: MemoryLocation::Readback,
        label: "sparx draw counts".into(),
    })?;
    let mut list = concordia_rhi::CommandList::new("sparx draw counts");
    list.push(Command::CopyBuffer {
        src: buffer,
        src_offset: 0,
        dst: readback,
        dst_offset: 0,
        size: bytes,
    });
    device.submit(concordia_rhi::Submit {
        queue: concordia_rhi::QueueKind::Graphics,
        commands: &list,
        wait: &[],
        signal: &[],
    })?;
    device.wait_idle()?;
    let raw = device.read_buffer(readback, 0, bytes)?;
    device.destroy_buffer(readback);
    Ok(raw
        .as_chunks::<4>()
        .0
        .iter()
        .map(|w| u32::from_le_bytes(*w))
        .collect())
}

/// `sparx.simulate` (reading `depth`, the camera prepass's, when the `scene_depth` interface or
/// soft sprites need it) and `sparx.sort` (ending with the barrier the draws need).
pub(crate) fn add_passes(
    graph: &mut crate::graph::RenderGraph,
    (simulate, sort): (Vec<Command>, Vec<Command>),
    depth: Option<crate::graph::GraphTexture>,
) {
    for (name, commands, reads) in [
        (super::SIMULATE_PASS, simulate, depth),
        (SORT_PASS, sort, None),
    ] {
        graph.add_pass_recorded(
            name,
            |p| {
                if let Some(t) = reads {
                    p.uses(t, crate::graph::Use::SampledRead);
                }
                p.side_effect();
            },
            Some(Box::new(move |ctx| {
                ctx.commands.commands.extend(commands.iter().cloned());
                Ok(())
            })),
        );
    }
}
