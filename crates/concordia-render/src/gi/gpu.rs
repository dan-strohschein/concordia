//! The probe update on the GPU: trace every probe's rays through GI's scene, shade the hits,
//! blend irradiance and distance into the atlases, and relocate probes (`shaders/gi_update.slang`).

use std::num::NonZeroU64;

use concordia_core::math::{IVec3, Mat3, UVec3, Vec3, Vec4};
use concordia_rhi::{
    Buffer, BufferDesc, BufferUsage, Command, CommandList, Device, Format, MemoryLocation,
    Pipeline, QueueKind, Submit, dispatch_rows,
};
use concordia_shaders::ShaderCompiler;

use super::GiScene;
use super::scene_gpu::{SceneRefs, SharedScene};
use super::tiles::TileAtlas;
use crate::RenderError;
use crate::pipelines::{compute_pipeline, compute_pipeline_with};
use crate::scan::{compute_barrier, texture_barrier};

/// The probe lattice: probe (i, j, k) sits at `origin + (i, j, k) · spacing` (plus its offset).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ProbeGrid {
    /// Probe (0, 0, 0)'s grid point.
    pub origin: Vec3,
    /// Probes along each axis.
    pub counts: UVec3,
    /// Metres between neighbours.
    pub spacing: f32,
}

impl Default for ProbeGrid {
    fn default() -> Self {
        Self {
            origin: Vec3::ZERO,
            counts: UVec3::new(32, 8, 32),
            spacing: 1.5,
        }
    }
}

/// The sun as GI sees it (physical units).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GiSun {
    /// The direction light travels.
    pub direction: Vec3,
    /// Illuminance (lux) × colour, on a surface facing the sun.
    pub illuminance: Vec3,
}

impl GiSun {
    /// The world's sun (its first directional light), if any.
    pub(crate) fn of(world: &crate::RenderWorld) -> Option<Self> {
        world.lights.first().map(|l| Self {
            direction: l.direction,
            illuminance: Vec3::from(l.light.color)
                * l.light.illuminance_lux
                * l.light.scales.indirect.max(0.0),
        })
    }
}

/// A point or spot light as GI sees it (physical units).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GiLight {
    /// Position.
    pub position: Vec3,
    /// Reach in metres.
    pub range: f32,
    /// The spot's axis (unused for points).
    pub direction: Vec3,
    /// Intensity (candela) × colour.
    pub intensity: Vec3,
    /// Spot attenuation `saturate(cos · scale + offset)²` (points: 0, 1).
    pub spot: (f32, f32),
    /// What its shadows skip beside it (`LocalShadowSettings::ray_near`); `None`: it casts none.
    pub shadow_near: Option<f32>,
    /// The power of distance it falls by (2: inverse square; M21 21.78).
    pub falloff_exponent: f32,
}

impl GiLight {
    /// A scene light in GI's physical units.
    pub(crate) fn from_punctual(l: &crate::PunctualLight) -> Self {
        let (spot, outer) = match l.kind {
            crate::PunctualKind::Point => ((0.0, 1.0), None),
            crate::PunctualKind::Spot {
                inner,
                outer,
                eased,
            } => {
                let cone = concordia_render_types::SpotCone::of(inner, outer, eased);
                ((cone.scale, cone.offset), Some(outer))
            }
        };
        Self {
            position: l.position,
            range: l.range,
            direction: l.direction,
            // Its indirect share (M21 21.78): GI sees only that much of it.
            intensity: Vec3::from(l.color)
                * crate::lighting::candela(l.intensity_lumens)
                * l.scales.indirect.max(0.0),
            spot,
            shadow_near: l.shadows.map(|s| s.ray_near(outer)),
            falloff_exponent: l.falloff_exponent.max(0.0),
        }
    }
}

/// One frame's inputs to the probe update.
#[derive(Debug, Clone)]
pub struct GiInputs {
    /// The lattice this frame.
    pub grid: ProbeGrid,
    /// Rays per probe.
    pub rays: u32,
    /// The frame number (rotates the rays).
    pub frame: u32,
    /// The sun, if any.
    pub sun: Option<GiSun>,
    /// Point and spot lights.
    pub lights: Vec<GiLight>,
    /// The sky's irradiance as SH9 (physical), if any: what rays that miss see.
    pub sky: Option<[Vec3; 9]>,
    /// Where lights appeared this frame (probes near them react at once).
    pub light_events: Vec<Vec3>,
    /// Lights that switched on or off this frame (position, range): probes that take turns follow
    /// what they reach closely for a few updates.
    pub light_changes: Vec<(Vec3, f32)>,
    /// The old value's weight when nothing changes (a warm-up lowers it to converge fast).
    pub hysteresis: f32,
    /// Move probes out of geometry this update (the renderer does it while a lattice settles;
    /// relocating every frame on rotating rays jitters probes near the threshold).
    pub relocate: bool,
    /// World bounds (min, max) of geometry that moved, appeared or went (`GiScene::update`'s
    /// `changed`): probes whose grid points lie within them, grown by a spacing, relocate this
    /// update while the others keep their offsets (M9 9.0b5).
    pub moved: Vec<(Vec3, Vec3)>,
    /// Updates the probes share the work over: each traces every `turns`th one, except while the
    /// lattice settles, just after it scrolls in, and near a light that just appeared.
    pub turns: u32,
}

