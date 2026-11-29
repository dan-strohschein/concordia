//! The GI technique seam (M9 9.0b2, ADR-0104 amended): what the renderer asks of diffuse GI, so a
//! technique plugs in without renderer changes. Probes are the first; Photon is the second (9.6).

use concordia_assets::{AssetRef, Material, MeshData};
use concordia_core::math::Mat4;
use concordia_reflect::Reflect;
use concordia_rhi::Device;
use concordia_shaders::ShaderCompiler;
use serde::{Deserialize, Serialize};

use super::gpu::GiPasses;
use super::probe_technique::ProbeTechnique;
use super::{Gi, GiSettings, GiTechnique};
use crate::{RenderError, RenderWorld};

/// The screen inputs a technique reads, so the renderer runs the passes that make them (9.0b4).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ScreenInputs {
    /// The camera prepass's depth.
    pub depth: bool,
    /// The prepass's normals and roughness (`forward_pass::PrepassNormals`).
    pub normals: bool,
    /// With the normals, the second closure's and the haze lobe's (`pipelines::PREPASS_LOBES`;
    /// M9 9.7c).
    pub lobes: bool,
    /// The hierarchical depth buffer.
    pub hzb: bool,
}

impl ScreenInputs {
    /// Whether any of them needs the camera prepass.
    pub(crate) fn prepass(self) -> bool {
        self.depth || self.normals || self.hzb
    }
}

/// What a frame gives GI.
#[derive(Clone, Copy)]
pub(crate) struct GiFrame<'a> {
    pub device: &'a dyn Device,
    pub compiler: &'a dyn ShaderCompiler,
    pub world: &'a RenderWorld,
    /// The camera's world transform.
    pub camera: &'a Mat4,
    /// The environment's SH9 and intensity, if any.
    pub sky: Option<([[f32; 3]; 9], f32)>,
    /// The camera prepass, when a technique reads it (M9 9.6a).
    pub screen: Option<crate::gi::photon::gather::GiScreen>,
}

/// One frame's GI work.
pub(crate) struct Prepared {
    /// Named passes for the frame graph, in order.
    pub passes: GiPasses,
    /// The parameter block's bindless index the forward pass samples (`None`: nothing to sample).
    pub params: Option<u32>,
    /// A screen-space irradiance texture (half resolution) the forward pass reads for diffuse GI
    /// instead (M9 9.6a).
    pub screen_gi: Option<u32>,
    /// Screen-space reflected-radiance textures (half resolution) the forward pass reads for
    /// specular instead of the environment (M9 9.7a), one per lobe in `ReflectionLobe::ALL`
    /// order (M9 9.7c); a lobe without one reads the first's.
    pub screen_reflection: [Option<u32>; 3],
}

/// A diffuse GI technique.
pub(crate) trait Technique: Send {
    /// Its name in `render.stats`.
    fn name(&self) -> &'static str;
    /// Takes new (validated) settings.
    fn configure(&mut self, settings: &GiSettings);
    /// Whether it has what it needs of mesh `reference`.
    fn holds_mesh(&self, reference: &AssetRef) -> bool;
    /// Takes a mesh.
    fn add_mesh(&mut self, reference: &AssetRef, mesh: &MeshData) -> Result<(), RenderError>;
    /// Takes a material.
    fn add_material(&mut self, reference: &AssetRef, material: &Material);
    /// This frame's passes and parameter block (`None`: nothing this frame).
    fn prepare(&mut self, frame: &GiFrame<'_>) -> Result<Option<Prepared>, RenderError>;
    /// Whether it traces with ray queries.
    fn ray_queries(&self) -> bool;
    /// The screen inputs it reads.
    fn needs(&self) -> ScreenInputs;
    /// Its surface cache's report (Photon; none for others).
    fn photon_stats(&self) -> Option<PhotonStats> {
        None
    }
    /// Its surface cache, whose cards the renderer captures each frame (M9 9.3b; none by default).
    fn surface_cache(&mut self) -> Option<&mut crate::gi::photon::surface_cache::SurfaceCache> {
        None
    }
    /// Its screen-space irradiance texture and size, if it keeps one (M9 9.6a; read back in tests).
    #[cfg(test)]
    fn screen_gi(&self) -> Option<(concordia_rhi::Texture, (u32, u32))> {
        None
    }
    /// Its reflections texture for `lobe` and size, if it keeps one (M9 9.7a; read back in tests).
    #[cfg(test)]
    fn screen_reflection(
        &self,
        _lobe: crate::gi::photon::gather::ReflectionLobe,
    ) -> Option<(concordia_rhi::Texture, (u32, u32))> {
        None
    }
}

/// The technique `gi` runs (`None` while off); the one place that matches on [`GiTechnique`].
pub(crate) fn technique_for(gi: &Gi) -> Option<Box<dyn Technique>> {
    match gi.technique {
        GiTechnique::off => None,
        GiTechnique::probes => Some(Box::new(ProbeTechnique::new(gi.settings))),
        GiTechnique::photon => Some(Box::new(
            crate::gi::photon::technique::PhotonTechnique::new(Default::default()),
        )),
    }
}

/// What GI did last frame (`render.stats` `gi`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub struct GiStats {
    /// The technique that ran (`off` when none did).
    pub technique: String,
    /// Whether it traced with ray queries (else the software BVH).
    pub ray_queries: bool,
    /// The passes it added to the frame graph, in order.
    pub passes: Vec<String>,
    /// Photon's surface cache, when Photon ran (M9 9.9a).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub photon: Option<PhotonStats>,
}

