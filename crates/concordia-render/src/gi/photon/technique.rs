//! Photon as the GI technique (M9 9.6a, ADR-0200): its scene (fields, clipmap, proxies), the
//! surface cache and its lighting, the world tracer the device's caps choose, and the final
//! gather the forward pass reads. GPU parts are made on the first frame (meshes that arrive
//! before wait for them).

use std::collections::HashMap;
use std::sync::Arc;

use concordia_assets::{AssetRef, Material, MeshData};
use concordia_core::math::Vec3;
use concordia_material::MaterialProgram;
use concordia_photon::clipmap::ClipmapSettings;
use concordia_rhi::Device;
use concordia_shaders::ShaderCompiler;

use super::card_light::{CardLightInputs, CardLightSettings, CardLighting};
use super::gather::{Gather, GatherSettings, ReflectionLobe};
use super::radiance_cache::{CacheSettings, RadianceCache};
use super::scene::{Field, PhotonScene};
use super::surface_cache::{SurfaceCache, SurfaceCacheSettings};
use super::tracer::{HardwareTracer, SdfTracer, Tracer, TracerKind, chain};
use super::view::ViewPass;
use crate::RenderError;
use crate::gi::technique::{GiFrame, Prepared, ScreenInputs, Technique};
use crate::gi::{GiLight, GiLook, GiSettings, GiSun, GiTier};
use crate::view_mode::GiView;

/// Photon's parts' settings.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PhotonSettings {
    pub clip: ClipmapSettings,
    /// The distance-field atlas's side in bricks.
    pub atlas_side: u32,
    pub cache: SurfaceCacheSettings,
    pub light: CardLightSettings,
    pub gather: GatherSettings,
    /// The radiance cache long diffuse rays end in (M9 9.6c; none: they trace on).
    pub radiance: Option<CacheSettings>,
    /// Traced reflections (M9 9.7a), for each lobe (its `lobe` is set per gather; M9 9.7c);
    /// `None`: the environment's, the medium tier (M9 9.9b).
    pub reflect: Option<GatherSettings>,
    /// Which world tracer it may use (M9 9.9b).
    pub tracing: Tracing,
}

/// The world tracers a tier allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tracing {
    /// The distance field only (the medium tier).
    Software,
    /// Hardware ray queries where the device accelerates them, else the distance field.
    Best,
}

impl Default for PhotonSettings {
    fn default() -> Self {
        Self {
            clip: ClipmapSettings::default(),
            atlas_side: 16,
            cache: SurfaceCacheSettings::default(),
            light: CardLightSettings::default(),
            gather: GatherSettings::default(),
            radiance: Some(CacheSettings::default()),
            reflect: Some(GatherSettings::specular()),
            tracing: Tracing::Best,
        }
    }
}

impl PhotonSettings {
    /// The settings of a Photon tier (`medium` up; `epic` runs as `high` until hit shading exists).
    pub(crate) fn for_tier(tier: GiTier) -> Self {
        match tier {
            GiTier::low | GiTier::medium => Self {
                reflect: None,
                tracing: Tracing::Software,
                ..Self::default()
            },
            GiTier::high | GiTier::epic => Self::default(),
        }
    }

    /// Everything captured and lit every frame, quick to settle (tests).
    #[cfg(test)]
    pub(crate) fn fast() -> Self {
        Self {
            clip: ClipmapSettings {
                levels: 2,
                ..ClipmapSettings::default()
            },
            cache: SurfaceCacheSettings {
                budget: u64::MAX,
                ..SurfaceCacheSettings::default()
            },
            light: CardLightSettings {
                floor: 0.1,
                budget: u64::MAX,
                ..CardLightSettings::default()
            },
            ..Self::default()
        }
    }
}

/// The GPU parts.
struct Parts {
    scene: PhotonScene,
    cache: SurfaceCache,
    lighting: CardLighting,
    tracer: Box<dyn Tracer>,
    gather: Gather,
    /// One reflections gather per lobe, in `ReflectionLobe::ALL` order (M9 9.7c); none at the
    /// medium tier (M9 9.9b).
    reflect: Option<[Gather; 3]>,
    /// The debug views, made when one is first shown (M9 9.9b).
    view: Option<ViewPass>,
}