impl Default for GiInputs {
    fn default() -> Self {
        Self {
            grid: ProbeGrid::default(),
            rays: 256,
            frame: 0,
            sun: None,
            lights: Vec::new(),
            sky: None,
            light_events: Vec::new(),
            light_changes: Vec::new(),
            hysteresis: super::BASE_HYSTERESIS,
            relocate: true,
            moved: Vec::new(),
            turns: 1,
        }
    }
}

/// Rows of the parameter block (`gi.slang`).
const PARAM_ROWS: usize = 28;
/// Bordered tile sizes in texels (`gi.slang`).
const IRR_TILE: u64 = 10;
const DIST_TILE: u64 = 18;
/// A distance tile's interior texels (`gi.slang`'s `GI_DIST`, squared).
const DIST_TEXELS: u64 = 16 * 16;
/// Rays a probe for which the irradiance blend's smaller kernel has room (`gi_update.slang`'s
/// `GI_MAX_RAYS`).
const FEW_RAYS: u64 = 256;

/// Updates of its own for which a probe follows a light that appeared near it without delay.
const RECENT_UPDATES: u32 = 8;
/// The sampling biases along the normal and toward the eye, in probe spacings.
const NORMAL_BIAS: f32 = 0.2;
const VIEW_BIAS: f32 = 0.1;

/// The update's kernels.
#[derive(Debug, Clone, Copy)]
struct Kernels {
    trace: Pipeline,
    /// The trace on hardware ray queries (devices with ray tracing, M4 4.8c).
    trace_rq: Option<Pipeline>,
    blend_irradiance: Pipeline,
    /// The same for more than [`FEW_RAYS`] rays a probe.
    blend_many: Pipeline,
    blend_distance: Pipeline,
    near: Pipeline,
    relocate: Pipeline,
    scroll: Pipeline,
}

/// A bindless buffer GI writes from the CPU (Upload memory) or only the GPU (`Slot::gpu`, GPU
/// memory), grown as needed. Each CPU write goes to the next of `Slot::COPIES` buffers, so it never
/// changes data an earlier frame still in flight reads; read `index` after the write.
#[derive(Debug, Default)]
pub(crate) struct Slot {
    copies: [Copy; Slot::COPIES],
    /// The copy last written.
    at: usize,
    /// In GPU memory: written by shaders and copies only (M9 9.6c: the probes' atlases and rays,
    /// which spilled out of the CPU-visible heap once the radiance cache added cascades).
    gpu: bool,
}

/// One of a slot's buffers.
#[derive(Debug, Default, Clone, Copy)]
struct Copy {
    buffer: Option<Buffer>,
    size: u64,
    index: u32,
}

impl Slot {
    /// A frame being prepared and all the others that may be in flight.
    const COPIES: usize = crate::Renderer::MAX_FRAMES_IN_FLIGHT;

    /// A slot only the GPU writes.
    pub(crate) fn gpu() -> Self {
        Self {
            gpu: true,
            ..Self::default()
        }
    }

    /// Whether it lives in GPU memory.
    #[cfg(test)]
    pub(crate) fn in_gpu_memory(&self) -> bool {
        self.gpu
    }

    /// Its size in bytes.
    fn size(&self) -> u64 {
        self.copies[self.at].size
    }

    /// Holds at least `size` bytes, all zero (through a copy when in GPU memory; waits for it).
    pub(crate) fn zero(
        &mut self,
        device: &dyn Device,
        size: u64,
        label: &str,
    ) -> Result<(), RenderError> {
        if !self.gpu {
            return self.write(device, &vec![0u8; size as usize], label);
        }
        self.ensure(device, size, label)?;
        let staging = device.create_buffer(&BufferDesc {
            size: NonZeroU64::new(self.size()).unwrap_or(NonZeroU64::MIN),
            usage: BufferUsage::COPY_SRC,
            memory: MemoryLocation::Upload,
            label: format!("{label} zeros"),
        })?;
        let mut list = CommandList::new("gi zero");
        list.push(Command::CopyBuffer {
            src: staging,
            src_offset: 0,
            dst: self.buffer()?,
            dst_offset: 0,
            size: self.size(),
        });
        let done = device
            .write_buffer(staging, 0, &vec![0u8; self.size() as usize])
            .map_err(RenderError::from)
            .and_then(|()| submit(device, &list));
        device.destroy_buffer(staging);
        done
    }

