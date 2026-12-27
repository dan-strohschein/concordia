//! The GPU solver (M8 8.8b, ADR-0183): `Cloth::step` in Slang compute (`shaders/cloth.slang`).
//! The cloth's coloured constraints are uploaded once; each step uploads the state, records every
//! substep's dispatches (one per colour, sizes fixed by the mesh) and reads the state back. There
//! are no float atomics, so on one device it repeats bit for bit (ADR-0183's deterministic mode).
//!
//! 8.9: each step also uploads its forces (one acceleration per vertex) and colliders; LOD,
//! teleports and impulses are decided on the CPU first (`Cloth::begin`, shared with the CPU
//! solver). Self-collision runs only on the CPU for now, so a step asking for it is refused.
//!
//! 8.16: links carry their looseness, limits their backstop, and each step uploads every vertex's
//! damping (its velocity kept per substep) and, with a backstop, the skin's normals.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use concordia_core::math::Vec3;
use concordia_rhi::{
    Buffer, Command, CommandList, ComputePipelineDesc, Device, Pipeline, QueueKind, RhiError,
    Submit, transfer,
};
use concordia_shaders::{CompileRequest, ShaderCompiler, Stage, Target};

use crate::collide::Shape;
use crate::colour::Coloured;
use crate::solver::Link;
use crate::{Cloth, ClothError, ClothState, Primitive, SolverSettings, Surroundings, Tether};

/// Threads per group in every kernel (`numthreads(64, 1, 1)`).
const THREADS: u32 = 64;
/// Bytes per vector row (`float4`).
const ROW: u64 = 16;
/// A limit's kind (`cloth.slang`): follows the skin, kept within its distance, or free.
const SKINNED: u32 = 0;
const BOUNDED: u32 = 1;
const FREE: u32 = 2;
/// A collider's kind (`cloth.slang`).
const ROUND: u32 = 0;
const CONVEX: u32 = 1;

/// The folder holding `cloth.slang`.
pub fn shader_dir() -> PathBuf {
    PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/shaders"))
}

/// Submits `commands`, waits for the device and returns their GPU time (ms) when it can measure it.
fn submit_timed_and_wait(
    device: &dyn Device,
    commands: &CommandList,
) -> Result<Option<f32>, RhiError> {
    let (sent, timed) = std::sync::mpsc::channel();
    let submit = Submit {
        queue: QueueKind::Graphics,
        commands,
        wait: &[],
        signal: &[],
    };
    device.submit_timed(
        submit,
        Box::new(move |t| {
            // A receiver gone (the wait timed out) has nothing left to tell.
            let _ = sent.send(t.total_ms);
        }),
    )?;
    device.wait_idle()?;
    // The timing arrives from the device's completion handler, which may lag the wait a little.
    let ms = timed.recv_timeout(Duration::from_secs(1)).ok().flatten();
    Ok(ms.map(|ms| ms as f32))
}

fn gpu(e: impl std::fmt::Display) -> ClothError {
    ClothError::Gpu(e.to_string())
}

/// The solver's compute pipelines.
#[derive(Debug, Clone, Copy)]
struct Kernels {
    predict: Pipeline,
    links: Pipeline,
    tethers: Pipeline,
    finish: Pipeline,
}

/// The GPU solver: a device and its compiled kernels.
pub struct GpuSolver {
    device: Arc<dyn Device>,
    kernels: Kernels,
}

impl std::fmt::Debug for GpuSolver {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuSolver").finish_non_exhaustive()
    }
}

impl GpuSolver {
    /// Compiles the kernels for `device` (it needs bindless buffers).
    pub fn new(device: Arc<dyn Device>, compiler: &dyn ShaderCompiler) -> Result<Self, ClothError> {
        if !device.caps().bindless {
            return Err(gpu("the device has no bindless buffers"));
        }
        let compile = |entry: &str| kernel(device.as_ref(), compiler, entry);
        let [predict, links, tethers, finish] = KERNELS;
        let kernels = Kernels {
            predict: compile(predict)?,
            links: compile(links)?,
            tethers: compile(tethers)?,
            finish: compile(finish)?,
        };
        Ok(Self { device, kernels })
    }