/// Photon's surface cache as an agent sees it (`render.stats` `gi.photon`; M9 9.9a).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, Reflect)]
pub struct PhotonStats {
    /// Cards with atlas space.
    pub cards: u32,
    /// Of those, cards captured.
    pub captured: u32,
    /// Cards lit last frame.
    pub lit: u32,
    /// Atlas texels in use.
    pub atlas_used: u64,
    /// The atlas's texels.
    pub atlas_texels: u64,
    /// Frames since the longest-waiting captured card was lit.
    pub update_lag: u64,
    /// Entities whose cards found no atlas space (their GI hits read black).
    pub missing: Vec<String>,
    /// Entities with a card unlit for over `STALE_FRAMES` (its light lags changes).
    pub stale: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gi::{Gi, GiTechnique};

    #[test]
    fn gi_technique_factory_maps_each_setting() {
        let off = Gi::default();
        assert!(technique_for(&off).is_none(), "off runs nothing");
        let probes = Gi {
            technique: GiTechnique::probes,
            ..Gi::default()
        };
        let made = technique_for(&probes).expect("probes run a technique");
        assert_eq!(made.name(), "probes");
    }

    /// Adds one named pass and no parameter block, reading `needs` from the screen.
    #[derive(Default)]
    struct OnePass {
        needs: ScreenInputs,
    }

    impl Technique for OnePass {
        fn name(&self) -> &'static str {
            "test"
        }
        fn configure(&mut self, _: &crate::gi::GiSettings) {}
        fn holds_mesh(&self, _: &AssetRef) -> bool {
            true
        }
        fn add_mesh(&mut self, _: &AssetRef, _: &MeshData) -> Result<(), RenderError> {
            Ok(())
        }
        fn add_material(&mut self, _: &AssetRef, _: &Material) {}
        fn prepare(&mut self, _: &GiFrame<'_>) -> Result<Option<Prepared>, RenderError> {
            Ok(Some(Prepared {
                passes: vec![("gi.test", Vec::new())],
                params: None,
                screen_gi: None,
                screen_reflection: [None; 3],
            }))
        }
        fn ray_queries(&self) -> bool {
            false
        }
        fn needs(&self) -> ScreenInputs {
            self.needs
        }
    }

    /// A renderer running `technique` (no GI when `None`), or `None` without a device.
    fn renderer_with(technique: Option<OnePass>) -> Option<crate::Renderer> {
        let device = crate::test_gpu::device()?;
        let toolchain =
            concordia_shaders::SlangToolchain::locate().expect("run `just slang-fetch`");
        let compiler = concordia_shaders::SlangcCompiler::new(toolchain);
        let mut renderer = crate::Renderer::new(device, Box::new(compiler)).unwrap();
        if let Some(t) = technique {
            renderer.plug_gi_technique(Box::new(t));
        }
        Some(renderer)
    }

    /// One 16 × 16 frame of an empty world; returns the frame graph's passes.
    fn passes(renderer: &mut crate::Renderer) -> Vec<String> {
        let request = crate::RenderRequest {
            camera: None,
            view: Some(crate::View {
                eye: concordia_core::math::Vec3::new(0.0, 1.0, 4.0),
                target: concordia_core::math::Vec3::ZERO,
                projection: Default::default(),
            }),
            width: 16,
            height: 16,
            overlays: None,
            view_mode: crate::ViewMode::default(),
            debug: Vec::new(),
            ui: Default::default(),
        };
        let mut assets = crate::MemoryAssets::default();
        renderer
            .render(&crate::RenderWorld::default(), &mut assets, &request)
            .unwrap();
        renderer.stats().passes
    }

    #[test]
    fn a_technique_plugs_in_without_renderer_changes() {
        let Some(mut renderer) = renderer_with(Some(OnePass::default())) else {
            return;
        };
        let _ = passes(&mut renderer);
        let stats = renderer.stats();
        assert!(
            stats.passes.iter().any(|p| p == "gi.test"),
            "the frame graph ran the technique's pass: {:?}",
            stats.passes
        );
        assert_eq!(stats.gi.technique, "test");
        assert_eq!(stats.gi.passes, ["gi.test"]);
        assert!(!stats.gi.ray_queries);
    }

    /// M9 9.0b4: a technique reading normals gets the prepass without virtual shadow maps.
    #[test]
    fn prepass_runs_without_vsm_when_the_technique_asks() {
        let normals = ScreenInputs {
            depth: true,
            normals: true,
            lobes: false,
            hzb: false,
        };
        let Some(mut renderer) = renderer_with(Some(OnePass { needs: normals })) else {
            return;
        };
        let names = passes(&mut renderer);
        assert!(names.iter().any(|p| p == "forward.prepass"), "{names:?}");
        let at = |n: &str| names.iter().position(|p| p == n);
        assert!(
            at("forward.prepass") < at("gi.test"),
            "the prepass runs before GI: {names:?}"
        );
    }

    #[test]
    fn no_prepass_when_nothing_asks() {
        for technique in [None, Some(OnePass::default())] {
            let Some(mut renderer) = renderer_with(technique) else {
                return;
            };
            let names = passes(&mut renderer);
            assert!(
                !names.iter().any(|p| p.starts_with("forward.prepass")),
                "{names:?}"
            );
        }
    }
}