    /// Holds at least `size` bytes (contents undefined after growing).
    pub(crate) fn ensure(
        &mut self,
        device: &dyn Device,
        size: u64,
        label: &str,
    ) -> Result<(), RenderError> {
        let size = size.max(16);
        let copy = &mut self.copies[self.at];
        if copy.buffer.is_some() && copy.size >= size {
            return Ok(());
        }
        if let Some(b) = copy.buffer.take() {
            device.destroy_buffer(b);
        }
        let buffer = device.create_buffer(&BufferDesc {
            size: NonZeroU64::new(size).unwrap_or(NonZeroU64::MIN),
            usage: BufferUsage::STORAGE
                | BufferUsage::BINDLESS
                | BufferUsage::COPY_SRC
                | BufferUsage::COPY_DST,
            memory: match self.gpu {
                true => MemoryLocation::GpuOnly,
                false => MemoryLocation::Upload,
            },
            label: label.into(),
        })?;
        *copy = Copy {
            buffer: Some(buffer),
            size,
            index: device.buffer_index(buffer)?.0,
        };
        Ok(())
    }

    /// Writes `bytes` to the next copy (growing first).
    pub(crate) fn write(
        &mut self,
        device: &dyn Device,
        bytes: &[u8],
        label: &str,
    ) -> Result<(), RenderError> {
        self.at = (self.at + 1) % Self::COPIES;
        self.ensure(device, bytes.len() as u64, label)?;
        if let Some(b) = self.copies[self.at].buffer
            && !bytes.is_empty()
        {
            device.write_buffer(b, 0, bytes)?;
        }
        Ok(())
    }

    /// [`Slot::write`] of `parts`' rows, one part after another, straight into the buffer.
    pub(crate) fn write_rows(
        &mut self,
        device: &dyn Device,
        parts: &[&[[u32; 4]]],
        label: &str,
    ) -> Result<(), RenderError> {
        self.at = (self.at + 1) % Self::COPIES;
        let bytes = parts.iter().map(|p| p.len() * 16).sum::<usize>();
        self.ensure(device, bytes as u64, label)?;
        if let Some(b) = self.copies[self.at].buffer
            && bytes > 0
        {
            device.fill_buffer(b, 0, bytes, &mut |to| {
                let (mut to, _) = to.as_chunks_mut::<16>();
                for part in parts {
                    let (now, rest) = to.split_at_mut(part.len());
                    concordia_core::wide::set(now, |i| crate::frame::le_row(part[i]));
                    to = rest;
                }
            })?;
        }
        Ok(())
    }

    /// Its bindless index (valid once written, until the next write).
    pub(crate) fn index(&self) -> u32 {
        self.copies[self.at].index
    }

    pub(crate) fn buffer(&self) -> Result<Buffer, RenderError> {
        self.copies[self.at]
            .buffer
            .ok_or_else(|| RenderError::Shader("a GI buffer was used before it existed".into()))
    }
}

/// The probes' GPU state and kernels.
pub struct GiProbes {
    kernels: Kernels,
    params: Slot,
    probes: Slot,
    rays: Slot,
    irradiance: Slot,
    distance: Slot,
    /// Their tiles as textures, which lookups read.
    irradiance_tiles: TileAtlas,
    distance_tiles: TileAtlas,
    layout: [u32; 2],
    /// The scene its rays see, and where it is this frame.
    scene: SharedScene,
    held: SceneRefs,
    lights: Slot,
    events: Slot,
    /// Where lights appeared lately, and the updates left in which probes near them follow any
    /// change without judging its noise.
    recent: Vec<(Vec3, f32, u32)>,
    /// One bit per probe near `GiInputs::moved`.
    moved: Slot,
    /// The rays near each distance texel this update (`gi_near`).
    near: Slot,
    /// The lattice the atlases hold (a different one resets them).
    grid: Option<ProbeGrid>,
}

impl GiProbes {
    /// Compiles the kernels.
    pub fn new(device: &dyn Device, compiler: &dyn ShaderCompiler) -> Result<Self, RenderError> {
        Self::over(SharedScene::default(), device, compiler)
    }

    /// [`GiProbes::new`] reading the scene `scene` holds, as its other users do.
    pub(crate) fn over(
        scene: SharedScene,
        device: &dyn Device,
        compiler: &dyn ShaderCompiler,
    ) -> Result<Self, RenderError> {
        let kernel = |entry: &str| compute_pipeline(device, compiler, "gi_update.slang", entry);
        let built_with = |entry: &str, define: &str| {
            let defines = [(define.to_owned(), "1".to_owned())].into();
            compute_pipeline_with(device, compiler, "gi_update.slang", entry, defines)
        };
        let trace_rq = match device.caps().ray_tracing {
            true => Some(built_with("gi_trace", "GI_RAY_QUERY")?),
            false => None,
        };
        Ok(Self {
            scene,
            held: SceneRefs::default(),
            kernels: Kernels {
                trace_rq,
                trace: kernel("gi_trace")?,
                blend_irradiance: kernel("gi_blend_irradiance")?,
                blend_many: built_with("gi_blend_irradiance", "GI_MANY_RAYS")?,
                blend_distance: kernel("gi_blend_distance")?,
                near: kernel("gi_near")?,
                relocate: kernel("gi_relocate")?,
                scroll: kernel("gi_scroll")?,
            },
            params: Slot::default(),
            probes: Slot::gpu(),
            rays: Slot::gpu(),
            irradiance: Slot::gpu(),
            distance: Slot::gpu(),
            irradiance_tiles: TileAtlas::default(),
            distance_tiles: TileAtlas::default(),
            layout: [1, 1],
            lights: Slot::default(),
            events: Slot::default(),
            recent: Vec::new(),
            moved: Slot::default(),
            near: Slot::gpu(),
            grid: None,
        })
    }

