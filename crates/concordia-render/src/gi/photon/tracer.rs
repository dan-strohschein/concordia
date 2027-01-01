//! Photon's tracing pipeline (M9 9.5): rays in a shared format traced by a chain of tracers, each
//! resolving what it can and leaving the rest pending for the next: the screen (9.5c), then the
//! distance field (`SdfTracer`, here) or hardware ray queries (9.5b), as the device allows. A hit
//! is lit from the surface cache (`card_cache.slang`'s `card_lookup`); a miss sees the sky. The
//! clipmap's coarser levels are the far field, and past them the instances reaching beyond it are
//! traced in their own fields (`FarField`, M9 9.8b2). The kernels share `shaders/trace.slang`.

use concordia_core::math::{Mat4, Vec3};
use concordia_rhi::{Command, Device, Pipeline, RhiCaps};
use concordia_shaders::ShaderCompiler;

use crate::RenderError;
use crate::gi::Slot;
use crate::pipelines::{compute_pipeline, compute_pipeline_with};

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
    /// The cards' means (`card_means.slang`; M9 9.7d), and the atlas's side in texels.
    pub means: u32,
    pub side: u32,
    /// The sky's SH9 rows.
    pub sky: u32,
    /// GI's proxy scene's top level (hardware ray queries; `u32::MAX` without one).
    pub tlas: u32,
    /// Its meshes', triangles' and instances' rows, for the normals of what ray queries hit.
    pub faces: [u32; 3],
    /// The instance whose light each of its instances shows ([`TableRefs::owners`]).
    ///
    /// [`TableRefs::owners`]: super::card_tables::TableRefs::owners
    pub owners: u32,
    /// What lies beyond the clipmap (M9 9.8b2).
    pub far: FarField,
}

/// The far field (M9 9.8b2; `clipmap.slang`'s `FarField`): the instances reaching past the
/// clipmap's coarsest level (rows as the composition's, `count` of them) and the distance-field
/// atlas (records, brick tables, texture), traced in their own fields beyond the clipmap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FarField {
    pub rows: u32,
    pub count: u32,
    pub fields: u32,
    pub tables: u32,
    pub atlas: u32,
}

impl FarField {
    /// Nothing beyond the clipmap.
    pub(crate) const NONE: Self = Self {
        rows: u32::MAX,
        count: 0,
        fields: u32::MAX,
        tables: u32::MAX,
        atlas: u32::MAX,
    };

    /// Its push words, in `clipmap.slang`'s `far_field` order.
    pub(crate) fn words(&self) -> [u32; 5] {
        [self.rows, self.count, self.fields, self.tables, self.atlas]
    }
}

impl TraceScene {
    /// No world scene: hits read nothing, misses no sky (the screen tracer's own tests).
    #[cfg(test)]
    pub(crate) fn empty() -> Self {
        Self {
            clip: [u32::MAX, 0],
            cards: u32::MAX,
            instances: u32::MAX,
            instance_count: 0,
            normal: u32::MAX,
            radiance: u32::MAX,
            means: u32::MAX,
            side: 0,
            sky: u32::MAX,
            tlas: u32::MAX,
            faces: [u32::MAX; 3],
            owners: u32::MAX,
            far: FarField::NONE,
        }
    }
}

/// What the screen tracer marches: the camera's world → clip, its depth (reverse-Z, a bindless
/// texture of `size`), and how thick a surface in it counts as, in metres.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ScreenView {
    pub view_proj: Mat4,
    pub size: [u32; 2],
    pub depth: u32,
    pub thickness: f32,
}

impl ScreenView {
    /// Its rows (`trace_screen.slang`): world → clip, clip → world, then size, depth and
    /// thickness.
    pub(crate) fn rows(&self) -> Vec<[u32; 4]> {
        let inv = self.view_proj.inverse();
        let mut rows: Vec<[u32; 4]> = (0..4)
            .map(|k| self.view_proj.row(k).to_array().map(f32::to_bits))
            .collect();
        rows.extend((0..4).map(|k| inv.row(k).to_array().map(f32::to_bits)));
        rows.push([
            self.size[0],
            self.size[1],
            self.depth,
            self.thickness.to_bits(),
        ]);
        rows
    }
}

/// A batch of rays and their hits (bindless buffers): two float4 rows a ray; one float4 a hit,
/// radiance and distance (or [`TRACE_PENDING`], [`TRACE_MISS`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RayBatch {
    pub rays: u32,
    pub hits: u32,
    pub count: u32,
    /// The card texels round each hit its radiance averages, as a radius (0: the hit's own; M9
    /// 9.7d: reflections, which would show the cards' radiosity noise as grain).
    pub hit_texels: u32,
    /// The radiance cache's table + 1 that lights each hit's indirect light in place of its
    /// card's radiosity (0: the card's; M9 9.7d: reflections).
    pub hit_cache: u32,
}

/// A tracer of the chain.
pub(crate) trait Tracer: Send {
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
        trace_now(self, device, scene, rays)
    }
}

impl Tracer for SdfTracer {
    fn kind(&self) -> TracerKind {
        TracerKind::Sdf
    }

