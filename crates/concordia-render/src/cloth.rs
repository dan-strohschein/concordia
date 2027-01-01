//! Garments (M8 8.10a): a `ClothRenderer`'s render mesh follows its simulated vertices on the
//! GPU. Each frame uploads only the simulation positions; two compute kernels
//! (`shaders/garment.slang`) give the simulation vertices their normals and put every render
//! vertex on its simulation triangle (`Embedding::deform`), writing the streams the draw reads.
//! The render vertices are never on the CPU and nothing is read back.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU64;
use std::sync::Arc;

use concordia_assets::{AssetRef, ClothBinding, ClothRenderer};
use concordia_core::math::Vec3;
use concordia_reflect::Reflect;
use concordia_rhi::{
    Access, AccessFlags, Buffer, BufferBarrier, BufferDesc, BufferUsage, Command, Device, Layout,
    MemoryLocation, Pipeline, Stages,
};
use concordia_shaders::ShaderCompiler;
use serde::{Deserialize, Serialize};

use crate::gpu::{GpuMesh, Uploads};
use crate::graph::{PassContext, RenderGraph};
use crate::motion::DrawKey;
use crate::skinning::Placement;
use crate::{RenderError, RenderWorld};

/// A garment's simulated vertices and binding, deforming one draw on the GPU.
#[derive(Debug, Clone, PartialEq)]
pub struct ClothDraw {
    /// The simulation vertices, in the draw's space.
    pub positions: Vec<Vec3>,
    /// The simulation mesh and the render mesh's place on it.
    pub binding: Arc<ClothBinding>,
}

impl ClothDraw {
    /// The draw of `r`, when it can be drawn.
    pub(crate) fn of(r: &ClothRenderer) -> Option<Self> {
        r.drawable().then(|| Self {
            positions: r.positions.clone(),
            binding: r.binding.clone(),
        })
    }

    /// Bounds holding every render vertex: the simulation vertices' box grown by the furthest
    /// any render vertex sits off its triangle.
    pub(crate) fn bounds(&self) -> (Vec3, Vec3) {
        let reach = Vec3::splat(self.binding.embedding().reach());
        let (lo, hi) = self.positions.iter().fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(lo, hi), p| (lo.min(*p), hi.max(*p)),
        );
        (lo - reach, hi + reach)
    }

    /// `self` `alpha` of the way from `before`'s positions (same binding and count), else itself.
    pub(crate) fn blended(&self, before: &Self, alpha: f32) -> Self {
        if before.positions.len() != self.positions.len() || before.binding != self.binding {
            return self.clone();
        }
        Self {
            positions: before
                .positions
                .iter()
                .zip(&self.positions)
                .map(|(a, b)| a.lerp(*b, alpha))
                .collect(),
            binding: self.binding.clone(),
        }
    }
}

/// What garments cost one frame (`render.stats`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub struct ClothStats {
    /// Garments deformed on the GPU.
    pub garments: u64,
    /// Their simulation vertices (uploaded as positions).
    pub simulated_vertices: u64,
    /// Render vertices the GPU wrote (position, normal and tangent each); never on the CPU.
    pub deformed_vertices: u64,
    /// Bytes of simulation positions uploaded this frame (16 per vertex).
    pub uploaded_bytes: u64,
    /// Bytes of bindings (triangles, adjacency, embedding) uploaded this frame: only a garment's
    /// first frame.
    pub binding_bytes: u64,
    /// Garments drawn at their bind pose instead: the binding doesn't fit the render mesh.
    pub refused: u64,
}

/// Threads per group in both kernels (`numthreads(64, 1, 1)`).
const THREADS: u32 = 64;

/// The two kernels of `shaders/garment.slang`.
#[derive(Debug, Clone, Copy)]
struct Kernels {
    normals: Pipeline,
    deform: Pipeline,
}

/// A binding's buffers on the GPU (bindless indices), uploaded once per key.
#[derive(Debug)]
struct GpuBinding {
    triangles: u32,
    starts: u32,
    faces: u32,
    corners: u32,
    weights: u32,
    buffers: Vec<Buffer>,
}

/// One draw's streams this frame, written by the GPU, and where they can be.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Deformed {
    pub(crate) positions: u32,
    pub(crate) normals: u32,
    pub(crate) tangents: u32,
    /// Last frame's render positions (bindless index), for its motion vectors (M21 21.110;
    /// `None` on its first frame or after a motion reset: it holds still).
    pub(crate) previous: Option<u32>,
    /// Bounds in the draw's space.
    pub(crate) bounds: (Vec3, Vec3),
}