    /// Uploads this frame's scene and inputs and returns the update's commands (record them in
    /// order; the atlases are ready for sampling after them).
    pub fn prepare(
        &mut self,
        device: &dyn Device,
        scene: &GiScene,
        inputs: &GiInputs,
    ) -> Result<GiPasses, RenderError> {
        let grid = valid(inputs)?;
        let probes = u64::from(grid.counts.x * grid.counts.y * grid.counts.z);
        let rays = u64::from(inputs.rays);
        let reset = self.resets_for(&grid);
        // A move by whole cells scrolls: probes still inside keep their slots (M4 4.8d).
        let scrolled = match self.grid {
            Some(old) if !reset && old.origin != grid.origin => Some(origin_cell(&old)),
            _ => None,
        };
        if reset {
            self.probes.zero(device, probes * 16, "gi probes")?;
            self.irradiance
                .zero(device, probes * IRR_TILE * IRR_TILE * 16, "gi irradiance")?;
            self.distance
                .zero(device, probes * DIST_TILE * DIST_TILE * 8, "gi distance")?;
            self.make_tiles(device, probes)?;
            self.grid = Some(grid);
        }
        self.rays.ensure(device, probes * rays * 16, "gi rays")?;
        self.near
            .ensure(device, 2 * DIST_TEXELS * near_row(rays) * 8, "gi near rays")?;
        self.held = self.scene.sync(device, scene)?;
        let tlas = self.held.tlas;
        self.lights
            .write(device, &bytes(&light_rows(&inputs.lights)), "gi lights")?;
        let events = self.events_of(inputs);
        self.events.write(device, &bytes(&events), "gi events")?;
        let near: Vec<u8> = super::moved::near_mask(&grid, &inputs.moved)
            .iter()
            .flat_map(|w| w.to_le_bytes())
            .collect();
        self.moved.write(device, &near, "gi moved probes")?;
        self.grid = Some(grid);
        // Settling, scrolled-in and lit-up probes don't wait for their turn, so those updates
        // dispatch every probe and skip on the GPU.
        let slots = match reset || scrolled.is_some() || inputs.relocate {
            false if inputs.light_events.is_empty() => turn_slots(grid.counts, inputs.turns),
            _ => None,
        };
        let mut rows = self.param_rows(inputs, reset);
        rows[25][3] = u32::from(slots.is_some());
        rows[11][2] = events.len() as u32;
        rows[26] = [
            self.irradiance_tiles.texture()?.1,
            self.distance_tiles.texture()?.1,
            self.layout[0],
            self.layout[1],
        ];
        rows[27] = [self.near.index(), 0, 0, 0];
        rows[22] = [tlas.unwrap_or(0), u32::from(tlas.is_some()), 0, 0];
        if let Some(old) = scrolled {
            rows[23] = [old[0] as u32, old[1] as u32, old[2] as u32, 1];
        }
        self.params.write(device, &words(&rows), "gi params")?;
        let traced = trace_places(grid.counts, slots);
        self.commands(slots.unwrap_or(probes), traced, rays, scrolled.is_some())
    }

    /// The tiles' textures for `probes` probes.
    fn make_tiles(&mut self, device: &dyn Device, probes: u64) -> Result<(), RenderError> {
        let (irr, dist) = (IRR_TILE as u32, DIST_TILE as u32);
        self.layout = super::tiles::layout(probes, irr.max(dist)).ok_or_else(|| {
            RenderError::InvalidSettings(format!("GI: {probes} probes don't fit a texture"))
        })?;
        let (light, moments) = (Format::Rgba16Float, Format::Rg16Float);
        self.irradiance_tiles
            .ensure(device, self.layout, irr, light, "gi irradiance tiles")?;
        self.distance_tiles
            .ensure(device, self.layout, dist, moments, "gi distance tiles")
    }

    /// Runs one update (uploads, traces, blends; waits for the GPU).
    pub fn update(
        &mut self,
        device: &dyn Device,
        scene: &GiScene,
        inputs: &GiInputs,
    ) -> Result<(), RenderError> {
        let passes = self.prepare(device, scene, inputs)?;
        let mut list = CommandList::new("gi update");
        for c in passes.into_iter().flat_map(|(_, commands)| commands) {
            list.push(c);
        }
        submit(device, &list)
    }

    /// Whether the update traces with hardware ray queries (else the software BVH).
    pub fn ray_queries(&self) -> bool {
        self.kernels.trace_rq.is_some()
    }

    /// Whether the next update with `grid` starts over: the first one, or different counts or
    /// spacing, or an origin moved by less than whole cells (a move by whole cells scrolls).
    pub fn resets_for(&self, grid: &ProbeGrid) -> bool {
        let Some(old) = self.grid else {
            return true;
        };
        if old.counts != grid.counts || old.spacing != grid.spacing {
            return true;
        }
        let cells = (grid.origin - old.origin) / grid.spacing;
        (cells - cells.round()).abs().max_element() > 1e-3
    }

