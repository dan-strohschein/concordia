//! What a project's modules get from the renderer, the GPU and the machine's sound: everything a
//! build without the `render` feature leaves out (`no_graphics.rs` stands in for it).

use std::sync::Arc;

use concordia_anim::AnimModule;
use concordia_api::EngineModule;
use concordia_audio::{Backend, CpalDevice};
use concordia_cloth::{ClothModule, ClothSettings};
use concordia_input::InputModule;
use concordia_render::RenderModule;
use concordia_render::sparx::SparxTelemetry;
use concordia_rig::engine::RigModule;
use concordia_shaders::ShaderCompiler;
use concordia_sparx::engine::VfxModule;
use concordia_ui::UiModule;

use crate::error::AppError;
use crate::manifest::Manifest;
use crate::project::ProjectWith;
use crate::tools::{ProjectTools, Stage};

/// The project's shader compiler: injected, or the tools' once asked for.
#[derive(Clone, Default)]
pub(crate) struct CompilerSlot(std::sync::OnceLock<Option<Arc<dyn ShaderCompiler>>>);

impl std::fmt::Debug for CompilerSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = match self.0.get() {
            None => "unset",
            Some(None) => "none",
            Some(Some(_)) => "set",
        };
        f.write_str(state)
    }
}

/// The machine's sound output.
pub(crate) fn audio_device() -> Backend {
    Backend::Device(Arc::new(CpalDevice))
}

/// What the renderer adds to one engine's other modules, and the renderer itself.
pub(crate) struct Graphics {
    /// The renderer publishes particle counts that `vfx.stats` reads (both modules on).
    telemetry: Option<Arc<SparxTelemetry>>,
}

impl Graphics {
    pub(crate) fn new(manifest: &Manifest) -> Self {
        let both = manifest.vfx.is_some() && manifest.render.is_some();
        Self {
            telemetry: both.then(SparxTelemetry::new),
        }
    }

    /// Gameplay's `ScreenView` projects through the camera the renderer would pick.
    pub(crate) fn input(&self, input: InputModule) -> InputModule {
        input.with_lens(Arc::new(concordia_render::world_ui_lens))
    }

    /// World roots are seen through the renderer's camera.
    pub(crate) fn ui(&self, ui: UiModule) -> UiModule {
        ui.with_lens(Arc::new(concordia_render::world_ui_lens))
    }

    /// Kernels compile for the project's backend when the Slang toolchain is found (else
    /// `vfx.validate` generates without compiling, and says so).
    pub(crate) fn vfx<T: ProjectTools>(
        &self,
        project: &ProjectWith<T>,
        module: VfxModule,
    ) -> Result<VfxModule, AppError> {
        let module = match &self.telemetry {
            Some(t) => module.with_telemetry(t.clone()),
            None => module,
        };
        let backend = project.render_backend()?;
        Ok(match project.shader_compiler() {
            Some(compiler) => {
                module.with_compiler(concordia_render::sparx::vfx_compiler(compiler, backend))
            }
            None => {
                tracing::warn!(target: "concordia::vfx", "no shader compiler: vfx.validate generates kernels without compiling them");
                module
            }
        })
    }

    /// Garments solved where `settings` says, on the renderer's kind of device.
    pub(crate) fn cloth<T: ProjectTools>(
        &self,
        project: &ProjectWith<T>,
        settings: ClothSettings,
    ) -> Result<ClothModule, AppError> {
        let device: Option<concordia_rhi::DeviceFactory> = match settings.backend {
            concordia_cloth::BackendChoice::cpu => None,
            _ => {
                let backend = project.render_backend()?;
                Some(project.device_factory(backend))
            }
        };
        let cloth = concordia_cloth::ClothModule::new(settings, device);
        Ok(match project.shader_compiler() {
            Some(compiler) => cloth.with_shader_compiler(compiler),
            None => cloth,
        })
    }

