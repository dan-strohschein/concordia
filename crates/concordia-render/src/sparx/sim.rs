//! `sparx.simulate`: spawn, update and compaction on the GPU (M11 11.6, ADR-0241 item 2).
//!
//! [`SparxSim`] keeps one [`Definition`] per emitter definition: its compiled Spawn and Update
//! kernels, its pool ([`PoolBuffers`]) and the instances using it. [`SparxSim::frame`] records a
//! frame's particle steps for every instance of every definition: per step and definition,
//! (1) `sparx_setup` (one thread per slice: the request clamped to free slots, the rest counted
//! as `dropped`), the spawn and listed counts' prefix sums, `sparx_args`; (2) the Spawn kernel,
//! indirect over the new particles; (3) the Update kernel, indirect over the listed particles;
//! (4) the flags' prefix sum and `sparx_compact` (survivors to the other alive list, kills onto
//! the dead stack); (5) `sparx_finalize` (counters and draw arguments). Every prefix sum is the
//! shared `scan` (V4). Instances of one definition share each dispatch. Nothing waits on the
//! host: the frame is a command list and the buffers it needs kept alive.
//!
//! The rules the passes follow are the CPU reference's (`concordia_sparx::reference::simulate`),
//! and spawn requests come from the shared `concordia_sparx::sim::spawn_count`.
//!
//! Data interfaces (11.10b): when a definition's kernels name interfaces, each frame uploads one
//! interface buffer per kernel ([`super::bind::InterfaceBinder`]) from every instance's
//! [`InstanceInputs`] and the frame's [`InterfaceResources`], and the Spawn and Update dispatches
//! pass theirs as `SparxSimPush::interfaces`. `PerDistance` rules spawn over each instance's
//! odometer: the distance between its transform last tick and this tick, spread over the frame's
//! steps by their `dt`.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use concordia_core::math::{Mat4, Vec3};
use concordia_rhi::{Buffer, Command, CommandList, Device, Pipeline};
use concordia_shaders::{ShaderCompiler, ShaderModule};
use concordia_sparx::Effect;
use concordia_sparx::codegen::{
    EmitterSource, KernelCompiler, KernelInputs, KernelStore, assemble, compile_kernels,
    layout_for, param_stride, param_words,
};
use concordia_sparx::engine::{EffectCull, ParticleStep};
use concordia_sparx::format::{Emitter, SourceEvent, Value, warmup_steps};
use concordia_sparx::interface::{FrameInputs, InstanceInputs, InterfaceBinding, TransformMirror};
use concordia_sparx::layout::{AttributeLayout, Builtin};
use concordia_sparx::module::Stage;
use concordia_sparx::sim::{SpawnInputs, SpawnPlacement, StepWindow, spawn_count, spawn_placement};

use super::bind::{InterfaceBinder, InterfaceResources};
use super::pool::{PoolBuffers, SliceAllocator, all_access, barrier};
use crate::RenderError;
use crate::cull::Frustum;
use crate::gpu::Uploads;
use crate::scan::ScanPipelines;

/// The render graph pass that runs Sparx's simulation (before the forward pass).
pub const SIMULATE_PASS: &str = "sparx.simulate";
/// Words per slice and step of the uploaded records (`SPARX_RECORD_WORDS`).
pub const RECORD_WORDS: u32 = 21;
const ACTIVE: u32 = 1;
const PAUSED: u32 = 2;
const VISIBLE: u32 = 4;
/// A collision source's record flag: compaction lists its contacts (`SPARX_COLLISIONS`).
const COLLISIONS: u32 = 8;
/// Byte offset of the update (and compact) dispatch in the dispatch buffer.
const UPDATE_DISPATCH: u64 = 12;

/// Push constants of every per-step pass and the generated kernels (`sparx_sim.slang`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SparxSimPush {
    /// The pool's attribute regions.
    pub attributes: u32,
    /// Instances' parameter blocks.
    pub params: u32,
    /// The step records.
    pub records: u32,
    /// Counters.
    pub counters: u32,
    /// Dead stacks.
    pub dead: u32,
    /// This step's alive lists.
    pub alive: u32,
    /// The other alive lists.
    pub next: u32,
    /// Survival flags.
    pub flags: u32,
    /// The flags' exclusive sums.
    pub prefix: u32,
    /// Spawn counts per slice.
    pub spawn_counts: u32,
    /// Their exclusive sums.
    pub spawn_prefix: u32,
    /// Listed counts per slice.
    pub work_counts: u32,
    /// Their exclusive sums.
    pub work_prefix: u32,
    /// Indirect dispatch arguments.
    pub dispatch: u32,
    /// Draw arguments.
    pub draws: u32,
    /// Data interface bindings (11.10's seam; 0 until then).
    pub interfaces: u32,
    /// Slices in the pool.
    pub slices: u32,
    /// Slots per slice.
    pub capacity: u32,
    /// This step's first record.
    pub record_base: u32,
    /// Words of one parameter block.
    pub param_words: u32,
    /// Collision flags per listed particle (M21 21.56).
    pub collide_flags: u32,
    /// Their exclusive sums.
    pub collide_prefix: u32,
    /// The collision lists.
    pub collided: u32,
}