    /// The slot of world cell `cell` in lattice `grid` (`None` outside it).
    pub fn probe_at(&self, grid: &ProbeGrid, cell: [i32; 3]) -> Option<u32> {
        let origin = origin_cell(grid);
        let counts = grid.counts.as_ivec3();
        let rel = IVec3::from(cell) - IVec3::from(origin);
        if rel.min_element() < 0 || (rel - counts).max_element() >= 0 {
            return None;
        }
        let slot = IVec3::from(cell).rem_euclid(counts).as_uvec3();
        Some(slot.x + grid.counts.x * (slot.y + grid.counts.y * slot.z))
    }

    /// Every probe's relocation offset (xyz) and state (w: 0 inactive, 1 active, 2 fresh), by slot.
    pub fn probe_states(&self, device: &dyn Device) -> Result<Vec<Vec4>, RenderError> {
        let grid = self
            .grid
            .ok_or_else(|| RenderError::InvalidSettings("GI has no lattice yet".into()))?;
        let count = u64::from(grid.counts.x * grid.counts.y * grid.counts.z);
        let raw = download(device, self.probes.buffer()?, count * 16)?;
        Ok(raw
            .as_chunks::<16>()
            .0
            .iter()
            .map(|t| {
                let f = |k: usize| f32::from_le_bytes([t[k], t[k + 1], t[k + 2], t[k + 3]]);
                Vec4::new(f(0), f(4), f(8), f(12))
            })
            .collect())
    }

    /// The parameter block's bindless index (what sampling reads; valid after `prepare`).
    pub(crate) fn params_index(&self) -> u32 {
        self.params.index()
    }

    /// Probe `probe`'s irradiance texels (8 × 8, rows first; physical lux).
    pub fn irradiance(&self, device: &dyn Device, probe: u32) -> Result<Vec<Vec3>, RenderError> {
        let mut all = self.irradiances(device)?;
        match (probe as usize) < all.len() {
            true => Ok(all.swap_remove(probe as usize)),
            false => Err(RenderError::Shader(format!(
                "probe {probe} is outside the atlas"
            ))),
        }
    }

    /// Every probe's [`GiProbes::irradiance`], in one copy from the GPU.
    pub fn irradiances(&self, device: &dyn Device) -> Result<Vec<Vec<Vec3>>, RenderError> {
        let tile = (IRR_TILE * IRR_TILE * 16) as usize;
        let all = download(device, self.irradiance.buffer()?, self.irradiance.size())?;
        let texel = |texels: &[u8], k: usize| {
            let (x, y) = (k % 8 + 1, k / 8 + 1);
            let at = (y * IRR_TILE as usize + x) * 16;
            let f = |i: usize| {
                f32::from_le_bytes([texels[i], texels[i + 1], texels[i + 2], texels[i + 3]])
            };
            Vec3::new(f(at), f(at + 4), f(at + 8))
        };
        Ok(all
            .chunks_exact(tile)
            .map(|texels| (0..64).map(|k| texel(texels, k)).collect())
            .collect())
    }

    /// The light event rows: new lights (position, 0), then those that changed lately (position,
    /// range).
    fn events_of(&mut self, inputs: &GiInputs) -> Vec<[f32; 4]> {
        let updates = RECENT_UPDATES * inputs.turns.max(1);
        let changes = inputs.light_changes.iter();
        self.recent.retain_mut(|(_, _, left)| {
            *left -= 1;
            *left > 0
        });
        self.recent
            .extend(changes.map(|(at, range)| (*at, *range, updates)));
        let new = inputs.light_events.iter().map(|at| at.extend(0.0));
        let changed = self.recent.iter().map(|(at, range, _)| at.extend(*range));
        new.chain(changed).map(|row| row.to_array()).collect()
    }