    fn record(&self, batch: &RayBatch, scene: &TraceScene) -> Vec<Command> {
        dispatch(self.pipeline, batch, scene)
    }
}

/// Ray queries against GI's proxy scene (`trace_hw.slang`, built with `TRACE_RAY_QUERY`).
pub(crate) struct HardwareTracer {
    pipeline: Pipeline,
}

impl HardwareTracer {
    /// The tracer, on a device with ray queries (an error otherwise).
    pub(crate) fn new(
        device: &dyn Device,
        compiler: &dyn ShaderCompiler,
    ) -> Result<Self, RenderError> {
        if !device.caps().ray_tracing {
            return Err(RenderError::InvalidSettings(
                "the hardware tracer needs ray queries".into(),
            ));
        }
        let defines = [("TRACE_RAY_QUERY".to_owned(), "1".to_owned())].into();
        Ok(Self {
            pipeline: compute_pipeline_with(
                device,
                compiler,
                "trace_hw.slang",
                "trace_hw",
                defines,
            )?,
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
        trace_now(self, device, scene, rays)
    }
}

impl Tracer for HardwareTracer {
    fn kind(&self) -> TracerKind {
        TracerKind::Hardware
    }

    /// Nothing without a top level (the rays stay pending).
    fn record(&self, batch: &RayBatch, scene: &TraceScene) -> Vec<Command> {
        match scene.tlas {
            u32::MAX => Vec::new(),
            _ => dispatch(self.pipeline, batch, scene),
        }
    }
}

/// Marching the camera's depth in screen space (`trace_screen.slang`); rays that leave the screen
/// or pass behind nothing stay pending for the next tracer.
pub(crate) struct ScreenTracer {
    pipeline: Pipeline,
    view: Slot,
}

impl ScreenTracer {
    pub(crate) fn new(
        device: &dyn Device,
        compiler: &dyn ShaderCompiler,
    ) -> Result<Self, RenderError> {
        Ok(Self {
            pipeline: compute_pipeline(device, compiler, "trace_screen.slang", "trace_screen")?,
            view: Slot::default(),
        })
    }

    /// This frame's view (uploaded for `record`).
    pub(crate) fn set_view(
        &mut self,
        device: &dyn Device,
        view: &ScreenView,
    ) -> Result<(), RenderError> {
        let bytes: Vec<u8> = view
            .rows()
            .iter()
            .flatten()
            .flat_map(|w| w.to_le_bytes())
            .collect();
        self.view.write(device, &bytes, "screen view")
    }

    /// Traces `rays` over `view` at once, every ray pending (tests and tools).
    #[cfg(test)]
    pub(crate) fn trace(
        mut self,
        device: &dyn Device,
        scene: &TraceScene,
        view: &ScreenView,
        rays: &[Ray],
    ) -> Result<Vec<[f32; 4]>, RenderError> {
        self.set_view(device, view)?;
        trace_now(&self, device, scene, rays)
    }
}

impl Tracer for ScreenTracer {
    fn kind(&self) -> TracerKind {
        TracerKind::Screen
    }

    fn record(&self, batch: &RayBatch, scene: &TraceScene) -> Vec<Command> {
        let mut commands = dispatch(self.pipeline, batch, scene);
        if let Some(Command::PushConstants(push)) = commands.get_mut(1) {
            push.extend(self.view.index().to_le_bytes());
        }
        commands
    }
}

/// One dispatch of a tracer kernel over `batch` (`trace.slang`'s `TracePush`).
fn dispatch(pipeline: Pipeline, batch: &RayBatch, scene: &TraceScene) -> Vec<Command> {
    let head = [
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
        scene.tlas,
        batch.hit_texels,
        batch.hit_cache,
        scene.means,
        scene.side,
    ];
    let tail = scene
        .far
        .words()
        .into_iter()
        .chain(scene.faces)
        .chain([scene.owners]);
    let push: Vec<u32> = head.into_iter().chain(tail).collect();
    vec![
        Command::SetPipeline(pipeline),
        Command::PushConstants(push.iter().flat_map(|w| w.to_le_bytes()).collect()),
        Command::Dispatch {
            groups: concordia_rhi::dispatch_rows(batch.count.div_ceil(GROUP)),
        },
    ]
}

/// Traces `rays` through `scene` with `tracer` at once, every ray pending (tests and tools).
#[cfg(test)]
fn trace_now(
    tracer: &dyn Tracer,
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
        hit_texels: 0,
        hit_cache: 0,
    };
    let mut list = CommandList::new("trace");
    for c in tracer.record(&batch, scene) {
        list.push(c);
    }
    transfer::submit_and_wait(device, &list)?;
    let raw = transfer::download(device, hits, rays.len() as u64 * 16)?;
    device.destroy_buffer(input);
    device.destroy_buffer(hits);
    Ok(raw
        .chunks(16)
        .map(|c| {
            [0, 1, 2, 3]
                .map(|i| f32::from_le_bytes([c[i * 4], c[i * 4 + 1], c[i * 4 + 2], c[i * 4 + 3]]))
        })
        .collect())
}
