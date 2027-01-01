//! Light for the surface cache's cards: radiosity (M9 9.4b, `card_radiosity.slang`) gathers each
//! lit card texel's indirect irradiance by tracing the global distance field and reading last
//! frame's card radiance at the hits; direct light (9.4a, `card_light.slang`) adds the sun and
//! the punctual lights (`light.slang`'s `punctual_sample`, shared with probe GI), shadowed by ray
//! queries, or without them by sphere tracing the same field (cards are mostly off screen, so the camera's shadow maps don't
//! cover them), and writes albedo / π · irradiance + emission. Both continue past the clipmap
//! through the far field (`clipmap.slang`'s `clip_trace_far`; M10 10.7).

use concordia_rhi::{Command, Device, Pipeline};
use concordia_shaders::ShaderCompiler;

use concordia_core::math::Vec3;

use super::card_tables::{LOOSE_FACES, TableRefs};
use super::surface_cache::{CacheTarget, CardWork, SurfaceCache};
use super::tracer::{FarField, TraceScene};
use crate::RenderError;
use crate::gi::gpu::light_rows;
use crate::gi::scene_gpu::RayScene;
use crate::gi::{GiLight, GiSun, Slot};
use crate::pipelines::{compute_pipeline, compute_pipeline_with};

/// How the radiance texture is made (written as storage, sampled by hits later).
pub(crate) const RADIANCE_USAGE: concordia_rhi::TextureUsage = concordia_rhi::TextureUsage::SAMPLED
    .union(concordia_rhi::TextureUsage::BINDLESS)
    .union(concordia_rhi::TextureUsage::STORAGE)
    .union(concordia_rhi::TextureUsage::COPY_SRC);

/// Texels per thread group side.
const TILE: u32 = 8;
/// The card texels round a reflection's hit its light averages, as a radius.
pub(crate) const REFLECTION_TEXELS: u32 = 2;
/// No buffer or texture (the kernels skip what it would hold).
const NONE: u32 = u32::MAX;

/// What lights the cards this frame.
#[derive(Debug, Clone)]
pub(crate) struct CardLightInputs {
    pub sun: Option<GiSun>,
    pub lights: Vec<GiLight>,
    /// The sky's irradiance as SH9 (physical), if any: what radiosity's missed rays see.
    pub sky: Option<[Vec3; 9]>,
    /// The clipmap's parameter block and level count (`PhotonScene::clip_refs`).
    pub clip: [u32; 2],
    /// The camera (the scheduler relights what is largest on screen first).
    pub eye: Vec3,
    /// GI's proxy scene's top level, for the hardware tracer (`PhotonScene::tlas`).
    pub rays: Option<RayScene>,
    /// The radiance cache's table, if there is one (the loose draws' indirect light).
    pub radiance: Option<u32>,
    /// What lies beyond the clipmap, for the tracers and the cards' own rays
    /// (`PhotonScene::far_field`; M9 9.8b2, M10 10.7).
    pub far: FarField,
}

/// How the cards are lit.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CardLightSettings {
    /// Radiosity's rays per texel a frame (0: no radiosity).
    pub rays: u32,
    /// The smallest weight a frame's estimate gets (a time constant of 1 / floor frames).
    pub floor: f32,
    /// Card texels lit a frame (the first card is lit even over it).
    pub budget: u64,
    /// Every ray here uses ray queries, on devices with them (M7 7.0d).
    pub ray_queries: bool,
    /// Averages the lit cards' texels for reflections (`card_means.slang`).
    pub means: bool,
}

impl Default for CardLightSettings {
    fn default() -> Self {
        Self {
            rays: 4,
            floor: 0.05,
            budget: 256 * 1024,
            ray_queries: false,
            means: true,
        }
    }
}

/// The passes' pipelines and buffers.
pub(crate) struct CardLighting {
    light: Pipeline,
    gather: Pipeline,
    loose: Pipeline,
    means: Pipeline,
    settings: CardLightSettings,
    /// Each atlas texel's means (`card_means.slang`).
    averages: Slot,
    sun: Slot,
    lights: Slot,
    sky: Slot,
    frame: u32,
    /// The lights last frame (a change relights every card first).
    lit_by: u64,
}

impl CardLighting {
    pub(crate) fn new(
        device: &dyn Device,
        compiler: &dyn ShaderCompiler,
        settings: CardLightSettings,
    ) -> Result<Self, RenderError> {
        if !(settings.floor > 0.0 && settings.floor <= 1.0) {
            return Err(RenderError::InvalidSettings(format!(
                "radiosity floor {} must be in (0, 1]",
                settings.floor
            )));
        }
        let rays = settings.ray_queries;
        Ok(Self {
            light: ray_pipeline(device, compiler, ("card_light.slang", "card_light"), rays)?,
            gather: ray_pipeline(
                device,
                compiler,
                ("card_radiosity.slang", "card_gather"),
                rays,
            )?,
            loose: ray_pipeline(device, compiler, ("card_loose.slang", "card_loose"), rays)?,
            means: compute_pipeline(device, compiler, "card_means.slang", "card_means")?,
            settings,
            averages: Slot::gpu(),
            sun: Slot::default(),
            lights: Slot::default(),
            sky: Slot::default(),
            frame: 0,
            lit_by: 0,
        })
    }