    /// Uploads `cloth`'s constraints, ready to step.
    pub fn upload(&self, cloth: Cloth) -> Result<GpuCloth, ClothError> {
        let mut owned = Owned {
            device: Arc::clone(&self.device),
            buffers: Vec::new(),
        };
        let n = cloth.rest().len() as u64;
        let mut state = || owned_storage(&mut owned, n * ROW);
        let (x, v, from, to, target, predicted) =
            (state()?, state()?, state()?, state()?, state()?, state()?);
        let slots = Slots {
            w: owned.upload(&floats(cloth.inv_masses()))?,
            limits: owned.upload(&limit_rows(cloth.max_distance(), cloth.backstop()))?,
            stretch: owned.upload(&link_rows(cloth.stretch()))?,
            bend: owned.upload(&link_rows(cloth.bend()))?,
            tethers: owned.upload(&tether_rows(cloth.tethers()))?,
            x,
            v,
            from,
            to,
            target,
            predicted,
        };
        Ok(GpuCloth {
            kernels: self.kernels,
            cloth,
            slots,
            owned,
            gpu_ms: Mutex::new(None),
        })
    }
}

/// Compiles one entry point of `cloth.slang` as a compute pipeline.
/// The solver's kernels in `cloth.slang`: predict, links, tethers, finish.
const KERNELS: [&str; 4] = ["predict", "project_links", "project_tethers", "finish"];

/// The compile of kernel `entry` for `target`.
fn request(entry: &str, target: Target) -> CompileRequest {
    CompileRequest {
        path: shader_dir().join("cloth.slang"),
        entry: entry.into(),
        stage: Stage::Compute,
        target,
        defines: Default::default(),
        include_dirs: vec![concordia_shaders::builtin_dir()],
    }
}

/// Every request the GPU solver makes for `target` (the shader inventory's, M19 19.2).
pub fn shader_requests(target: Target) -> Vec<CompileRequest> {
    KERNELS.map(|entry| request(entry, target)).to_vec()
}

fn kernel(
    device: &dyn Device,
    compiler: &dyn ShaderCompiler,
    entry: &str,
) -> Result<Pipeline, ClothError> {
    let module = compiler
        .compile(&request(entry, Target::from(device.caps().backend)))
        .map_err(|e| match e {
            concordia_shaders::ShaderError::MissingVariant(_) => {
                ClothError::MissingShader(e.to_string())
            }
            e => gpu(e),
        })?;
    let threads = module.reflection.threads_per_group;
    if threads != Some([THREADS, 1, 1]) {
        return Err(gpu(format!("{entry}: {threads:?} threads per group")));
    }
    device
        .create_compute_pipeline(&ComputePipelineDesc {
            shader: module.source(),
            threads_per_group: [THREADS, 1, 1],
            label: format!("cloth {entry}"),
        })
        .map_err(gpu)
}

/// A buffer and its bindless index.
#[derive(Debug, Clone, Copy)]
struct Slot {
    buffer: Buffer,
    index: u32,
}

/// Every buffer a cloth uses on the GPU.
#[derive(Debug, Clone, Copy)]
struct Slots {
    /// Inverse masses (`float`).
    w: Slot,
    /// Max distances and backstops (`[distance, kind, behind, radius]`).
    limits: Slot,
    stretch: Slot,
    bend: Slot,
    tethers: Slot,
    /// Positions, velocities, the skin at the start and end of the step, this substep's skin and
    /// the predicted positions (`float4` each).
    x: Slot,
    v: Slot,
    from: Slot,
    to: Slot,
    target: Slot,
    predicted: Slot,
}

/// The buffers a cloth owns, destroyed with it.
struct Owned {
    device: Arc<dyn Device>,
    buffers: Vec<Buffer>,
}

impl Owned {
    fn keep(&mut self, buffer: Result<Buffer, RhiError>) -> Result<Slot, ClothError> {
        let buffer = buffer.map_err(gpu)?;
        self.buffers.push(buffer);
        let index = self.device.buffer_index(buffer).map_err(gpu)?.0;
        Ok(Slot { buffer, index })
    }

