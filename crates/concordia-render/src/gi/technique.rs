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
}

/// One frame's GI work.
pub(crate) struct Prepared {
    /// Named passes for the frame graph, in order.
    pub passes: GiPasses,
    /// The parameter block's bindless index the forward pass samples (`None`: nothing to sample).
    pub params: Option<u32>,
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
}

/// The technique `gi` runs (`None` while off); the one place that matches on [`GiTechnique`].
pub(crate) fn technique_for(gi: &Gi) -> Option<Box<dyn Technique>> {
    match gi.technique {
        GiTechnique::off => None,
        GiTechnique::probes => Some(Box::new(ProbeTechnique::new(gi.settings))),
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

    /// Adds one named pass and no parameter block.
    struct OnePass;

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
            }))
        }
        fn ray_queries(&self) -> bool {
            false
        }
    }

    #[test]
    fn a_technique_plugs_in_without_renderer_changes() {
        let Some(device) = crate::test_gpu::device() else {
            return;
        };
        let toolchain =
            concordia_shaders::SlangToolchain::locate().expect("run `just slang-fetch`");
        let compiler = concordia_shaders::SlangcCompiler::new(toolchain);
        let mut renderer = crate::Renderer::new(device, Box::new(compiler)).unwrap();
        renderer.plug_gi_technique(Box::new(OnePass));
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
}