    /// This frame's work lighting every captured card of `cache` and its loose draws (`None`:
    /// there are neither).
    pub(crate) fn record(
        &mut self,
        device: &dyn Device,
        cache: &mut SurfaceCache,
        inputs: &CardLightInputs,
    ) -> Result<Option<CardWork>, RenderError> {
        let cards = cache.cards();
        let captured = cards.iter().filter(|c| c.captured);
        let side = captured.map(|c| c.rect.width.max(c.rect.height)).max();
        if side.is_none() && cache.loose().members.is_empty() {
            return Ok(None);
        }
        let side = side.unwrap_or(1);
        let lights = lights_hash(inputs);
        if lights != self.lit_by {
            cache.mark_dirty_all();
            self.lit_by = lights;
        }
        let tables = cache.upload_tables(device, inputs.eye, self.settings.budget)?;
        self.upload_inputs(device, inputs)?;
        let groups = [
            side.div_ceil(TILE),
            side.div_ceil(TILE),
            tables.work_count.max(1),
        ];
        let gathering = self.settings.rays > 0;
        let indirect = gathering.then(|| cache.swap_indirect());
        let index = |t| cache.texture_index(t);
        let far = inputs.far.words();
        let faces = inputs.rays.map_or([NONE; 3], |r| r.faces);
        let radiosity = indirect.map(|pair| {
            let push: [u32; 25] = [
                tables.cards,
                tables.work_count,
                index(CacheTarget::Normal),
                index(CacheTarget::Radiance),
                pair.write.1,
                tables.instances,
                tables.instance_count,
                inputs.clip[0],
                inputs.clip[1],
                if inputs.sky.is_some() {
                    self.sky.index()
                } else {
                    NONE
                },
                self.frame,
                self.settings.rays,
                self.settings.floor.to_bits(),
                pair.read.1,
                tables.work,
                far[0],
                far[1],
                far[2],
                far[3],
                far[4],
                inputs.rays.map_or(NONE, |r| r.tlas),
                faces[0],
                faces[1],
                faces[2],
                tables.owners,
            ];
            dispatch(self.gather, &push, groups)
        });
        let push: [u32; 20] = [
            tables.cards,
            tables.work_count,
            index(CacheTarget::Albedo),
            index(CacheTarget::Normal),
            index(CacheTarget::Emission),
            index(CacheTarget::Radiance),
            self.lights.index(),
            inputs.lights.len() as u32,
            self.sun.index(),
            inputs.clip[0],
            inputs.clip[1],
            indirect.map_or(NONE, |pair| pair.read.1),
            tables.work,
            far[0],
            far[1],
            far[2],
            far[3],
            far[4],
            inputs.rays.map_or(NONE, |r| r.tlas),
            0,
        ];
        let loose = self.light_loose(inputs, &tables);
        let means = self.average(
            device,
            cache,
            inputs,
            &tables,
            indirect.map(|pair| pair.read.1),
            groups,
        )?;
        let tlas = inputs.rays.map_or(NONE, |r| r.tlas);
        cache.set_trace_scene(TraceScene {
            clip: inputs.clip,
            cards: tables.cards,
            instances: tables.instances,
            instance_count: tables.instance_count,
            normal: index(CacheTarget::Normal),
            radiance: index(CacheTarget::Radiance),
            means: match self.settings.means {
                true => self.averages.index(),
                false => NONE,
            },
            side: cache.side(),
            sky: if inputs.sky.is_some() {
                self.sky.index()
            } else {
                NONE
            },
            tlas,
            faces,
            owners: tables.owners,
            far: inputs.far,
        });
        self.frame = self.frame.wrapping_add(1);
        Ok(Some(CardWork {
            radiosity,
            light: [loose, dispatch(self.light, &push, groups)].concat(),
            means,
            first_radiance: cache.take_first_light(),
            indirect,
        }))
    }