concordia_shaders::shader_struct!(SparxSimPush {
    attributes,
    params,
    records,
    counters,
    dead,
    alive,
    next,
    flags,
    prefix,
    spawn_counts,
    spawn_prefix,
    work_counts,
    work_prefix,
    dispatch,
    draws,
    interfaces,
    slices,
    capacity,
    record_base,
    param_words,
    collide_flags,
    collide_prefix,
    collided
});

/// Push constants of `sparx_init` (`sparx_passes.slang`).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SparxInitPush {
    /// Attribute regions.
    pub attributes: u32,
    /// Counters.
    pub counters: u32,
    /// Dead stacks.
    pub dead: u32,
    /// Alive lists A.
    pub alive: u32,
    /// Alive lists B.
    pub next: u32,
    /// Flags.
    pub flags: u32,
    /// Slots per slice.
    pub capacity: u32,
    /// Words of one slice's attributes.
    pub pool_words: u32,
    /// The first slice to empty.
    pub first: u32,
    /// Slices to empty.
    pub count: u32,
    /// The spawn counter they start at.
    pub first_id: u32,
    /// Collision flags (M21 21.56).
    pub collide_flags: u32,
}

concordia_shaders::shader_struct!(SparxInitPush {
    attributes,
    counters,
    dead,
    alive,
    next,
    flags,
    capacity,
    pool_words,
    first,
    count,
    first_id,
    collide_flags
});

fn words(push: &[u32]) -> Vec<u8> {
    push.iter().flat_map(|w| w.to_le_bytes()).collect()
}

impl SparxSimPush {
    /// The push constant bytes.
    pub fn bytes(&self) -> Vec<u8> {
        words(&[
            self.attributes,
            self.params,
            self.records,
            self.counters,
            self.dead,
            self.alive,
            self.next,
            self.flags,
            self.prefix,
            self.spawn_counts,
            self.spawn_prefix,
            self.work_counts,
            self.work_prefix,
            self.dispatch,
            self.draws,
            self.interfaces,
            self.slices,
            self.capacity,
            self.record_base,
            self.param_words,
            self.collide_flags,
            self.collide_prefix,
            self.collided,
        ])
    }
}

impl SparxInitPush {
    /// The push constant bytes.
    pub fn bytes(&self) -> Vec<u8> {
        words(&[
            self.attributes,
            self.counters,
            self.dead,
            self.alive,
            self.next,
            self.flags,
            self.capacity,
            self.pool_words,
            self.first,
            self.count,
            self.first_id,
            self.collide_flags,
        ])
    }
}

/// The fixed passes' pipelines (`sparx_passes.slang`) and the shared scan's.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SparxPasses {
    init: Pipeline,
    setup: Pipeline,
    args: Pipeline,
    compact: Pipeline,
    finalize: Pipeline,
    scan: ScanPipelines,
}

impl SparxPasses {
    fn new(device: &dyn Device, compiler: &dyn ShaderCompiler) -> Result<Self, RenderError> {
        let pass = |entry| {
            crate::pipelines::compute_pipeline(device, compiler, "sparx_passes.slang", entry)
        };
        let scan =
            |entry| crate::pipelines::compute_pipeline(device, compiler, "scan.slang", entry);
        Ok(Self {
            init: pass("sparx_init")?,
            setup: pass("sparx_setup")?,
            args: pass("sparx_args")?,
            compact: pass("sparx_compact")?,
            finalize: pass("sparx_finalize")?,
            scan: ScanPipelines {
                groups: scan("scan_groups")?,
                add: scan("scan_add")?,
            },
        })
    }
}

/// A definition's index in its [`SparxSim`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DefinitionId(pub usize);

/// One instance's simulation state on the CPU: the emitter time it has simulated and the metres
/// it has travelled (`PerDistance`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct InstanceClock {
    time: f64,
    travelled: f64,
    /// Its warmup runs with its first steps (a new instance whose effect warms and asks to).
    warm: bool,
}

/// One emitter definition: its kernels, layout, pool and instances.
#[derive(Debug)]
pub struct Definition {
    effect: Effect,
    /// The effect's path or reference (`define`'s `effect_path`).
    effect_path: String,
    emitter_name: String,
    emitter: Emitter,
    /// The data interfaces of the Spawn and Update kernels, in slot order.
    interfaces: [Vec<String>; 2],
    layout: AttributeLayout,
    spawn: Pipeline,
    update: Pipeline,
    /// Its kernels were handed back ([`SparxSim::release_kernels`]): it never records again.
    released: bool,
    param_words: u32,
    allocator: SliceAllocator,
    pool: Option<PoolBuffers>,
    /// Which of the two alive lists is current.
    parity: usize,
    clocks: BTreeMap<u64, InstanceClock>,
    /// Another emitter spawns at its collisions: compaction lists its contacts (M21 21.56).
    collisions: bool,
}