/// One frame's garment work: each draw's streams (none for other draws), the dispatches, the
/// per-frame buffers to keep until the frame retires, and the stats.
#[derive(Debug, Default)]
pub(crate) struct ClothFrame {
    pub(crate) deformed: Vec<Option<Deformed>>,
    pub(crate) commands: Vec<Command>,
    pub(crate) kept: Vec<Buffer>,
    pub(crate) stats: ClothStats,
}

/// The renderer's garment state: the kernels (built on the first garment) and the bindings.
#[derive(Debug, Default)]
pub(crate) struct Garments {
    kernels: Option<Kernels>,
    bindings: BTreeMap<String, GpuBinding>,
    warned: BTreeSet<String>,
    /// Each garment draw's render positions last frame, with their vertex count: kept one more
    /// frame so this frame's draw gets real motion vectors.
    previous: BTreeMap<DrawKey, (Buffer, u32)>,
    /// Set by a motion reset: last frame's positions are not this frame's past.
    forget_previous: bool,
}

impl Garments {
    /// This frame's garment work for `world`'s draws, whose meshes are uploaded (`meshes`).
    pub(crate) fn prepare(
        &mut self,
        (device, compiler): (&dyn Device, &dyn ShaderCompiler),
        up: &mut Uploads,
        world: &RenderWorld,
        meshes: &BTreeMap<AssetRef, GpuMesh>,
    ) -> Result<ClothFrame, RenderError> {
        let mut frame = ClothFrame {
            deformed: vec![None; world.draws.len()],
            ..ClothFrame::default()
        };
        // Last frame's positions retire with this frame (those of garments gone, too).
        let mut previous = std::mem::take(&mut self.previous);
        frame.kept.extend(previous.values().map(|(b, _)| *b));
        if std::mem::take(&mut self.forget_previous) {
            previous.clear();
        }
        let draws = &world.draws;
        let dressed = concordia_core::wide::filter_map(draws.len(), |i| {
            draws[i].cloth.is_some().then_some(i)
        });
        for i in dressed {
            let draw = &draws[i];
            let (Some(cloth), Some(mesh)) = (&draw.cloth, meshes.get(&draw.mesh)) else {
                continue;
            };
            if !self.fits(cloth, mesh, &draw.mesh) {
                frame.stats.refused += 1;
                continue;
            }
            let kernels = self.kernels(device, compiler)?;
            frame.stats.binding_bytes += self.bind(device, up, &cloth.binding)?;
            let binding = &self.bindings[cloth.binding.key()];
            let (mut deformed, positions) =
                deform(device, up, (kernels, binding), cloth, mesh, &mut frame)?;
            let key = crate::renderer::motion_key(draw);
            deformed.previous = match previous.remove(&key) {
                Some((buffer, vertices)) if vertices == mesh.vertices => {
                    Some(device.buffer_index(buffer)?.0)
                }
                _ => None,
            };
            frame.deformed[i] = Some(deformed);
            self.previous.insert(key, (positions, mesh.vertices));
        }
        if !frame.commands.is_empty() {
            let outputs: Vec<Buffer> = frame.kept.clone();
            frame.commands.push(to_vertex_shading(&outputs));
        }
        Ok(frame)
    }

    /// Whether `cloth`'s embedding has one place per vertex of `mesh` (a refusal is logged once).
    fn fits(&mut self, cloth: &ClothDraw, mesh: &GpuMesh, reference: &AssetRef) -> bool {
        let embedded = cloth.binding.embedding().0.len();
        if embedded == mesh.vertices as usize {
            return true;
        }
        if self.warned.insert(cloth.binding.key().to_owned()) {
            tracing::warn!(target: "concordia::render", mesh = %reference, embedded, vertices = mesh.vertices, "a garment's binding doesn't fit its render mesh; drawn at its skin");
        }
        false
    }

    fn kernels(
        &mut self,
        device: &dyn Device,
        compiler: &dyn ShaderCompiler,
    ) -> Result<Kernels, RenderError> {
        if let Some(k) = self.kernels {
            return Ok(k);
        }
        let kernel = |entry: &str| {
            crate::pipelines::compute_pipeline(device, compiler, "garment.slang", entry)
        };
        let k = Kernels {
            normals: kernel("garment_normals")?,
            deform: kernel("garment_deform")?,
        };
        self.kernels = Some(k);
        Ok(k)
    }