    fn upload(&mut self, data: &[u8]) -> Result<Slot, ClothError> {
        let buffer = transfer::upload(self.device.as_ref(), data, "cloth constraints");
        self.keep(buffer)
    }
}

fn owned_storage(owned: &mut Owned, size: u64) -> Result<Slot, ClothError> {
    let buffer = transfer::storage_buffer(owned.device.as_ref(), size, "cloth state");
    owned.keep(buffer)
}

impl Drop for Owned {
    fn drop(&mut self) {
        for &buffer in &self.buffers {
            self.device.destroy_buffer(buffer);
        }
    }
}

/// A cloth's constraints on the GPU, ready to step.
pub struct GpuCloth {
    kernels: Kernels,
    cloth: Cloth,
    slots: Slots,
    owned: Owned,
    /// The last step's GPU time (ms).
    gpu_ms: Mutex<Option<f32>>,
}

impl std::fmt::Debug for GpuCloth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GpuCloth")
            .field("cloth", &self.cloth)
            .finish_non_exhaustive()
    }
}

impl GpuCloth {
    /// The cloth's constraints.
    pub fn cloth(&self) -> &Cloth {
        &self.cloth
    }

    /// The last step's GPU time (ms); `None` before a step or when the device can't measure it.
    pub fn gpu_ms(&self) -> Option<f32> {
        self.gpu_ms.lock().ok().and_then(|ms| *ms)
    }

    /// Advances `state` by `dt` while the skin moves to `skinned` (as [`Cloth::step`] does).
    pub fn step(
        &self,
        state: &mut ClothState,
        skinned: &[Vec3],
        dt: f32,
        settings: &SolverSettings,
    ) -> Result<(), ClothError> {
        self.step_in(state, skinned, dt, settings, &Surroundings::default())
    }

    /// Advances `state` by `dt` among `around` (as [`Cloth::step_in`] does).
    pub fn step_in(
        &self,
        state: &mut ClothState,
        skinned: &[Vec3],
        dt: f32,
        settings: &SolverSettings,
        around: &Surroundings,
    ) -> Result<(), ClothError> {
        if settings.self_collision.is_some() {
            return Err(gpu(
                "self-collision runs only on the CPU reference for now (M8 8.9); use Backend::Cpu",
            ));
        }
        let Some(accel) = self.cloth.begin(state, skinned, dt, settings, around)? else {
            return Ok(());
        };
        let h = dt / settings.substeps as f32;
        let keep = self.cloth.keep(h, settings);
        let normals = self.cloth.skin_normals(skinned);
        let inputs = self.inputs(&accel, &keep, normals.as_deref(), &around.colliders)?;
        let s = &self.slots;
        self.write(s.x, &state.positions)?;
        self.write(s.v, &state.velocities)?;
        self.write(s.from, &state.skinned)?;
        self.write(s.to, skinned)?;
        let device = self.owned.device.as_ref();
        let commands = self.commands(dt, settings, around, &inputs);
        let ms = submit_timed_and_wait(device, &commands).map_err(gpu)?;
        if let Ok(mut last) = self.gpu_ms.lock() {
            *last = ms;
        }
        state.positions = self.read(s.x)?;
        state.velocities = self.read(s.v)?;
        state.skinned = skinned.to_vec();
        Ok(())
    }

    /// Uploads this step's accelerations, damping, skin normals and colliders (freed when the
    /// step is done).
    fn inputs(
        &self,
        accel: &[Vec3],
        keep: &[f32],
        normals: Option<&[Vec3]>,
        colliders: &[Primitive],
    ) -> Result<Inputs, ClothError> {
        let mut owned = Owned {
            device: Arc::clone(&self.owned.device),
            buffers: Vec::new(),
        };
        let (rows, planes) = collider_rows(colliders);
        Ok(Inputs {
            accel: owned.upload(&vector_rows(accel))?,
            keep: owned.upload(&floats(keep))?,
            normals: owned.upload(&vector_rows(normals.unwrap_or(&[Vec3::ZERO])))?,
            colliders: owned.upload(&rows)?,
            planes: owned.upload(&planes)?,
            count: colliders.len() as u32,
            _owned: owned,
        })
    }