impl Definition {
    /// The attribute layout.
    pub fn layout(&self) -> &AttributeLayout {
        &self.layout
    }

    /// The effect's path or reference, as `define` was given it.
    pub fn effect_path(&self) -> &str {
        &self.effect_path
    }

    /// The emitter's name.
    pub fn emitter_name(&self) -> &str {
        &self.emitter_name
    }

    /// Each live instance's slice, by instance key.
    pub fn slices(&self) -> &BTreeMap<u64, u32> {
        self.allocator.owners()
    }

    /// The pool's buffers, once an instance exists.
    pub fn pool(&self) -> Option<&PoolBuffers> {
        self.pool.as_ref()
    }

    /// The data interfaces of its Spawn and Update kernels, in slot order.
    pub fn interfaces(&self) -> &[Vec<String>; 2] {
        &self.interfaces
    }

    /// The current alive lists.
    pub fn alive_list(&self) -> Option<Buffer> {
        self.pool.as_ref().map(|p| p.alive[self.parity])
    }

    /// The slice instance `key` owns.
    pub fn slice_of(&self, key: u64) -> Option<u32> {
        self.allocator.slice_of(key)
    }
}

/// One effect instance's emitter for a frame.
#[derive(Debug, Clone, PartialEq)]
pub struct SimInstance<'a> {
    /// Identifies the instance across frames (a new key is a new, empty instance).
    pub key: u64,
    /// Its definition.
    pub definition: DefinitionId,
    /// Its world matrix (culling).
    pub world: Mat4,
    /// Its parameter values (`concordia_sparx::sim::instance_params`).
    pub params: &'a BTreeMap<String, Value>,
    /// The emitter's instance seed.
    pub seed: u64,
    /// Whether its rules spawn.
    pub playing: bool,
    /// What it does off screen.
    pub cull: EffectCull,
    /// Burst particles by the particle step they spawn on.
    pub bursts: &'a [(u64, u32)],
    /// The spawn counter a new instance starts at (0 normally).
    pub first_id: u32,
    /// Its data interface inputs this frame (`engine::instance_inputs`; none: its world matrix
    /// both ticks, no entities, `params`).
    pub inputs: Option<&'a InstanceInputs>,
    /// Runs its effect's warmup with its first steps (`VfxEffect::prewarm`).
    pub prewarm: bool,
    /// The key of the instance whose particles it spawns at (`SpawnRule::FromParticles`: the
    /// same effect instance's source emitter; none: no source).
    pub source: Option<u64>,
}

/// The words locating a source instance's particles: its counters, alive list, attributes,
/// slice, capacity, `position` and `Id` addresses, then its dead stack (M21 21.52) and its
/// collision list (M21 21.56).
type SourceWords = [u32; 9];

/// What a frame simulates.
#[derive(Debug, Clone, Default)]
pub struct FrameInput<'a> {
    /// The particle steps, oldest first (`VfxPlay::take_frame`).
    pub steps: &'a [ParticleStep],
    /// Every live instance; one missing from the list is removed.
    pub instances: &'a [SimInstance<'a>],
    /// The view, for culling (`None`: everything visible).
    pub view_proj: Option<Mat4>,
    /// The frame's data interface inputs (`None`: interfaces needing depth, the clipmap or
    /// textures fail to bind).
    pub interfaces: Option<&'a InterfaceResources<'a>>,
}

/// A recorded frame: commands for `sparx.simulate` and buffers to release once it has run.
#[derive(Debug, Default)]
pub struct SimFrame {
    /// Uploads, then every pass of every step.
    pub commands: CommandList,
    /// Per-frame buffers (uploads, staging, replaced pools) to destroy after the GPU is done.
    pub keep: Vec<Buffer>,
    /// Instances culled from the view this frame.
    pub hidden: usize,
}

/// The GPU particle simulation: definitions, their pools and the passes.
pub struct SparxSim {
    device: Arc<dyn Device>,
    passes: SparxPasses,
    definitions: Vec<Definition>,
    binder: InterfaceBinder,
}

impl std::fmt::Debug for SparxSim {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SparxSim")
            .field("definitions", &self.definitions.len())
            .finish()
    }
}

impl SparxSim {
    /// The passes on `device`, compiled through `compiler`.
    pub fn new(
        device: Arc<dyn Device>,
        compiler: &dyn ShaderCompiler,
    ) -> Result<Self, RenderError> {
        let passes = SparxPasses::new(device.as_ref(), compiler)?;
        Ok(Self {
            device,
            passes,
            definitions: Vec::new(),
            binder: InterfaceBinder::default(),
        })
    }

    /// Binds data interfaces through `binder` (the built-ins by default; a test or project
    /// adding interfaces gives its registry).
    pub fn set_interfaces(&mut self, binder: InterfaceBinder) {
        self.binder.destroy(self.device.as_ref());
        self.binder = binder;
    }