    /// Appends the renderer and the modules that need one.
    pub(crate) fn render<T: ProjectTools>(
        &self,
        project: &ProjectWith<T>,
        anim: Option<&Arc<AnimModule>>,
        rig: Option<&Arc<RigModule>>,
        modules: &mut Vec<Arc<dyn EngineModule>>,
    ) -> Result<(), AppError> {
        let backend = project.render_backend()?;
        let device = project.device_factory(backend);
        let render = RenderModule::new(device.clone(), project.render_compiler());
        let render = match &self.telemetry {
            Some(t) => render.with_vfx_telemetry(Arc::clone(t)),
            None => render,
        };
        // Previews first: an `anim.preview` wins over the rig's authored pose.
        let render = match anim {
            Some(a) => render.with_pose_source(a.pose_source()),
            None => render,
        };
        let render = match rig {
            Some(r) => render
                .with_pose_source(r.pose_source())
                .with_rig_view_source(r.view_source()),
            None => render,
        };
        // 3D text is laid out with the UI's fonts and glyph atlas (M21 21.19).
        let text: Arc<dyn concordia_render_types::sprite::TextLayout> =
            Arc::new(concordia_ui::WorldText::new());
        let render = render.with_text_layout(text.clone());
        modules.push(Arc::new(
            render
                .with_closure_budget(project.closure_budget())
                .with_perf_mode(
                    project
                        .manifest
                        .render
                        .as_ref()
                        .is_some_and(|r| r.perf_mode),
                )
                .with_draw_replay(
                    project
                        .manifest
                        .render
                        .as_ref()
                        .is_some_and(|r| r.draw_replay),
                )
                .with_meshlets(project.manifest.render.as_ref().is_none_or(|r| r.meshlets))
                .with_culling(project.manifest.render.as_ref().is_none_or(|r| r.culling))
                .with_lod_threshold(
                    project
                        .manifest
                        .render
                        .as_ref()
                        .map_or(concordia_render::DEFAULT_LOD_THRESHOLD, |r| {
                            r.mesh_lod_threshold
                        }),
                )
                .with_min_object_pixels(
                    project
                        .manifest
                        .render
                        .as_ref()
                        .map_or(0.0, |r| r.min_object_pixels),
                )
                .with_temporal(project.manifest.render.as_ref().map_or_else(
                    Default::default,
                    |r| concordia_render::temporal::Temporal {
                        backend: r.temporal,
                        upscale: r.upscale,
                    },
                ))
                .with_shadows(
                    project
                        .manifest
                        .render
                        .as_ref()
                        .map_or_else(Default::default, |r| concordia_render::vsm::Shadows {
                            technique: r.shadows,
                            vsm: r.vsm,
                        }),
                )
                .with_gi(
                    project
                        .manifest
                        .render
                        .as_ref()
                        .map_or_else(Default::default, |r| concordia_render::gi::Gi {
                            technique: r.gi,
                            settings: r.probes,
                            tier: r.gi_tier,
                        }),
                )
                .with_fog(
                    project
                        .manifest
                        .render
                        .as_ref()
                        .map_or_else(Default::default, |r| r.fog),
                ),
        ));
        // The play world's applied user settings reach the renderer (M21 21.33).
        modules.push(Arc::new(crate::AppliedSettingsModule));
        let stage = Stage::Render {
            device: &device,
            text: &text,
        };
        project.tools.extend(project, stage, modules)
    }
}

impl<T: ProjectTools> ProjectWith<T> {
    /// The project's `[render] backend` (`auto` without one).
    pub fn backend_choice(&self) -> concordia_rhi_select::BackendChoice {
        self.manifest
            .render
            .as_ref()
            .map(|r| r.backend)
            .unwrap_or_default()
    }

    /// The GPU backend: `CONCORDIA_BACKEND`, then `[render] backend`, then the platform's.
    pub fn render_backend(&self) -> Result<concordia_rhi::Backend, AppError> {
        let env = std::env::var(concordia_rhi_select::BACKEND_ENV).ok();
        self.render_backend_with(env.as_deref())
    }

    /// [`ProjectWith::render_backend`] for a given `CONCORDIA_BACKEND` value.
    pub fn render_backend_with(
        &self,
        env: Option<&str>,
    ) -> Result<concordia_rhi::Backend, AppError> {
        Ok(concordia_rhi_select::choose(env, self.backend_choice())?)
    }

    /// [`ProjectWith`] whose modules compile shaders with `compiler` (a packaged game's
    /// `PrecompiledCompiler`), not the tools' (19.2).
    pub fn with_shader_compiler(mut self, compiler: Arc<dyn ShaderCompiler>) -> Self {
        self.compiler = CompilerSlot(Some(compiler).into());
        self
    }

    /// The shader compiler the renderer, cloth, `vfx` and the tools share: the injected one, else
    /// the tools' (`concordia-app`'s `slangc` behind the project DDC), asked for once.
    pub fn shader_compiler(&self) -> Option<Arc<dyn ShaderCompiler>> {
        self.compiler
            .0
            .get_or_init(|| self.tools.shader_compiler(self))
            .clone()
    }

    /// [`ProjectWith::shader_compiler`], or one that fails every compile saying why there is none.
    fn render_compiler(&self) -> Arc<dyn ShaderCompiler> {
        self.shader_compiler().unwrap_or_else(|| {
            Arc::new(concordia_shaders::UnavailableCompiler::new(
                "this build has no shader compiler: run `just slang-fetch` or set SLANG_DIR",
            ))
        })
    }

    /// [`ProjectWith`] with `mask`'s features hidden from the devices its modules open, whatever
    /// `CONCORDIA_CAPS_MASK` says (tests run each fallback path in one process; M9 9.10a2).
    pub fn with_caps_mask(mut self, mask: concordia_rhi::CapsMask) -> Self {
        self.caps_mask = Some(mask);
        self
    }

    /// Opens a headless device on `backend` with [`ProjectWith::caps_mask`] (or the environment's).
    fn device_factory(&self, backend: concordia_rhi::Backend) -> concordia_rhi::DeviceFactory {
        let mask = self.caps_mask;
        Arc::new(move || match &mask {
            Some(mask) => concordia_rhi_select::new_headless_masked(backend, mask),
            None => concordia_rhi_select::new_headless(backend),
        })
    }
}