/// The technique.
pub(crate) struct PhotonTechnique {
    settings: PhotonSettings,
    pending: Vec<(AssetRef, MeshData)>,
    parts: Option<Parts>,
    /// A sky in place of the world's (tests without an environment).
    sky: Option<[Vec3; 9]>,
    /// The radiance cache (M9 9.6c).
    radiance: Option<RadianceCache>,
    /// Each material's lobes beyond the first (M7 7.0d, [`LobeUse`]).
    lobes: HashMap<AssetRef, LobeUse>,
    /// Each material's mean look, for the cache when it is made.
    looks: HashMap<AssetRef, GiLook>,
}

/// Which reflection lobes beyond the first closure's a material can give a pixel (M7 7.0d): a
/// lobe's gather runs only while a drawn material has the lobe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LobeUse {
    second: bool,
    haze: bool,
}

impl LobeUse {
    /// Every lobe (a material not known, or not compiled: never skip what it might need).
    const ALL: Self = Self {
        second: true,
        haze: true,
    };

    /// `material`'s lobes: a second closure with two slabs or more; haze with any slab's haze, or
    /// with two slabs (the closure budget merges a coat into its base keeping the coat's
    /// highlight as haze).
    fn of(material: &Material) -> Self {
        match MaterialProgram::compile(material) {
            Ok(p) => {
                let layered = p.closures() > 1;
                Self {
                    second: layered,
                    haze: layered || p.slabs().iter().any(|(_, s)| s.haze.is_some()),
                }
            }
            Err(_) => Self::ALL,
        }
    }

    /// Whether it has `lobe` (the first closure's always).
    fn has(self, lobe: ReflectionLobe) -> bool {
        match lobe {
            ReflectionLobe::First => true,
            ReflectionLobe::Second => self.second,
            ReflectionLobe::Haze => self.haze,
        }
    }

    /// The lobes of `world`'s draws' materials.
    fn drawn(world: &crate::RenderWorld, known: &HashMap<AssetRef, LobeUse>) -> Self {
        // One of each run of a kind.
        let runs = world.draws.chunk_by(|a, b| Arc::ptr_eq(&a.kind, &b.kind));
        runs.map(|run| known.get(&run[0].material).copied().unwrap_or(Self::ALL))
            .fold(
                Self {
                    second: false,
                    haze: false,
                },
                |a, b| Self {
                    second: a.second || b.second,
                    haze: a.haze || b.haze,
                },
            )
    }
}

impl PhotonTechnique {
    pub(crate) fn new(settings: PhotonSettings) -> Self {
        Self {
            settings,
            pending: Vec::new(),
            parts: None,
            sky: None,
            radiance: settings.radiance.map(RadianceCache::new),
            lobes: HashMap::new(),
            looks: HashMap::new(),
        }
    }

    /// The technique under a uniform test sky (SH9 irradiance, physical).
    #[cfg(test)]
    pub(crate) fn with_sky(settings: PhotonSettings, sky: [Vec3; 9]) -> Self {
        Self {
            sky: Some(sky),
            ..Self::new(settings)
        }
    }

    /// The parts, made on first use with the meshes that waited.
    fn parts(
        &mut self,
        device: &dyn Device,
        compiler: &dyn ShaderCompiler,
    ) -> Result<&mut Parts, RenderError> {
        if self.parts.is_none() {
            let s = self.settings;
            let world = chain(device.caps()).last().copied();
            let tracer: Box<dyn Tracer> = match (s.tracing, world) {
                (Tracing::Best, Some(TracerKind::Hardware)) => {
                    Box::new(HardwareTracer::new(device, compiler)?)
                }
                _ => Box::new(SdfTracer::new(device, compiler)?),
            };
            let light = CardLightSettings {
                ray_queries: tracer.kind() == TracerKind::Hardware,
                means: s.reflect.is_some_and(|r| r.hit_texels > 0),
                ..s.light
            };
            let mut parts = Parts {
                scene: PhotonScene::new(device, compiler, s.clip, s.atlas_side)?,
                cache: SurfaceCache::new(device, s.cache)?,
                lighting: CardLighting::new(device, compiler, light)?,
                tracer,
                gather: Gather::new(device, compiler, s.gather)?,
                reflect: s
                    .reflect
                    .map(|r| reflect_gathers(device, compiler, r))
                    .transpose()?,
                view: None,
            };
            for (reference, mesh) in self.pending.drain(..) {
                parts.cache.add_mesh(&reference, &mesh)?;
                parts.scene.add_mesh(&reference, &mesh)?;
            }
            for (reference, look) in &self.looks {
                parts.cache.add_look(reference, *look);
            }
            self.parts = Some(parts);
        }
        self.parts
            .as_mut()
            .ok_or_else(|| RenderError::InvalidSettings("Photon's parts weren't made".into()))
    }
}