    /// Uploads `binding` unless it is held; returns the bytes uploaded.
    fn bind(
        &mut self,
        device: &dyn Device,
        up: &mut Uploads,
        binding: &ClothBinding,
    ) -> Result<u64, RenderError> {
        if self.bindings.contains_key(binding.key()) {
            return Ok(0);
        }
        let (starts, faces) = adjacency(binding.triangles(), binding.vertices());
        let embedding = &binding.embedding().0;
        let corners: Vec<u32> = embedding.iter().map(|e| e.triangle).collect();
        let weights: Vec<f32> = embedding
            .iter()
            .flat_map(|e| [e.weights[0], e.weights[1], e.weights[2], e.offset])
            .collect();
        let streams = [
            words(binding.triangles()),
            words(&starts),
            words(&faces),
            words(&corners),
            floats(&weights),
        ];
        let bytes = streams.iter().map(|s| s.len() as u64).sum();
        let mut buffers = Vec::with_capacity(streams.len());
        for stream in &streams {
            buffers.push(up.buffer(device, stream, "garment binding")?);
        }
        let index = |k: usize| device.buffer_index(buffers[k]).map(|i| i.0);
        let gpu = GpuBinding {
            triangles: index(0)?,
            starts: index(1)?,
            faces: index(2)?,
            corners: index(3)?,
            weights: index(4)?,
            buffers: buffers.clone(),
        };
        self.bindings.insert(binding.key().to_owned(), gpu);
        Ok(bytes)
    }

    /// Makes the next frame's garments hold still (a motion history reset).
    pub(crate) fn forget_motion(&mut self) {
        self.forget_previous = true;
    }

    /// Frees every binding and the positions kept from last frame.
    pub(crate) fn destroy(&mut self, device: &dyn Device) {
        for (_, (buffer, _)) in std::mem::take(&mut self.previous) {
            device.destroy_buffer(buffer);
        }
        for (_, b) in std::mem::take(&mut self.bindings) {
            b.buffers
                .iter()
                .for_each(|&buffer| device.destroy_buffer(buffer));
        }
    }
}

/// Places each deformed draw where its cloth can be (unskinned, at its draw's matrix), its last
/// frame's positions in the instance's `motion.x` (index + 1; 0: none) for its motion vectors.
pub(crate) fn place(placements: &mut [Placement], deformed: &[Option<Deformed>]) {
    for (placed, d) in placements.iter_mut().zip(deformed) {
        if let Some(d) = d {
            placed.bounds = d.bounds;
            debug_assert_eq!(placed.skin[1], 0, "a garment draws unskinned");
            placed.prev_first = d.previous.map_or(0, |i| i + 1);
        }
    }
}

/// `mesh` reading `deformed`'s streams (its own without).
pub(crate) fn streams(mesh: GpuMesh, deformed: Option<Deformed>) -> GpuMesh {
    let mut mesh = mesh;
    if let Some(d) = deformed {
        (mesh.positions, mesh.normals, mesh.tangents) = (d.positions, d.normals, d.tangents);
    }
    mesh
}

/// Feeds `cloth`'s positions to a shadow-cache hasher (a moving garment redraws its shadows).
pub(crate) fn hash_positions(cloth: &ClothDraw, hasher: &mut impl std::hash::Hasher) {
    for p in &cloth.positions {
        for c in p.to_array() {
            hasher.write_u32(c.to_bits());
        }
    }
}

/// A hash of `cloth`'s positions: equal while the garment holds still.
pub(crate) fn positions_hash(cloth: &ClothDraw) -> u64 {
    use std::hash::Hasher;
    let mut hasher = std::hash::DefaultHasher::new();
    hash_positions(cloth, &mut hasher);
    hasher.finish()
}

/// The `cloth.deform` pass: the garments' dispatches, before anything draws.
pub(crate) fn add_pass(graph: &mut RenderGraph, commands: Vec<Command>) {
    if commands.is_empty() {
        return;
    }
    graph.add_pass_recorded(
        "cloth.deform",
        |p| p.side_effect(),
        Some(Box::new(move |ctx: &mut PassContext<'_>| {
            ctx.commands.commands.extend(commands.iter().cloned());
            Ok(())
        })),
    );
}