    fn write(&self, slot: Slot, vectors: &[Vec3]) -> Result<(), ClothError> {
        transfer::write(
            self.owned.device.as_ref(),
            slot.buffer,
            &vector_rows(vectors),
        )
        .map_err(gpu)
    }

    fn read(&self, slot: Slot) -> Result<Vec<Vec3>, ClothError> {
        let size = self.cloth.rest().len() as u64 * ROW;
        if size == 0 {
            return Ok(Vec::new());
        }
        let bytes =
            transfer::download(self.owned.device.as_ref(), slot.buffer, size).map_err(gpu)?;
        Ok(bytes
            .as_chunks::<16>()
            .0
            .iter()
            .map(|row| {
                let f = |o: usize| f32::from_le_bytes([row[o], row[o + 1], row[o + 2], row[o + 3]]);
                Vec3::new(f(0), f(4), f(8))
            })
            .collect())
    }

    /// Every substep's dispatches, in the CPU reference's order, a barrier after each.
    fn commands(
        &self,
        dt: f32,
        settings: &SolverSettings,
        around: &Surroundings,
        inputs: &Inputs,
    ) -> CommandList {
        let mut list = CommandList::new("cloth step");
        let h = dt / settings.substeps as f32;
        for k in 1..=settings.substeps {
            let f = k as f32 / settings.substeps as f32;
            self.predict(&mut list, f, h, settings, around, inputs);
            let loose = settings.loose_compliance / (h * h);
            let stretch = [settings.stretch_compliance / (h * h), loose];
            self.links(&mut list, self.slots.stretch, self.cloth.stretch(), stretch);
            if let Some(bend) = settings.bend_compliance {
                let bend = [bend / (h * h), loose];
                self.links(&mut list, self.slots.bend, self.cloth.bend(), bend);
            }
            self.tethers(&mut list);
            self.finish(&mut list, h, settings, inputs);
        }
        list
    }

    fn predict(
        &self,
        list: &mut CommandList,
        f: f32,
        h: f32,
        s: &SolverSettings,
        around: &Surroundings,
        inputs: &Inputs,
    ) {
        let o = &self.slots;
        let n = self.vertices();
        let words = [o.x, o.v, o.w, o.from, o.to, o.target, o.predicted].map(|s| s.index);
        let (g, wind) = (s.gravity, around.wind.velocity);
        let floats = [
            f,
            h,
            s.max_speed,
            g.x,
            g.y,
            g.z,
            wind.x,
            wind.y,
            wind.z,
            around.wind_blend(h),
        ];
        self.dispatch(
            list,
            self.kernels.predict,
            &[&words[..], &[n, inputs.accel.index, inputs.keep.index]].concat(),
            &floats,
            n,
        );
    }

    fn links(
        &self,
        list: &mut CommandList,
        links: Slot,
        coloured: &Coloured<Link>,
        compliances: [f32; 2],
    ) {
        let o = &self.slots;
        for (first, count) in coloured.ranges() {
            let words = [links.index, o.predicted.index, o.w.index, first, count];
            self.dispatch(list, self.kernels.links, &words, &compliances, count);
        }
    }

    fn tethers(&self, list: &mut CommandList) {
        let o = &self.slots;
        for (first, count) in self.cloth.tethers().ranges() {
            let words = [o.tethers, o.predicted, o.w, o.target].map(|s| s.index);
            let words = [&words[..], &[first, count]].concat();
            self.dispatch(list, self.kernels.tethers, &words, &[], count);
        }
    }

    fn finish(&self, list: &mut CommandList, h: f32, s: &SolverSettings, inputs: &Inputs) {
        let o = &self.slots;
        let n = self.vertices();
        let words = [o.predicted, o.x, o.v, o.target, o.limits].map(|s| s.index);
        let colliders = [
            n,
            inputs.colliders.index,
            inputs.count,
            inputs.planes.index,
            inputs.normals.index,
        ];
        self.dispatch(
            list,
            self.kernels.finish,
            &[&words[..], &colliders].concat(),
            &[h, s.thickness, s.friction],
            n,
        );
    }