    /// The parameter block (`gi.slang`).
    fn param_rows(&self, inputs: &GiInputs, reset: bool) -> [[u32; 4]; PARAM_ROWS] {
        let g = inputs.grid;
        let f = |v: [f32; 4]| v.map(f32::to_bits);
        let mut rows = [[0u32; 4]; PARAM_ROWS];
        rows[0] = f([g.origin.x, g.origin.y, g.origin.z, g.spacing]);
        rows[1] = [g.counts.x, g.counts.y, g.counts.z, inputs.rays];
        rows[2] = [
            self.probes.index(),
            self.rays.index(),
            self.irradiance.index(),
            self.distance.index(),
        ];
        if let Some(sun) = inputs.sun {
            rows[3] = f(sun.direction.extend(0.0).to_array());
            rows[3][3] = 1;
            rows[4] = f(sun.illuminance.extend(0.0).to_array());
        }
        rows[4][3] = inputs.frame;
        rows[5] = [
            self.lights.index(),
            inputs.lights.len() as u32,
            self.held.looks,
            self.held.instance_looks,
        ];
        rows[6] = [
            self.held.bvh[0],
            self.held.bvh[1],
            self.held.bvh[2],
            self.held.bvh[3],
        ];
        rows[7] = [
            self.held.bvh[4],
            self.held.tree.0,
            self.held.tree.1,
            u32::from(inputs.relocate),
        ];
        let rotation = ray_rotation(inputs.frame);
        for (k, r) in rows[8..11].iter_mut().enumerate() {
            *r = f(rotation.row(k).extend(0.0).to_array());
        }
        rows[11] = [
            u32::from(inputs.sky.is_some()),
            self.events.index(),
            inputs.light_events.len() as u32,
            u32::from(reset),
        ];
        if let Some(sh) = inputs.sky {
            for (r, c) in rows[12..21].iter_mut().zip(sh) {
                *r = f(c.extend(0.0).to_array());
            }
        }
        rows[21] = f([
            inputs.hysteresis.clamp(0.0, 1.0),
            1.5 * g.spacing,
            NORMAL_BIAS,
            VIEW_BIAS,
        ]);
        rows[24] = origin_row(&g);
        rows[25] = [
            self.moved.index(),
            u32::from(!inputs.moved.is_empty()),
            inputs.turns.max(1),
            0,
        ];
        rows
    }

    /// The update: trace (over `traced` places), blend (borders too), relocation, with barriers
    /// between.
    fn commands(
        &self,
        probes: u64,
        traced: u64,
        rays: u64,
        scrolled: bool,
    ) -> Result<GiPasses, RenderError> {
        let k = self.kernels;
        let push = |pass: u32| {
            Command::PushConstants(
                [self.params.index(), pass, 0, 0]
                    .iter()
                    .flat_map(|w| w.to_le_bytes())
                    .collect(),
            )
        };
        let (irr, dist, ray_buf, probe_buf) = (
            self.irradiance.buffer()?,
            self.distance.buffer()?,
            self.rays.buffer()?,
            self.probes.buffer()?,
        );
        let trace = match self.kernels.trace_rq.is_some() {
            true => k.trace_rq.unwrap_or(k.trace),
            false => k.trace,
        };
        let mut first = Vec::new();
        if scrolled {
            first.extend([
                Command::SetPipeline(k.scroll),
                push(0),
                Command::Dispatch {
                    groups: rows(probes, 64),
                },
                compute_barrier(&[irr, dist, probe_buf]),
            ]);
        }
        let near = self.near.buffer()?;
        let trace = [
            first,
            vec![
                Command::SetPipeline(k.near),
                push(0),
                Command::Dispatch {
                    groups: rows(2 * DIST_TEXELS, 64),
                },
                Command::SetPipeline(trace),
                push(0),
                Command::Dispatch {
                    groups: rows(traced * rays, 64),
                },
                compute_barrier(&[ray_buf, near]),
            ],
        ]
        .concat();
        let blend = vec![
            Command::SetPipeline(match rays <= FEW_RAYS {
                true => k.blend_irradiance,
                false => k.blend_many,
            }),
            push(0),
            Command::Dispatch {
                groups: rows(probes, 1),
            },
            Command::SetPipeline(k.blend_distance),
            push(0),
            Command::Dispatch {
                groups: rows(probes, 1),
            },
            compute_barrier(&[irr, dist]),
        ];
        let finish = vec![
            Command::SetPipeline(k.relocate),
            push(0),
            Command::Dispatch {
                groups: rows(probes, 64),
            },
            compute_barrier(&[irr, dist, probe_buf]),
            texture_barrier(&[
                self.irradiance_tiles.texture()?.0,
                self.distance_tiles.texture()?.0,
            ]),
        ];
        Ok(vec![
            ("gi.trace", trace),
            ("gi.blend", blend),
            ("gi.finish", finish),
        ])
    }
}