    /// Generates and compiles emitter `emitter` of `effect` (at `effect_path`) as a definition.
    pub fn define(
        &mut self,
        effect_path: &str,
        effect: &Effect,
        emitter: &str,
        inputs: &KernelInputs,
        store: &KernelStore,
        compiler: &dyn KernelCompiler<Module = ShaderModule>,
    ) -> Result<DefinitionId, RenderError> {
        let fail = |d: Vec<concordia_sparx::VfxDiagnostic>| {
            let text: Vec<String> = d
                .iter()
                .map(|d| format!("{}: {}", d.path, d.message))
                .collect();
            RenderError::Sparx(text.join("; "))
        };
        let source = EmitterSource {
            effect_path,
            effect,
            emitter,
        };
        let layout = layout_for(&source, inputs).map_err(fail)?;
        let kernels = assemble(&source, &layout, inputs).map_err(fail)?;
        let target =
            super::kernel_target(concordia_shaders::Target::from(self.device.caps().backend));
        let compiled = compile_kernels(&kernels, target, store, compiler).map_err(fail)?;
        let pipeline = |m: &ShaderModule, label: &str| {
            self.device
                .create_compute_pipeline(&concordia_rhi::ComputePipelineDesc {
                    shader: m.source(),
                    threads_per_group: m.reflection.threads_per_group.unwrap_or([64, 1, 1]),
                    label: format!("sparx {label} {effect_path}#{emitter}"),
                })
        };
        let spawn = pipeline(&compiled.spawn, "spawn")?;
        let update = pipeline(&compiled.update, "update").inspect_err(|_| {
            self.device.destroy_pipeline(spawn);
        })?;
        let definition = Definition {
            effect_path: effect_path.to_owned(),
            emitter_name: emitter.to_owned(),
            interfaces: [
                kernels.spawn.interfaces.clone(),
                kernels.update.interfaces.clone(),
            ],
            emitter: effect.emitters[emitter].clone(),
            effect: effect.clone(),
            spawn,
            update,
            released: false,
            param_words: param_stride(effect),
            layout,
            allocator: SliceAllocator::new(),
            pool: None,
            parity: 0,
            clocks: BTreeMap::new(),
            collisions: effect.collision_source(emitter),
        };
        self.definitions.push(definition);
        Ok(DefinitionId(self.definitions.len() - 1))
    }

    /// Retires definition `id` (an effect's edit replaced it): its instances and slices go, and
    /// its pool's buffers are returned to be freed once the GPU is done with them. It records
    /// nothing from now on.
    pub fn retire(&mut self, id: DefinitionId) -> Vec<Buffer> {
        let Some(d) = self.definitions.get_mut(id.0) else {
            return Vec::new();
        };
        d.allocator = SliceAllocator::new();
        d.clocks.clear();
        d.pool.take().map(|p| p.buffers()).unwrap_or_default()
    }

    /// Hands back definition `id`'s kernel pipelines, to be destroyed once the GPU is done with
    /// them (an edit replaced it, after [`SparxSim::adopt`] or [`SparxSim::retire`]). The
    /// definition never records again; empty when it already gave them back.
    pub fn release_kernels(&mut self, id: DefinitionId) -> Vec<Pipeline> {
        let Some(d) = self.definitions.get_mut(id.0) else {
            return Vec::new();
        };
        if d.released {
            return Vec::new();
        }
        d.released = true;
        d.allocator = SliceAllocator::new();
        d.clocks.clear();
        vec![d.spawn, d.update]
    }

    /// Moves `from`'s pool, slices and instance clocks into `into` when their layouts are the
    /// same (an edit that kept the attributes: particles carry on under `into`'s kernels), and
    /// retires `from`. False, changing nothing, when the layouts differ.
    pub fn adopt(&mut self, from: DefinitionId, into: DefinitionId) -> bool {
        let same = match (self.definitions.get(from.0), self.definitions.get(into.0)) {
            (Some(a), Some(b)) => {
                from != into && !b.released && a.layout == b.layout && b.pool.is_none()
            }
            _ => false,
        };
        if !same {
            return false;
        }
        let old = &mut self.definitions[from.0];
        let moved = (
            std::mem::replace(&mut old.allocator, SliceAllocator::new()),
            old.pool.take(),
            old.parity,
            std::mem::take(&mut old.clocks),
        );
        let new = &mut self.definitions[into.0];
        (new.allocator, new.pool, new.parity, new.clocks) = moved;
        true
    }

    /// Every definition, by [`DefinitionId`] order.
    pub fn definitions(&self) -> &[Definition] {
        &self.definitions
    }

    /// Definition `id`.
    pub fn definition(&self, id: DefinitionId) -> Option<&Definition> {
        self.definitions.get(id.0)
    }