/// Uploads `cloth`'s positions, allocates its streams and records its two dispatches; returns
/// the streams and the render positions' buffer, which the caller keeps (it is next frame's past).
fn deform(
    device: &dyn Device,
    up: &mut Uploads,
    (kernels, binding): (Kernels, &GpuBinding),
    cloth: &ClothDraw,
    mesh: &GpuMesh,
    frame: &mut ClothFrame,
) -> Result<(Deformed, Buffer), RenderError> {
    let sim = cloth.positions.len() as u32;
    let rows: Vec<f32> = cloth
        .positions
        .iter()
        .flat_map(|p| [p.x, p.y, p.z, 0.0])
        .collect();
    let positions = up.buffer(device, &floats(&rows), "garment positions")?;
    frame.stats.uploaded_bytes += u64::from(sim) * 16;
    let mut storage = |bytes: u32, label: &str| -> Result<Buffer, RenderError> {
        let buffer = up.alloc(device, &storage_desc(bytes, label))?;
        frame.kept.push(buffer);
        Ok(buffer)
    };
    let render = mesh.vertices;
    let normals = storage(sim * 16, "garment simulation normals")?;
    let render_positions = up.alloc(
        device,
        &storage_desc(render * 12, "garment render positions"),
    )?;
    let out = [
        render_positions,
        storage(render * 12, "garment render normals")?,
        storage(render * 16, "garment render tangents")?,
    ];
    let index = |b: Buffer| device.buffer_index(b).map(|i| i.0);
    let (x, n) = (index(positions)?, index(normals)?);
    let [p, rn, rt] = [index(out[0])?, index(out[1])?, index(out[2])?];
    let push = [x, binding.triangles, binding.starts, binding.faces, n, sim];
    dispatch(&mut frame.commands, kernels.normals, &push, sim);
    frame
        .commands
        .push(concordia_rhi::transfer::compute_barrier(&[normals]));
    let push = [
        x,
        n,
        binding.triangles,
        binding.corners,
        binding.weights,
        mesh.tangents,
        p,
        rn,
        rt,
        render,
    ];
    dispatch(&mut frame.commands, kernels.deform, &push, render);
    frame.kept.push(positions);
    frame.stats.garments += 1;
    frame.stats.simulated_vertices += u64::from(sim);
    frame.stats.deformed_vertices += u64::from(render);
    let deformed = Deformed {
        positions: p,
        normals: rn,
        tangents: rt,
        previous: None,
        bounds: cloth.bounds(),
    };
    Ok((deformed, render_positions))
}

fn dispatch(commands: &mut Vec<Command>, kernel: Pipeline, push: &[u32], threads: u32) {
    if threads == 0 {
        return;
    }
    commands.extend([
        Command::SetPipeline(kernel),
        Command::PushConstants(words(push)),
        Command::Dispatch {
            groups: concordia_rhi::dispatch_rows(threads.div_ceil(THREADS)),
        },
    ]);
}

/// Each vertex's triangles, ascending, once per corner it is: (offsets, `vertices` + 1 of them;
/// triangle ids).
fn adjacency(triangles: &[u32], vertices: u32) -> (Vec<u32>, Vec<u32>) {
    let mut of: Vec<Vec<u32>> = vec![Vec::new(); vertices as usize];
    for (t, tri) in triangles.as_chunks::<3>().0.iter().enumerate() {
        for &v in tri {
            if let Some(list) = of.get_mut(v as usize) {
                list.push(t as u32);
            }
        }
    }
    let mut starts = Vec::with_capacity(of.len() + 1);
    let mut faces = Vec::new();
    for list in of {
        starts.push(faces.len() as u32);
        faces.extend(list);
    }
    starts.push(faces.len() as u32);
    (starts, faces)
}

/// A per-frame GPU-only storage buffer of `bytes` (at least 16).
fn storage_desc(bytes: u32, label: &str) -> BufferDesc {
    BufferDesc {
        size: NonZeroU64::new(u64::from(bytes.max(16))).unwrap_or(NonZeroU64::MIN),
        usage: BufferUsage::STORAGE | BufferUsage::BINDLESS,
        memory: MemoryLocation::GpuOnly,
        label: label.into(),
    }
}

/// The kernels' writes finish before vertex shaders read them.
fn to_vertex_shading(buffers: &[Buffer]) -> Command {
    let written = Access {
        stages: Stages::COMPUTE,
        access: AccessFlags::SHADER_WRITE,
        layout: Layout::General,
    };
    let read = Access {
        stages: Stages::VERTEX,
        access: AccessFlags::SHADER_READ,
        layout: Layout::General,
    };
    Command::Barrier {
        buffers: buffers
            .iter()
            .map(|&buffer| BufferBarrier {
                buffer,
                before: written,
                after: read,
            })
            .collect(),
        textures: Vec::new(),
    }
}

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn floats(values: &[f32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}