    /// The commands averaging the lit cards' texels for reflections (`card_means.slang`).
    fn average(
        &mut self,
        device: &dyn Device,
        cache: &SurfaceCache,
        inputs: &CardLightInputs,
        tables: &TableRefs,
        indirect: Option<u32>,
        groups: [u32; 3],
    ) -> Result<Vec<Command>, RenderError> {
        if !self.settings.means {
            return Ok(Vec::new());
        }
        let side = cache.side();
        let size = u64::from(side) * u64::from(side) * 32;
        self.averages.ensure(device, size, "card means")?;
        let push = [
            tables.cards,
            tables.work_count,
            tables.work,
            cache.texture_index(CacheTarget::Normal),
            cache.texture_index(CacheTarget::Radiance),
            cache.texture_index(CacheTarget::Albedo),
            indirect.unwrap_or(NONE),
            self.averages.index(),
            side,
            inputs.clip[0],
            inputs.clip[1],
            REFLECTION_TEXELS,
        ];
        // Last frame's hits read the same buffer.
        let barrier = vec![crate::scan::compute_barrier(&[self.averages.buffer()?])];
        Ok([
            barrier.clone(),
            dispatch(self.means, &push, groups),
            barrier,
        ]
        .concat())
    }

    /// The commands lighting the loose instances of `tables` (none without any).
    fn light_loose(&self, inputs: &CardLightInputs, tables: &TableRefs) -> Vec<Command> {
        let Some(light) = tables.loose_light else {
            return Vec::new();
        };
        let far = inputs.far.words();
        let push = [
            tables.instances,
            tables.instance_count - tables.loose_count,
            tables.loose_count,
            tables.loose_light_index,
            self.lights.index(),
            inputs.lights.len() as u32,
            self.sun.index(),
            inputs.sky.map_or(NONE, |_| self.sky.index()),
            inputs.clip[0],
            inputs.clip[1],
            inputs.radiance.map_or(0, |t| t + 1),
            inputs.rays.map_or(NONE, |r| r.tlas),
            far[0],
            far[1],
            far[2],
            far[3],
            far[4],
            0,
            0,
            0,
        ];
        let groups = concordia_rhi::dispatch_rows((tables.loose_count * LOOSE_FACES).div_ceil(64));
        // Last frame's hits read the same buffer.
        let barrier = || vec![crate::scan::compute_barrier(&[light])];
        [barrier(), dispatch(self.loose, &push, groups), barrier()].concat()
    }

    /// The sun, the lights and the sky into their buffers.
    fn upload_inputs(
        &mut self,
        device: &dyn Device,
        inputs: &CardLightInputs,
    ) -> Result<(), RenderError> {
        let floats = |rows: &[[f32; 4]]| -> Vec<u8> {
            let rows = if rows.is_empty() {
                &[[0.0; 4]][..]
            } else {
                rows
            };
            rows.iter()
                .flatten()
                .flat_map(|f| f.to_le_bytes())
                .collect()
        };
        let sun = inputs.sun.map_or([[0.0; 4]; 2], |s| {
            [
                s.direction.extend(1.0).to_array(),
                s.illuminance.extend(0.0).to_array(),
            ]
        });
        self.sun.write(device, &floats(&sun), "card sun")?;
        self.lights
            .write(device, &floats(&light_rows(&inputs.lights)), "card lights")?;
        let sky: Vec<[f32; 4]> = inputs.sky.map_or_else(Vec::new, |sh| {
            sh.iter().map(|c| c.extend(0.0).to_array()).collect()
        });
        self.sky.write(device, &floats(&sky), "card sky")?;
        Ok(())
    }
}

/// Kernel `entry` of `file`, built with ray queries if `ray_queries` and `device` has them.
fn ray_pipeline(
    device: &dyn Device,
    compiler: &dyn ShaderCompiler,
    (file, entry): (&str, &str),
    ray_queries: bool,
) -> Result<Pipeline, RenderError> {
    let defines = match ray_queries && device.caps().ray_tracing {
        true => [("TRACE_RAY_QUERY".to_owned(), "1".to_owned())].into(),
        false => Default::default(),
    };
    compute_pipeline_with(device, compiler, file, entry, defines)
}

/// A hash of what lights the cards: the sun, the lights and the sky, by their bits.
fn lights_hash(inputs: &CardLightInputs) -> u64 {
    let mut words: Vec<u32> = Vec::new();
    if let Some(s) = inputs.sun {
        words.extend(s.direction.to_array().map(f32::to_bits));
        words.extend(s.illuminance.to_array().map(f32::to_bits));
    }
    words.extend(
        light_rows(&inputs.lights)
            .iter()
            .flatten()
            .map(|f| f.to_bits()),
    );
    for c in inputs.sky.iter().flatten() {
        words.extend(c.to_array().map(f32::to_bits));
    }
    let mut h = std::hash::DefaultHasher::new();
    std::hash::Hash::hash(&words, &mut h);
    std::hash::Hasher::finish(&h)
}

/// One dispatch of `pipeline` with `push`.
fn dispatch(pipeline: Pipeline, push: &[u32], groups: [u32; 3]) -> Vec<Command> {
    vec![
        Command::SetPipeline(pipeline),
        Command::PushConstants(push.iter().flat_map(|w| w.to_le_bytes()).collect()),
        Command::Dispatch { groups },
    ]
}