    /// Records one frame: every step for every definition with instances. Instances absent
    /// from `input` are removed and their slices freed.
    pub fn frame(&mut self, input: &FrameInput) -> Result<SimFrame, RenderError> {
        let mut up = Uploads::new();
        let mut keep = Vec::new();
        let mut passes = Vec::new();
        let mut hidden = 0;
        let frustum = input.view_proj.map(Frustum::new);
        // Sources first: a definition spawning at another's particles reads them after their
        // frame (`SpawnRule::FromParticles`).
        let mut sources = BTreeMap::new();
        for sourced in [false, true] {
            if sourced {
                sources = self.source_words()?;
            }
            for (index, definition) in self.definitions.iter_mut().enumerate() {
                if definition.released || definition.emitter.source().is_some() != sourced {
                    continue;
                }
                let instances: Vec<&SimInstance> = input
                    .instances
                    .iter()
                    .filter(|i| i.definition.0 == index)
                    .collect();
                let mut recorder = Recorder {
                    device: self.device.as_ref(),
                    passes: &self.passes,
                    up: &mut up,
                    keep: &mut keep,
                    out: &mut passes,
                    binder: &mut self.binder,
                    resources: input.interfaces,
                    sources: &sources,
                };
                hidden +=
                    recorder.definition(definition, &instances, input.steps, frustum.as_ref())?;
            }
        }
        let (mut commands, staging) = up.into_commands();
        keep.extend(staging);
        commands.commands.extend(passes);
        Ok(SimFrame {
            commands,
            keep,
            hidden,
        })
    }

    /// Where every live instance's particles are, by instance key, for the definitions spawning
    /// at them.
    fn source_words(&self) -> Result<BTreeMap<u64, SourceWords>, RenderError> {
        let mut out = BTreeMap::new();
        let index = |b: Buffer| self.device.buffer_index(b).map(|i| i.0);
        for d in self.definitions.iter().filter(|d| !d.released) {
            let Some(pool) = &d.pool else {
                continue;
            };
            let region = |name: &str| d.layout.region(name).map_or(0, |r| r.offset);
            let (position, id) = (region(Builtin::Position.name()), region(Builtin::Id.name()));
            for (&key, &slice) in d.allocator.owners() {
                let start = u64::from(slice) * pool.pool_bytes;
                out.insert(
                    key,
                    [
                        index(pool.counters)?,
                        index(pool.alive[d.parity])?,
                        index(pool.attributes)?,
                        slice,
                        pool.capacity,
                        (start + position) as u32,
                        (start + id) as u32,
                        index(pool.dead)?,
                        index(pool.collided)?,
                    ],
                );
            }
        }
        Ok(out)
    }

    /// Destroys every pool (after the GPU has finished with them).
    pub fn destroy(mut self) {
        self.binder.destroy(self.device.as_ref());
        for d in &mut self.definitions {
            if let Some(pool) = d.pool.take() {
                pool.destroy(self.device.as_ref());
            }
        }
    }
}

/// Records one frame's commands for one definition.
struct Recorder<'a> {
    device: &'a dyn Device,
    passes: &'a SparxPasses,
    up: &'a mut Uploads,
    keep: &'a mut Vec<Buffer>,
    out: &'a mut Vec<Command>,
    binder: &'a mut InterfaceBinder,
    resources: Option<&'a InterfaceResources<'a>>,
    /// Source instances' particles, by key ([`SparxSim::source_words`]).
    sources: &'a BTreeMap<u64, SourceWords>,
}

