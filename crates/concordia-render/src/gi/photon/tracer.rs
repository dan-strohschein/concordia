//! Photon's tracing pipeline (M9 9.5): rays in a shared format traced by a chain of tracers, each
//! resolving what it can and leaving the rest pending for the next: the screen (9.5c), then the
//! distance field (`SdfTracer`, here) or hardware ray queries (9.5b), as the device allows. A hit
//! is lit from the surface cache (`card_cache.slang`'s `card_lookup`); a miss sees the sky. The
//! clipmap's coarser levels are the far field. `shaders/trace_sdf.slang` is the field's kernel.

use concordia_core::math::Vec3;
use concordia_rhi::{Command, Device, Pipeline, RhiCaps};
use concordia_shaders::ShaderCompiler;

use crate::RenderError;
use crate::pipelines::compute_pipeline;

/// A hit's `w` while no tracer has resolved the ray.
pub(crate) const TRACE_PENDING: f32 = -1.0;
/// A hit's `w` when the ray missed (its colour is the sky's).
pub(crate) const TRACE_MISS: f32 = -2.0;
/// Rays per thread group.
const GROUP: u32 = 64;

/// The tracers, in the order a chain tries them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TracerKind {
    /// The camera's depth (HZB march; 9.5c).
    Screen,
    /// The global distance field.
    Sdf,
    /// Ray queries over the proxy acceleration structures (9.5b).
    Hardware,
}

/// The chain for a device: the screen first, then hardware ray queries where they are
/// accelerated, else the distance field (ray queries in software are slower than the field).
pub(crate) fn chain(caps: &RhiCaps) -> Vec<TracerKind> {
    let world = match caps.ray_tracing && caps.hw_ray_tracing {
        true => TracerKind::Hardware,
        false => TracerKind::Sdf,
    };
    vec![TracerKind::Screen, world]
}

/// A ray: from `origin` along `dir` (unit) between `t_min` and `t_max`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Ray {
    pub origin: Vec3,
    pub dir: Vec3,
    pub t_min: f32,
    pub t_max: f32,
}

impl Ray {
    /// A ray from `origin` along `dir` (normalized) up to `t_max`.
    pub(crate) fn new(origin: Vec3, dir: Vec3, t_max: f32) -> Self {
        Self {
            origin,
            dir: dir.normalize_or_zero(),
            t_min: 0.0,
            t_max,
        }
    }

    /// Its two float4 rows: (origin, t_min), (dir, t_max).
    pub(crate) fn rows(&self) -> [[f32; 4]; 2] {
        [
            self.origin.extend(self.t_min).to_array(),
            self.dir.extend(self.t_max).to_array(),
        ]
    }
}

/// What a tracer reads of the scene (bindless indices; `NONE` for no sky).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TraceScene {
    /// The clipmap's parameter block and levels.
    pub clip: [u32; 2],
    /// The card and instance tables, and the instance count.
    pub cards: u32,
    pub instances: u32,
    pub instance_count: u32,
    /// The cache's normal and radiance textures.
    pub normal: u32,
    pub radiance: u32,
    /// The sky's SH9 rows.
    pub sky: u32,
}

/// A batch of rays and their hits (bindless buffers): two float4 rows a ray; one float4 a hit,
/// radiance and distance (or [`TRACE_PENDING`], [`TRACE_MISS`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RayBatch {
    pub rays: u32,
    pub hits: u32,
    pub count: u32,
}

/// A tracer of the chain.
pub(crate) trait Tracer {
    fn kind(&self) -> TracerKind;
    /// The commands resolving `batch`'s pending rays it can.
    fn record(&self, batch: &RayBatch, scene: &TraceScene) -> Vec<Command>;
}

/// Sphere tracing the global distance field, finest level first.
pub(crate) struct SdfTracer {
    pipeline: Pipeline,
}

impl SdfTracer {
    pub(crate) fn new(
        device: &dyn Device,
        compiler: &dyn ShaderCompiler,
    ) -> Result<Self, RenderError> {
        Ok(Self {
            pipeline: compute_pipeline(device, compiler, "trace_sdf.slang", "trace_sdf")?,
        })
    }

    /// Traces `rays` through `scene` at once, every ray pending (tests and tools).
    #[cfg(test)]
    pub(crate) fn trace(
        &self,
        device: &dyn Device,
        scene: &TraceScene,
        rays: &[Ray],
    ) -> Result<Vec<[f32; 4]>, RenderError> {
        use concordia_rhi::{CommandList, transfer};
        let floats = |rows: &[[f32; 4]]| -> Vec<u8> {
            rows.iter()
                .flatten()
                .flat_map(|f| f.to_le_bytes())
                .collect()
        };
        let ray_rows: Vec<[f32; 4]> = rays.iter().flat_map(Ray::rows).collect();
        let pending = vec![[0.0, 0.0, 0.0, TRACE_PENDING]; rays.len()];
        let input = transfer::upload(device, &floats(&ray_rows), "trace rays")?;
        let hits = transfer::upload(device, &floats(&pending), "trace hits")?;
        let batch = RayBatch {
            rays: device.buffer_index(input)?.0,
            hits: device.buffer_index(hits)?.0,
            count: rays.len() as u32,
        };
        let mut list = CommandList::new("trace");
        for c in self.record(&batch, scene) {
            list.push(c);
        }
        transfer::submit_and_wait(device, &list)?;
        let raw = transfer::download(device, hits, rays.len() as u64 * 16)?;
        device.destroy_buffer(input);
        device.destroy_buffer(hits);
        Ok(raw
            .chunks(16)
            .map(|c| {
                [0, 1, 2, 3].map(|i| {
                    f32::from_le_bytes([c[i * 4], c[i * 4 + 1], c[i * 4 + 2], c[i * 4 + 3]])
                })
            })
            .collect())
    }
}

impl Tracer for SdfTracer {
    fn kind(&self) -> TracerKind {
        TracerKind::Sdf
    }

    fn record(&self, batch: &RayBatch, scene: &TraceScene) -> Vec<Command> {
        let push = [
            batch.rays,
            batch.hits,
            batch.count,
            scene.clip[0],
            scene.clip[1],
            scene.cards,
            scene.instances,
            scene.instance_count,
            scene.normal,
            scene.radiance,
            scene.sky,
            0,
        ];
        vec![
            Command::SetPipeline(self.pipeline),
            Command::PushConstants(push.iter().flat_map(|w| w.to_le_bytes()).collect()),
            Command::Dispatch {
                groups: [batch.count.div_ceil(GROUP), 1, 1],
            },
        ]
    }
}