    /// One dispatch of `threads` threads (none when 0), then a barrier on the moving state.
    fn dispatch(
        &self,
        list: &mut CommandList,
        kernel: Pipeline,
        words: &[u32],
        floats: &[f32],
        threads: u32,
    ) {
        if threads == 0 {
            return;
        }
        let o = &self.slots;
        let mut bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        bytes.extend(floats.iter().flat_map(|f| f.to_le_bytes()));
        list.push(Command::SetPipeline(kernel))
            .push(Command::PushConstants(bytes))
            .push(Command::Dispatch {
                groups: concordia_rhi::dispatch_rows(threads.div_ceil(THREADS)),
            })
            .push(transfer::compute_barrier(
                &[o.x, o.v, o.target, o.predicted].map(|s| s.buffer),
            ));
    }

    fn vertices(&self) -> u32 {
        self.cloth.rest().len() as u32
    }
}

/// One step's uploaded inputs; its buffers go when it does.
struct Inputs {
    accel: Slot,
    /// Each vertex's velocity kept per substep (`float`).
    keep: Slot,
    /// The skin's normals (`float4`; one zero row without a backstop).
    normals: Slot,
    colliders: Slot,
    planes: Slot,
    count: u32,
    _owned: Owned,
}

/// Five rows per collider, `[a, ra]`, `[b, rb]`, `[axis, length]`, `[across, k]`,
/// `[c, kind, first plane, planes]`, and the convex ones' planes `[normal, offset]` (each at
/// least one row, so the buffers are never empty).
fn collider_rows(colliders: &[Primitive]) -> (Vec<u8>, Vec<u8>) {
    let (mut rows, mut planes) = (Vec::new(), Vec::new());
    let row = |v: Vec3, w: f32| [v.x.to_bits(), v.y.to_bits(), v.z.to_bits(), w.to_bits()];
    for collider in colliders {
        match &collider.0 {
            Shape::Round(r) => rows.extend([
                row(r.a, r.ra),
                row(r.b, r.rb),
                row(r.axis, r.length),
                row(r.across, r.k),
                [r.c.to_bits(), ROUND, 0, 0],
            ]),
            Shape::Convex(faces) => {
                let first = planes.len() as u32;
                planes.extend(faces.iter().map(|p| row(p.normal(), p.offset())));
                rows.extend([[0; 4]; 4]);
                rows.push([0, CONVEX, first, faces.len() as u32]);
            }
        }
    }
    for list in [&mut rows, &mut planes] {
        if list.is_empty() {
            list.push([0; 4]);
        }
    }
    (words(rows), words(planes))
}

fn floats(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn words(rows: impl IntoIterator<Item = [u32; 4]>) -> Vec<u8> {
    rows.into_iter()
        .flatten()
        .flat_map(|w| w.to_le_bytes())
        .collect()
}

fn vector_rows(vectors: &[Vec3]) -> Vec<u8> {
    words(
        vectors
            .iter()
            .map(|v| [v.x.to_bits(), v.y.to_bits(), v.z.to_bits(), 0]),
    )
}

/// `[distance, kind, behind, radius]`: the kinds are `project_max_distance`'s cases, decided here
/// so the kernel never compares against infinity; the backstop is 0, 0 without one.
fn limit_rows(max_distance: &[f32], backstop: &[[f32; 2]]) -> Vec<u8> {
    words(max_distance.iter().enumerate().map(|(v, &d)| {
        let kind = if d <= 0.0 {
            SKINNED
        } else if d.is_finite() {
            BOUNDED
        } else {
            FREE
        };
        let [behind, radius] = backstop.get(v).copied().unwrap_or([0.0, 0.0]);
        let distance = if kind == BOUNDED { d.to_bits() } else { 0 };
        [distance, kind, behind.to_bits(), radius.to_bits()]
    }))
}

fn link_rows(links: &Coloured<Link>) -> Vec<u8> {
    words(
        links
            .items()
            .iter()
            .map(|l| [l.a, l.b, l.rest.to_bits(), l.looseness.to_bits()]),
    )
}

fn tether_rows(tethers: &Coloured<Tether>) -> Vec<u8> {
    words(
        tethers
            .items()
            .iter()
            .map(|t| [t.vertex, t.anchor, t.length.to_bits(), 0]),
    )
}