impl Recorder<'_> {
    /// Slices, instances, then each step's passes; returns the instances culled.
    fn definition(
        &mut self,
        d: &mut Definition,
        instances: &[&SimInstance],
        steps: &[ParticleStep],
        frustum: Option<&Frustum>,
    ) -> Result<usize, RenderError> {
        let live: BTreeSet<u64> = instances.iter().map(|i| i.key).collect();
        let gone: Vec<u64> = d
            .allocator
            .owners()
            .keys()
            .filter(|k| !live.contains(k))
            .copied()
            .collect();
        for key in gone {
            d.allocator.release(key);
            d.clocks.remove(&key);
        }
        if instances.is_empty() {
            return Ok(0);
        }
        let mut fresh = Vec::new();
        for instance in instances {
            let got = d.allocator.acquire(instance.key);
            if let Some(slices) = got.grew_to {
                self.grow(d, slices)?;
            }
            if got.new {
                fresh.push((got.slice, instance.first_id));
                let clock = InstanceClock {
                    warm: instance.prewarm,
                    ..InstanceClock::default()
                };
                d.clocks.insert(instance.key, clock);
            }
        }
        for (slice, first_id) in fresh {
            self.init(d, slice, first_id)?;
        }
        let visible: Vec<bool> = instances
            .iter()
            .map(|i| {
                frustum.is_none_or(|f| {
                    let b = d.emitter.bounds;
                    f.sees(&i.world, Vec3::from_array(b.min), Vec3::from_array(b.max))
                })
            })
            .collect();
        if steps.is_empty() {
            return Ok(visible.iter().filter(|v| !**v).count());
        }
        let slices = d.allocator.slices();
        let warmup = warmup_steps(d.effect.warmup);
        let scale = d.emitter.time_scale();
        let each = d.emitter.per_source();
        let warming: Vec<bool> = instances
            .iter()
            .map(|i| warmup.is_some() && d.clocks.get(&i.key).is_some_and(|c| c.warm))
            .collect();
        let warm_steps = match warming.iter().any(|w| *w) {
            true => warmup.map_or(0, |(n, _)| n as usize),
            false => 0,
        };
        let total = warm_steps + steps.len();
        let mut records = vec![0u32; total * (slices * RECORD_WORDS) as usize];
        let mut params = vec![0u32; (slices * d.param_words) as usize];
        for ((instance, &seen), &warms) in instances.iter().zip(&visible).zip(&warming) {
            let slice = d.allocator.slice_of(instance.key).unwrap_or(0);
            let block = param_words(&d.effect, instance.params);
            let at = (slice * d.param_words) as usize;
            params[at..at + block.len()].copy_from_slice(&block);
            let paused = !seen && instance.cull == EffectCull::PauseWhenHidden;
            let moved = f64::from(moved(instance));
            let frame_dt: f64 = steps.iter().map(|s| f64::from(s.dt)).sum();
            let clock = d.clocks.entry(instance.key).or_default();
            clock.warm = false;
            let warm_dt = warmup.map_or(0.0, |(_, dt)| dt);
            // Death events read the source's dead stack, where its last step's kills are on top;
            // collision events its collision list.
            let event = d.emitter.source_event();
            let source = match (each, instance.source.and_then(|k| self.sources.get(&k))) {
                (0, _) | (_, None) => [0; 9],
                (each, Some(w)) => {
                    let list = match event {
                        SourceEvent::Location => w[1],
                        SourceEvent::Death => w[7],
                        SourceEvent::Collision => w[8],
                    };
                    [each, w[0], list, w[2], w[3], w[4], w[5], w[6], event.word()]
                }
            };
            let first_tick = steps[0].tick;
            for k in 0..total {
                let (step, share, hold) = match k.checked_sub(warm_steps) {
                    Some(f) => {
                        let step = steps[f];
                        let share = match frame_dt > 0.0 {
                            true => moved * f64::from(step.dt) / frame_dt,
                            false => 0.0,
                        };
                        (step, share, paused)
                    }
                    // A warmup step: still, and held (no spawn, no update) unless it warms.
                    None => {
                        let back = (warm_steps - k) as u64;
                        let step = ParticleStep {
                            step: 0,
                            tick: first_tick.wrapping_sub(back),
                            dt: warm_dt,
                        };
                        (step, 0.0, !warms)
                    }
                };
                // The emitter's own time runs `time_scale` times as fast.
                let step = ParticleStep {
                    dt: step.dt * scale,
                    ..step
                };
                let window = StepWindow {
                    start: clock.time,
                    end: clock.time + f64::from(step.dt),
                };
                let travelled = StepWindow {
                    start: clock.travelled,
                    end: clock.travelled + share,
                };
                let requested = match hold {
                    true => 0,
                    false => requested(&d.emitter, instance, &step, window, travelled)?,
                };
                let place = placement(&d.emitter, instance, window, travelled)?;
                let flags = ACTIVE
                    | if hold { PAUSED } else { 0 }
                    | if seen { VISIBLE } else { 0 }
                    | if d.collisions { COLLISIONS } else { 0 };
                let record = [
                    flags,
                    requested,
                    step.tick as u32,
                    instance.seed as u32,
                    (instance.seed >> 32) as u32,
                    step.dt.to_bits(),
                    (window.start as f32).to_bits(),
                    (window.end as f32).to_bits(),
                    place.first.to_bits(),
                    place.spacing.to_bits(),
                    place.trail,
                    place.rest.to_bits(),
                    source[0],
                    source[1],
                    source[2],
                    source[3],
                    source[4],
                    source[5],
                    source[6],
                    source[7],
                    source[8],
                ];
                let at = ((k as u32 * slices + slice) * RECORD_WORDS) as usize;
                records[at..at + RECORD_WORDS as usize].copy_from_slice(&record);
                if !hold {
                    clock.time = window.end;
                    clock.travelled = travelled.end;
                }
            }
        }
        let bytes = |w: &[u32]| words(w);
        let records = self
            .up
            .buffer(self.device, &bytes(&records), "sparx records")?;
        let params = self
            .up
            .buffer(self.device, &bytes(&params), "sparx params")?;
        self.keep.extend([records, params]);
        let tables =
            [Stage::Spawn, Stage::Update].map(|stage| self.interfaces(d, instances, stage));
        let [spawn, update] = tables;
        let tables = [spawn?, update?];
        for k in 0..total as u32 {
            self.step(d, records, params, k * slices, tables)?;
        }
        Ok(visible.iter().filter(|v| !**v).count())
    }

    /// The bindless index of `stage`'s interface buffer this frame (0 when its kernel names no
    /// interface): one record per slot for every slice, the instances' from their inputs.
    fn interfaces(
        &mut self,
        d: &Definition,
        instances: &[&SimInstance],
        stage: Stage,
    ) -> Result<u32, RenderError> {
        let names = match stage {
            Stage::Spawn => &d.interfaces[0],
            Stage::Update => &d.interfaces[1],
        };
        if names.is_empty() {
            return Ok(0);
        }
        let slices = d.allocator.slices() as usize;
        let mut records = vec![vec![InterfaceBinding::default(); names.len()]; slices];
        for instance in instances {
            let Some(slice) = d.allocator.slice_of(instance.key) else {
                continue;
            };
            let fallback;
            let own = match instance.inputs {
                Some(inputs) => inputs,
                None => {
                    fallback = InstanceInputs {
                        world: instance.world,
                        previous_world: instance.world,
                        params: instance.params.clone(),
                        ..InstanceInputs::default()
                    };
                    &fallback
                }
            };
            let empty = Default::default();
            let inputs = FrameInputs {
                effect: &d.effect,
                emitter: &d.emitter_name,
                instance: own,
                frame: self.resources.map_or(&empty, |r| r.data),
            };
            records[slice as usize] = self.binder.records(names, &inputs)?;
        }
        let words =
            self.binder
                .table(self.device, self.up, names.len(), &records, self.resources)?;
        let buffer = self
            .up
            .buffer(self.device, &words_bytes(&words), "sparx interfaces")?;
        self.keep.push(buffer);
        Ok(self.device.buffer_index(buffer)?.0)
    }

    /// Replaces the pool by one of `slices` slices holding the old one's state.
    fn grow(&mut self, d: &mut Definition, slices: u32) -> Result<(), RenderError> {
        let pool = PoolBuffers::new(self.device, self.passes.scan, &d.layout, slices)?;
        let first = d.pool.as_ref().map_or(0, |old| old.slices);
        if let Some(old) = d.pool.take() {
            self.out.extend(pool.copy_from(&old));
            self.keep.extend(old.buffers());
        }
        d.pool = Some(pool);
        if slices > first {
            self.init_range(d, first, slices - first, 0)?;
        }
        Ok(())
    }

    fn init(&mut self, d: &Definition, slice: u32, first_id: u32) -> Result<(), RenderError> {
        self.init_range(d, slice, 1, first_id)
    }

    /// Empties slices `first..first + count`.
    fn init_range(
        &mut self,
        d: &Definition,
        first: u32,
        count: u32,
        first_id: u32,
    ) -> Result<(), RenderError> {
        let Some(pool) = &d.pool else {
            return Ok(());
        };
        let index = |b: Buffer| self.device.buffer_index(b).map(|i| i.0);
        let pool_words = (pool.pool_bytes / 4) as u32;
        let push = SparxInitPush {
            attributes: index(pool.attributes)?,
            counters: index(pool.counters)?,
            dead: index(pool.dead)?,
            alive: index(pool.alive[0])?,
            next: index(pool.alive[1])?,
            flags: index(pool.flags)?,
            capacity: pool.capacity,
            pool_words,
            first,
            count,
            first_id,
            collide_flags: index(pool.collide_flags)?,
        };
        let threads = pool_words.max(pool.capacity) * count;
        self.out.extend([
            barrier(&pool.buffers(), all_access(), all_access()),
            Command::SetPipeline(self.passes.init),
            Command::PushConstants(push.bytes()),
            Command::Dispatch {
                groups: groups(threads),
            },
            barrier(&pool.buffers(), all_access(), all_access()),
        ]);
        Ok(())
    }

    /// The five passes of one step for every slice of `d`.
    fn step(
        &mut self,
        d: &mut Definition,
        records: Buffer,
        params: Buffer,
        record_base: u32,
        interfaces: [u32; 2],
    ) -> Result<(), RenderError> {
        let Some(pool) = &d.pool else {
            return Ok(());
        };
        let index = |b: Buffer| self.device.buffer_index(b).map(|i| i.0);
        let push = SparxSimPush {
            attributes: index(pool.attributes)?,
            params: index(params)?,
            records: index(records)?,
            counters: index(pool.counters)?,
            dead: index(pool.dead)?,
            alive: index(pool.alive[d.parity])?,
            next: index(pool.alive[1 - d.parity])?,
            flags: index(pool.flags)?,
            prefix: index(pool.prefix)?,
            spawn_counts: index(pool.spawn_counts)?,
            spawn_prefix: index(pool.spawn_prefix)?,
            work_counts: index(pool.work_counts)?,
            work_prefix: index(pool.work_prefix)?,
            dispatch: index(pool.dispatch)?,
            draws: index(pool.draws)?,
            interfaces: 0,
            slices: pool.slices,
            capacity: pool.capacity,
            record_base,
            param_words: d.param_words,
            collide_flags: index(pool.collide_flags)?,
            collide_prefix: index(pool.collide_prefix)?,
            collided: index(pool.collided)?,
        };
        let sync = || barrier(&pool.buffers(), all_access(), all_access());
        let p = self.passes;
        let with_interfaces = |table: u32| {
            Command::PushConstants(
                SparxSimPush {
                    interfaces: table,
                    ..push
                }
                .bytes(),
            )
        };
        let (spawn_push, update_push) = (
            with_interfaces(interfaces[0]),
            with_interfaces(interfaces[1]),
        );
        let push = Command::PushConstants(push.bytes());
        let per_slice = Command::Dispatch {
            groups: groups(pool.slices),
        };
        let out = &mut *self.out;
        out.extend([
            Command::SetPipeline(p.setup),
            push.clone(),
            per_slice.clone(),
            sync(),
        ]);
        out.extend(pool.scans[0].commands().iter().cloned());
        out.extend(pool.scans[1].commands().iter().cloned());
        out.extend([
            sync(),
            Command::SetPipeline(p.args),
            push.clone(),
            Command::Dispatch { groups: [1, 1, 1] },
            sync(),
            Command::SetPipeline(d.spawn),
            spawn_push,
            Command::DispatchIndirect {
                buffer: pool.dispatch,
                offset: 0,
            },
            sync(),
            Command::SetPipeline(d.update),
            update_push,
            Command::DispatchIndirect {
                buffer: pool.dispatch,
                offset: UPDATE_DISPATCH,
            },
            sync(),
        ]);
        out.extend(pool.scans[2].commands().iter().cloned());
        if d.collisions {
            out.extend(pool.scans[3].commands().iter().cloned());
        }
        out.extend([
            sync(),
            Command::SetPipeline(p.compact),
            push.clone(),
            Command::DispatchIndirect {
                buffer: pool.dispatch,
                offset: UPDATE_DISPATCH,
            },
            sync(),
            Command::SetPipeline(p.finalize),
            push,
            per_slice,
            sync(),
        ]);
        d.parity = 1 - d.parity;
        Ok(())
    }
}