impl Technique for PhotonTechnique {
    fn name(&self) -> &'static str {
        "photon"
    }

    /// `[render.probes]` is the probes' alone.
    fn configure(&mut self, _: &GiSettings) {}

    fn holds_mesh(&self, reference: &AssetRef) -> bool {
        let cached = self.radiance.as_ref().is_none_or(|c| c.holds(reference));
        cached
            && match &self.parts {
                Some(p) => p.cache.holds(reference) && p.scene.holds(reference),
                None => self.pending.iter().any(|(r, _)| r == reference),
            }
    }

    fn forget_mesh(&mut self, reference: &AssetRef) {
        if let Some(c) = &mut self.radiance {
            c.forget_mesh(reference);
        }
        if let Some(p) = &mut self.parts {
            p.cache.forget_mesh(reference);
            p.scene.forget_mesh(reference);
        }
        self.pending.retain(|(r, _)| r != reference);
    }

    fn add_mesh(&mut self, reference: &AssetRef, mesh: &MeshData) -> Result<(), RenderError> {
        if let Some(c) = &mut self.radiance {
            c.add_mesh(reference, mesh)?;
        }
        match &mut self.parts {
            Some(p) => {
                p.cache.add_mesh(reference, mesh)?;
                p.scene.add_mesh(reference, mesh)
            }
            None => {
                self.pending.push((reference.clone(), mesh.clone()));
                Ok(())
            }
        }
    }

    /// Materials reach the cards through capture (the material programs themselves); the radiance
    /// cache's probes take their mean looks.
    fn add_material(&mut self, reference: &AssetRef, material: &Material) {
        if let Some(c) = &mut self.radiance {
            c.add_material(reference, material);
        }
        let look = crate::gi::material(material);
        if let Some(p) = &mut self.parts {
            p.cache.add_look(reference, look);
        }
        self.looks.insert(reference.clone(), look);
        self.lobes.insert(reference.clone(), LobeUse::of(material));
    }

    fn prepare(&mut self, frame: &GiFrame<'_>) -> Result<Option<Prepared>, RenderError> {
        let voxel = self.settings.clip.voxel;
        let sky = self.sky.or_else(|| frame.physical_sky());
        self.parts(frame.device, frame.compiler)?;
        // What ray queries will see is known before they can: the cards follow it beside the
        // radiance cache's update.
        let ahead = self.radiance.as_ref().and_then(|c| c.will_trace(frame));
        let (cache, parts) = (&mut self.radiance, &mut self.parts);
        let cards = ahead.as_ref().zip(parts.as_mut());
        let (update, ()) = concordia_core::wide::both(
            frame.world.draws.len(),
            || cache.as_mut().map(|c| c.prepare(frame, sky)).transpose(),
            || {
                if let Some((traced, parts)) = cards {
                    parts.cache.follow(frame.world, frame.kinds, traced);
                }
            },
        );
        let mut passes = Vec::new();
        let table = update?.map(|(updates, table)| {
            passes.extend(updates);
            table
        });
        // The radiance cache's view needs the cache; without it no view is drawn (black, as
        // Photon's views are under other GI).
        let gi_view = frame
            .view_mode
            .gi_view()
            .filter(|v| *v != GiView::RadianceCache || table.is_some());
        let rays = self.radiance.as_ref().and_then(RadianceCache::rays);
        let lobes = LobeUse::drawn(frame.world, &self.lobes);
        let parts = self.parts(frame.device, frame.compiler)?;
        parts.gather.set_cache(table);
        parts
            .reflect
            .iter_mut()
            .flatten()
            .for_each(|r| r.set_hit_cache(table));
        let eye = frame.camera.w_axis.truncate();
        // Ray queries leave the distance field to the debug views and the effects that read it.
        let hardware = parts.tracer.kind() == TracerKind::Hardware;
        let field = match hardware && gi_view.is_none() && frame.world.effects.is_empty() {
            true => Field::WithoutRays,
            false => Field::Always,
        };
        let sdf =
            parts
                .scene
                .prepare(frame.device, (frame.world, frame.kinds), eye, rays, field)?;
        let inputs = CardLightInputs {
            sun: GiSun::of(frame.world),
            lights: frame
                .world
                .punctual
                .iter()
                .map(GiLight::from_punctual)
                .collect(),
            sky,
            clip: parts.scene.clip_refs(),
            eye,
            rays: parts.scene.rays(),
            radiance: table,
            far: parts.scene.far_field(),
        };
        // Changes this frame relight the cards and restart the gathers now, not a frame late.
        if ahead.is_none() {
            let traced = parts.scene.traced(frame.world, frame.kinds);
            parts.cache.follow(frame.world, frame.kinds, &traced);
        }
        let light = parts
            .lighting
            .record(frame.device, &mut parts.cache, &inputs)?;
        parts.cache.set_lighting(light);
        if parts.cache.take_changed() {
            parts.gather.reset();
            parts.reflect.iter_mut().flatten().for_each(Gather::reset);
        }
        // A lobe no drawn material has skips its gather, which starts over when it returns.
        let traced = ReflectionLobe::ALL.map(|l| parts.reflect.is_some() && lobes.has(l));
        if let Some(reflect) = &mut parts.reflect {
            for (gather, on) in reflect.iter_mut().zip(traced) {
                if !on {
                    gather.reset();
                }
            }
        }
        if let (Some(screen), Some(scene)) = (frame.screen, parts.cache.trace_scene()) {
            let reflect = parts
                .reflect
                .iter_mut()
                .flatten()
                .zip(traced)
                .filter_map(|(g, on)| on.then_some(g));
            for gather in std::iter::once(&mut parts.gather).chain(reflect) {
                let work =
                    gather.record(frame.device, &screen, parts.tracer.as_ref(), &scene, voxel)?;
                parts.cache.add_gather(work);
            }
            if let Some(view) = gi_view {
                let pass = match &mut parts.view {
                    Some(p) => p,
                    None => parts
                        .view
                        .insert(ViewPass::new(frame.device, frame.compiler)?),
                };
                let work = pass.record(frame.device, &screen, &scene, voxel, view, table)?;
                parts.cache.set_view(work);
            }
        }
        passes.insert(0, ("gi.sdf", sdf));
        Ok(Some(Prepared {
            passes,
            params: None,
            screen_gi: parts.gather.target_index(),
            screen_reflection: parts.reflect.as_ref().map_or([None; 3], |r| {
                let mut each = r.each_ref().map(Gather::target_index);
                for (target, on) in each.iter_mut().zip(traced) {
                    *target = target.filter(|_| on);
                }
                each
            }),
            view: gi_view
                .and(parts.view.as_ref())
                .and_then(ViewPass::target_index),
            radiance: table,
        }))
    }

    fn ray_queries(&self) -> bool {
        self.parts
            .as_ref()
            .is_some_and(|p| p.tracer.kind() == TracerKind::Hardware)
    }

    /// The prepass's normals and view distances, and its lobes for per-closure reflections.
    fn needs(&self) -> ScreenInputs {
        ScreenInputs {
            depth: true,
            normals: true,
            lobes: true,
            hzb: false,
        }
    }

    fn photon_stats(&self) -> Option<crate::gi::PhotonStats> {
        self.parts.as_ref().map(|p| p.cache.report())
    }

    fn sdf_clipmap(
        &self,
    ) -> Option<(
        concordia_rhi::Buffer,
        concordia_sparx::interface::SdfClipmapInputs,
    )> {
        self.parts.as_ref().and_then(|p| p.scene.sparx_clipmap())
    }

    fn surface_cache(&mut self) -> Option<&mut SurfaceCache> {
        self.parts.as_mut().map(|p| &mut p.cache)
    }

    #[cfg(test)]
    fn screen_gi(&self) -> Option<(concordia_rhi::Texture, (u32, u32))> {
        self.parts.as_ref().and_then(|p| p.gather.target())
    }

    #[cfg(test)]
    fn screen_reflection(
        &self,
        lobe: ReflectionLobe,
    ) -> Option<(concordia_rhi::Texture, (u32, u32))> {
        self.parts
            .as_ref()
            .and_then(|p| p.reflect.as_ref())
            .and_then(|r| r[lobe.index() as usize].target())
    }
}

/// The reflections gathers, one per lobe.
fn reflect_gathers(
    device: &dyn Device,
    compiler: &dyn ShaderCompiler,
    settings: GatherSettings,
) -> Result<[Gather; 3], RenderError> {
    let [first, second, haze] =
        ReflectionLobe::ALL.map(|lobe| Gather::new(device, compiler, settings.for_lobe(lobe)));
    Ok([first?, second?, haze?])
}