/// The update's stages, each a named list of commands (a graph pass apiece, so each is timed).
pub type GiPasses = Vec<(&'static str, Vec<Command>)>;

/// Entries a distance texel's list of near rays has room for, its count included (`gi_update.slang`'s
/// `near_row`): the cone it gathers holds a twentieth of the rays.
fn near_row(rays: u64) -> u64 {
    rays / 8 + 8
}

/// The world cell of the lattice's probe (0, 0, 0): rounded once, here, for the CPU and the GPU.
pub(super) fn origin_cell(grid: &ProbeGrid) -> [i32; 3] {
    (grid.origin / grid.spacing).round().as_ivec3().to_array()
}

/// The parameter block's row 24: the origin cell as integers (`gi.slang` reads it, M9 9.0b5).
pub(super) fn origin_row(grid: &ProbeGrid) -> [u32; 4] {
    let [x, y, z] = origin_cell(grid);
    [x as u32, y as u32, z as u32, 0]
}

/// How many places hold the probes of one turn (`gi_dispatched`); `None` when there are no turns.
fn turn_slots(counts: UVec3, turns: u32) -> Option<u64> {
    (turns > 1)
        .then(|| u64::from(counts.x.div_ceil(turns)) * u64::from(counts.y) * u64::from(counts.z))
}

/// How many places the trace covers (`gi_traced`): the whole 4 × 4 × 4 bricks over the lattice, or
/// whole blocks of 64 over one turn's `slots`.
fn trace_places(counts: UVec3, slots: Option<u64>) -> u64 {
    let bricks = || counts.to_array().map(|n| u64::from(n.div_ceil(4)));
    64 * slots.map_or_else(|| bricks().iter().product(), |n| n.div_ceil(64))
}

/// A dispatch of `threads` threads, `group` per group, folded into rows (`valid` keeps the group
/// count within `u32`).
fn rows(threads: u64, group: u64) -> [u32; 3] {
    let groups = threads.div_ceil(group);
    debug_assert!(groups <= u64::from(u32::MAX), "{groups} groups");
    dispatch_rows(u32::try_from(groups).unwrap_or(u32::MAX))
}

/// The grid, checked: counts 1..=256, a finite spacing and origin, 1..=512 rays (what the blend
/// kernels hold in group memory), and every pass's threads within a `u32` (the shaders' index).
fn valid(inputs: &GiInputs) -> Result<ProbeGrid, RenderError> {
    let g = inputs.grid;
    let bad = |m: String| Err(RenderError::Shader(format!("GI: {m}")));
    if g.counts.min_element() == 0 || g.counts.max_element() > 256 {
        return bad(format!("probe counts {} must be 1..=256", g.counts));
    }
    if !(g.spacing.is_finite() && g.spacing > 0.0) || !g.origin.is_finite() {
        return bad(format!(
            "spacing {} and origin {} must be finite",
            g.spacing, g.origin
        ));
    }
    if !(1..=512).contains(&inputs.rays) {
        return bad(format!("{} rays per probe must be 1..=512", inputs.rays));
    }
    let probes = trace_places(g.counts, None);
    let per_probe = u64::from(inputs.rays).max(DIST_TILE * DIST_TILE);
    if probes * per_probe > u64::from(u32::MAX) {
        return bad(format!(
            "{probes} probes × {per_probe} threads each is past a dispatch's {} threads",
            u32::MAX
        ));
    }
    Ok(g)
}

/// Four rows per light: position + range, axis, intensity, (spot scale, offset, the shadows'
/// `ray_near` or 0 without any, falloff exponent).
pub(crate) fn light_rows(lights: &[GiLight]) -> Vec<[f32; 4]> {
    lights
        .iter()
        .flat_map(|l| {
            [
                l.position.extend(l.range).to_array(),
                l.direction.extend(0.0).to_array(),
                l.intensity.extend(0.0).to_array(),
                [
                    l.spot.0,
                    l.spot.1,
                    l.shadow_near.unwrap_or(0.0),
                    l.falloff_exponent,
                ],
            ]
        })
        .collect()
}

/// A rotation that changes every frame (so the rays cover every direction over time).
fn ray_rotation(frame: u32) -> Mat3 {
    let hash = |x: u32| {
        let mut v = x.wrapping_mul(747_796_405).wrapping_add(2_891_336_453);
        v = ((v >> ((v >> 28) + 4)) ^ v).wrapping_mul(277_803_737);
        ((v >> 22) ^ v) as f32 / u32::MAX as f32
    };
    let (a, b, c) = (
        hash(frame.wrapping_mul(3)),
        hash(frame.wrapping_mul(3) + 1),
        hash(frame.wrapping_mul(3) + 2),
    );
    let axis = Vec3::new(a - 0.5, b - 0.5, 0.5 - c).normalize_or(Vec3::Y);
    Mat3::from_axis_angle(axis, c * std::f32::consts::TAU)
}

pub(super) fn bytes(rows: &[[f32; 4]]) -> Vec<u8> {
    rows.iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect()
}

fn words(rows: &[[u32; 4]]) -> Vec<u8> {
    rows.iter()
        .flatten()
        .flat_map(|w| w.to_le_bytes())
        .collect()
}

fn submit(device: &dyn Device, list: &CommandList) -> Result<(), RenderError> {
    device.submit(Submit {
        queue: QueueKind::Graphics,
        commands: list,
        wait: &[],
        signal: &[],
    })?;
    Ok(device.wait_idle()?)
}

/// `size` bytes of `buffer`, copied to a readback buffer.
fn download(device: &dyn Device, buffer: Buffer, size: u64) -> Result<Vec<u8>, RenderError> {
    let readback = device.create_buffer(&BufferDesc {
        size: NonZeroU64::new(size.max(16)).unwrap_or(NonZeroU64::MIN),
        usage: BufferUsage::COPY_DST,
        memory: MemoryLocation::Readback,
        label: "gi readback".into(),
    })?;
    let mut list = CommandList::new("gi readback");
    list.push(Command::CopyBuffer {
        src: buffer,
        src_offset: 0,
        dst: readback,
        dst_offset: 0,
        size,
    });
    submit(device, &list)?;
    let out = device.read_buffer(readback, 0, size)?;
    device.destroy_buffer(readback);
    Ok(out)
}

#[cfg(test)]
mod dispatch_tests {
    use super::*;

    fn validates(groups: [u32; 3]) -> bool {
        let mut list = CommandList::new("gi");
        list.push(Command::Dispatch { groups });
        list.validate().is_ok()
    }

    /// Vulkan promises only 65,535 groups in a row (lavapipe's limit).
    #[test]
    fn a_long_dispatch_folds_into_rows() {
        let groups = rows(82_944 * 64, 64);
        assert_eq!(groups, [65_535, 2, 1]);
        assert!(validates(groups));
    }

    /// The trace takes whole bricks over the lattice, or whole blocks over a turn's places.
    #[test]
    fn the_trace_has_a_place_for_every_probe() {
        assert_eq!(trace_places(UVec3::new(32, 16, 32), None), 32 * 16 * 32);
        assert_eq!(trace_places(UVec3::new(5, 3, 7), None), 2 * 2 * 64);
        assert_eq!(trace_places(UVec3::ONE, None), 64);
        assert_eq!(trace_places(UVec3::splat(8), Some(65)), 128);
    }

    #[test]
    fn every_pass_of_the_largest_lattice_validates() {
        let probes = 256 * 256 * 64;
        for (threads, group) in [
            (probes, 64),
            (probes * 512, 64),
            (probes, 1),
            (probes * IRR_TILE * IRR_TILE, 64),
            (probes * DIST_TILE * DIST_TILE, 64),
        ] {
            assert!(validates(rows(threads, group)), "{threads} / {group}");
        }
    }

    #[test]
    fn a_lattice_past_a_dispatchs_threads_is_refused() {
        let inputs = |counts| GiInputs {
            grid: ProbeGrid {
                counts,
                ..ProbeGrid::default()
            },
            rays: 64,
            ..GiInputs::default()
        };
        assert!(valid(&inputs(UVec3::new(256, 256, 64))).is_ok());
        let err = valid(&inputs(UVec3::splat(256))).unwrap_err().to_string();
        assert!(err.contains("16777216 probes"), "{err}");
    }
}

#[cfg(test)]
mod scale_tests {
    use super::*;
    use concordia_render_types::{DirectionalLight, LightScales};

    fn scaled(indirect: f32) -> LightScales {
        LightScales {
            indirect,
            ..LightScales::default()
        }
    }

    /// GI sees a light's indirect share of it (M21 21.78), and its falloff exponent reaches the
    /// GI light rows.
    #[test]
    fn gi_takes_each_lights_indirect_share_and_falloff() {
        let mut ids = concordia_core::id::DeterministicIdGen::new(3);
        let entity = concordia_core::id::IdSource::next_id(&mut ids).unwrap();
        let lamp = |indirect: f32| crate::PunctualLight {
            entity,
            position: Vec3::ZERO,
            direction: Vec3::NEG_Y,
            kind: crate::PunctualKind::Point,
            color: [1.0; 3],
            intensity_lumens: 100.0,
            range: 5.0,
            shadows: None,
            source_radius: 0.0,
            falloff_exponent: 4.5,
            scales: scaled(indirect),
        };
        let (full, part) = (
            GiLight::from_punctual(&lamp(1.0)),
            GiLight::from_punctual(&lamp(0.6)),
        );
        assert!((part.intensity - full.intensity * 0.6).abs().max_element() < 1e-4);
        assert_eq!(light_rows(&[part])[3][3], 4.5);
        let sun = |indirect: f32| crate::RenderWorld {
            lights: vec![crate::LightView {
                entity,
                direction: Vec3::NEG_Y,
                light: DirectionalLight {
                    illuminance_lux: 1000.0,
                    scales: scaled(indirect),
                    ..DirectionalLight::default()
                },
            }],
            ..crate::RenderWorld::default()
        };
        let (bright, dim) = (GiSun::of(&sun(1.0)).unwrap(), GiSun::of(&sun(0.6)).unwrap());
        assert!(
            (dim.illuminance - bright.illuminance * 0.6)
                .abs()
                .max_element()
                < 1e-3
        );
    }

    /// A distance texel's list (`gi_near`) has room for every ray in its cone, whatever its
    /// direction and the ray count.
    #[test]
    fn near_rays_fit_their_rows() {
        for rays in (1..=512).step_by(7).chain([128, 256, 512]) {
            let dirs: Vec<Vec3> = (0..rays)
                .map(|i| {
                    // `gi.slang`'s `gi_fibonacci`.
                    let phi = std::f32::consts::TAU * (i as f32 * 0.618_034).fract();
                    let z = 1.0 - (2.0 * i as f32 + 1.0) / rays as f32;
                    let r = (1.0 - z * z).max(0.0).sqrt();
                    Vec3::new(phi.cos() * r, phi.sin() * r, z)
                })
                .collect();
            let most = dirs
                .iter()
                .chain(&[Vec3::Z, Vec3::NEG_Z])
                .map(|d| dirs.iter().filter(|q| d.dot(**q) >= 0.9).count() as u64)
                .max();
            assert!(most < Some(near_row(rays)), "{rays} rays: {most:?}");
        }
    }
}