/// Particles `instance` asks for on `step`: its rules (while playing) plus bursts due then.
fn requested(
    emitter: &Emitter,
    instance: &SimInstance,
    step: &ParticleStep,
    window: StepWindow,
    travelled: StepWindow,
) -> Result<u32, RenderError> {
    let rules = match instance.playing {
        true => spawn_count(
            emitter,
            &SpawnInputs {
                params: Some(instance.params),
                instance_seed: instance.seed,
                window,
                travelled,
            },
        )
        .map_err(|e| RenderError::Sparx(e.to_string()))?,
        false => 0,
    };
    let bursts = instance
        .bursts
        .iter()
        .filter(|(at, _)| *at == step.step)
        .fold(0u32, |n, (_, c)| n.saturating_add(*c));
    Ok(rules.saturating_add(bursts))
}

/// Where `instance`'s spawns of one step go along its movement from last tick's transform to
/// this tick's, the step's odometer window standing for that movement (as the reference steps);
/// a stopped instance spawns no trail (only bursts, at the step's end).
fn placement(
    emitter: &Emitter,
    instance: &SimInstance,
    window: StepWindow,
    travelled: StepWindow,
) -> Result<SpawnPlacement, RenderError> {
    let inputs = SpawnInputs {
        params: Some(instance.params),
        instance_seed: instance.seed,
        window,
        travelled,
    };
    let mut place = spawn_placement(emitter, &inputs, travelled)
        .map_err(|e| RenderError::Sparx(e.to_string()))?;
    if !instance.playing {
        place.trail = 0;
    }
    Ok(place)
}

/// A dispatch of `threads` threads, 64 per group, folded into rows
/// ([`concordia_rhi::dispatch_rows`]).
pub(crate) fn groups(threads: u32) -> [u32; 3] {
    concordia_rhi::dispatch_rows(threads.div_ceil(64).max(1))
}

/// The `sparx.simulate` graph pass running `commands` (a [`SimFrame`]'s).
pub fn add_simulate_pass(graph: &mut crate::graph::RenderGraph, commands: Vec<Command>) {
    graph.add_pass_recorded(
        SIMULATE_PASS,
        |p| p.side_effect(),
        Some(Box::new(move |ctx| {
            ctx.commands.commands.extend(commands.iter().cloned());
            Ok(())
        })),
    );
}

/// Metres `instance` moved since last tick (its inputs' transforms; none without inputs).
fn moved(instance: &SimInstance) -> f32 {
    instance.inputs.map_or(0.0, |i| {
        TransformMirror {
            world: i.world,
            previous: i.previous_world,
            dt: i.tick_dt,
            entities: Vec::new(),
        }
        .travelled()
    })
}

fn words_bytes(w: &[u32]) -> Vec<u8> {
    w.iter().flat_map(|x| x.to_le_bytes()).collect()
}
