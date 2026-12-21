//! A loaded project and the engine modules it uses.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use concordia_anim::AnimModule;
use concordia_api::EngineModule;
use concordia_assets::{AssetsModule, Importer};
use concordia_audio::{AudioModule, AudioSettings, Backend, CpalDevice, read_buses};
use concordia_evolve::{EVOLVE_LOCK, Lockfile, PluginId};
use concordia_import_fbx::FbxImporter;
use concordia_import_gltf::GltfImporter;
use concordia_import_godot::map::GodotFormat;
use concordia_import_model::OutlineReader;
use concordia_import_obj::ObjImporter;
use concordia_import_unreal::UnrealFormat;
use concordia_input::{InputMap, InputModule};
use concordia_interchange::{ImportModule, IxFormat};
use concordia_nav::NavModule;
use concordia_physics::PhysicsModule;
use concordia_render::{ClosureBudget, RenderModule};
use concordia_replay::ReplayModule;
use concordia_scripting::{ScriptEntry, ScriptKind, ScriptsConfig, ScriptsModule};
use concordia_studio::StudioModule;
use concordia_terra_crowd::CrowdModule;

use crate::error::AppError;
use crate::manifest::{
    AudioBackendChoice, Manifest, RenderSection, ScriptModuleKind, ScriptsSection,
};

/// A project root and its parsed manifest.
#[derive(Debug, Clone)]
pub struct Project {
    /// Project root.
    pub root: PathBuf,
    /// `concordia.toml` (defaults if the file is absent).
    pub manifest: Manifest,
    /// Features hidden from the devices the modules open (`None`: `CONCORDIA_CAPS_MASK`'s).
    pub caps_mask: Option<concordia_rhi::CapsMask>,
    /// Whether `[assets]` watches the project's files (`concordia run`, headless and MCP engines;
    /// off by default, so tests and one-shot commands open no watcher).
    pub watch_files: bool,
    /// Rust rig units the project's app registers on `[rig]` (R5).
    rig_units: RigUnits,
}

/// Custom rig units for `[rig]`'s module (cloned into each engine's module).
#[derive(Clone, Default)]
struct RigUnits(Vec<concordia_rig::unit::CustomUnit>);

impl std::fmt::Debug for RigUnits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list()
            .entries(self.0.iter().map(concordia_rig::unit::CustomUnit::name))
            .finish()
    }
}

/// How long the file watcher waits for a burst of writes (an editor's save) to settle.
pub const WATCH_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(150);

/// `concordia-platform`'s watcher as the asset database's change source.
struct PlatformChanges(concordia_platform::FileWatcher);

impl concordia_assets::FileChanges for PlatformChanges {
    fn drain(&mut self) -> Vec<PathBuf> {
        self.0.try_iter().map(|c| c.path).collect()
    }
}

/// The asset database's watcher: the project root, debounced, without build output or the DDC.
fn watch_project() -> concordia_assets::WatchFactory {
    Arc::new(|root: &Path| {
        concordia_platform::FileWatcher::new(
            root,
            WATCH_DEBOUNCE,
            &concordia_platform::FileWatcher::DEFAULT_IGNORES,
        )
        .map(|w| Box::new(PlatformChanges(w)) as Box<dyn concordia_assets::FileChanges>)
        .map_err(|e| e.to_string())
    })
}

/// The model importers every project registers (glTF, FBX, OBJ), beside the built-in image and material ones.
pub fn model_importers() -> Vec<Arc<dyn Importer>> {
    vec![
        Arc::new(GltfImporter),
        Arc::new(FbxImporter),
        Arc::new(ObjImporter),
    ]
}

/// Every importer `[assets]` registers beside the built-in ones: models, audio and UI.
pub fn asset_importers() -> Vec<Arc<dyn Importer>> {
    model_importers()
        .into_iter()
        .chain(concordia_audio::importers())
        .chain(concordia_ui::importers())
        .collect()
}

/// The source formats `import.*` and `concordia import` read beside the built-in interchange
/// document: Godot (M5 5.4) and Unreal bundles (M5 5.11), with the model importers reading
/// their models.
pub fn import_formats() -> Vec<Arc<dyn IxFormat>> {
    let outlines: Vec<Arc<dyn OutlineReader>> = vec![
        Arc::new(GltfImporter),
        Arc::new(FbxImporter),
        Arc::new(ObjImporter),
    ];
    let mut formats: Vec<Arc<dyn IxFormat>> = Vec::new();
    match GodotFormat::new(outlines.clone()) {
        Ok(godot) => formats.push(Arc::new(godot)),
        Err(e) => tracing::error!("the godot import format is unavailable: {e}"),
    }
    formats.push(Arc::new(UnrealFormat::new(outlines)));
    formats
}

/// Where the engine runs: decides the audio output for `[audio] backend = "auto"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Playback {
    /// Headless (MCP, CLI, tests, CI, the editor): audio mixes offline.
    #[default]
    Headless,
    /// `concordia run`: audio plays on the default device.
    Windowed,
}

impl Project {
    /// Loads `root/concordia.toml`; a missing file means every default.
    pub fn load(root: &Path) -> Result<Self, AppError> {
        let path = root.join("concordia.toml");
        let manifest = match std::fs::read_to_string(&path) {
            Ok(text) => parse(&text, &path)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Manifest::default(),
            Err(e) => return Err(manifest_error(&path, e.to_string())),
        };
        if let Some(map) = &manifest.input.map {
            inside(map).map_err(|m| manifest_error(&path, format!("[input] map: {m}")))?;
        }
        if let Some(studio) = &manifest.studio {
            inside(&studio.dir).map_err(|m| manifest_error(&path, format!("[studio] dir: {m}")))?;
        }
        if let Some(scripts) = &manifest.scripts {
            check_scripts(scripts).map_err(|m| manifest_error(&path, m))?;
        }
        if let Some(physics) = &manifest.physics {
            physics.check().map_err(|m| manifest_error(&path, m))?;
        }
        if let Some(net) = &manifest.net {
            net.check()
                .map_err(|e| manifest_error(&path, e.to_string()))?;
        }
        if let Some(render) = &manifest.render {
            closure_budget(render).map_err(|m| manifest_error(&path, m))?;
        }
        debris_burst(&manifest).map_err(|m| manifest_error(&path, m))?;
        rig_needs(&manifest).map_err(|m| manifest_error(&path, m))?;
        Ok(Self {
            root: root.to_path_buf(),
            manifest,
            caps_mask: None,
            watch_files: false,
            rig_units: RigUnits::default(),
        })
    }

    /// Engine settings for this project: its modules, `[sim]` rate and seed, `[journal]` sync.
    pub fn engine_config(&self) -> Result<concordia_api::EngineConfig, AppError> {
        self.engine_config_for(Playback::Headless)
    }

    /// [`Project::engine_config`] for `playback` (`concordia run` passes `Windowed`).
    pub fn engine_config_for(
        &self,
        playback: Playback,
    ) -> Result<concordia_api::EngineConfig, AppError> {
        let sim = &self.manifest.sim;
        let mut config = concordia_api::EngineConfig::new(&self.root);
        config.project_name = Some(self.manifest.project.name.clone());
        config.sim_rate = concordia_core::time::TickRate::from_hz(sim.rate_hz).map_err(|e| {
            manifest_error(
                &self.root.join("concordia.toml"),
                format!("[sim] rate_hz: {e}"),
            )
        })?;
        config.sim_seed = sim.seed;
        config.journal.sync = self.manifest.journal.sync;
        config.modules = self.modules_for(playback)?;
        config.known_plugins = self.known_plugins()?;
        Ok(config)
    }

    /// The plugin ids the project knows: `[plugins]` (enabled or not) and `evolve.lock`.
    pub fn known_plugins(&self) -> Result<BTreeSet<PluginId>, AppError> {
        let mut ids: BTreeSet<PluginId> = self
            .manifest
            .plugins
            .iter()
            .flat_map(|plugins| plugins.keys().cloned())
            .collect();
        let path = self.root.join(EVOLVE_LOCK);
        let file_error = |message: String| AppError::File {
            path: path.clone(),
            message,
        };
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                let lock = Lockfile::parse(&text).map_err(|e| file_error(e.to_string()))?;
                ids.extend(lock.entries().map(|entry| entry.id.clone()));
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(file_error(e.to_string())),
        }
        Ok(ids)
    }

    /// The input map the manifest names (empty if none).
    pub fn input_map(&self) -> Result<InputMap, AppError> {
        let Some(rel) = &self.manifest.input.map else {
            return Ok(InputMap::default());
        };
        let path = self.root.join(rel);
        let file_error = |message: String| AppError::File {
            path: path.clone(),
            message,
        };
        let text = std::fs::read_to_string(&path).map_err(|e| file_error(e.to_string()))?;
        InputMap::parse(&text).map_err(|e| file_error(e.to_string()))
    }

    /// The map play reads: the project's, plus the engine's built-in UI actions it lacks when
    /// `[ui]` is on (M21 21.41, ADR-0456: widgets take input with no project mapping, as Slate
    /// and Godot's Controls do; an imported Godot map has no `ui_pointer` or `ui_click`).
    pub fn play_input_map(&self) -> Result<InputMap, AppError> {
        let map = self.input_map()?;
        Ok(match self.manifest.ui {
            Some(_) => map.with_engine_ui_actions(),
            None => map,
        })
    }

    /// The main scene camera's EV100: the default reference exposure for imported emission.
    pub fn main_camera_ev100(&self) -> Option<f32> {
        let main = self.manifest.scene.main.as_ref()?;
        let path = self.root.join(main);
        let text = std::fs::read_to_string(&path).ok()?;
        let cameras: Vec<(_, concordia_render::Camera)> = match concordia_scene::read_components(
            &text, "Camera",
        ) {
            Ok(cameras) => cameras,
            Err(e) => {
                tracing::warn!(target: "concordia::app", path = %path.display(), error = %e, "can't read the main scene's cameras");
                return None;
            }
        };
        let chosen = concordia_render_types::pick_camera(
            cameras.iter().map(|(id, c)| (*id, c.priority)),
            None,
        )?;
        cameras
            .iter()
            .find(|(id, _)| *id == chosen)
            .map(|(_, c)| c.exposure_ev100)
    }

    /// The project's closure budget (`[render] closure_budget`; None: the platform's).
    pub fn closure_budget(&self) -> Option<ClosureBudget> {
        self.manifest
            .render
            .as_ref()
            .and_then(|r| closure_budget(r).ok().flatten())
    }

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

    /// [`Project::render_backend`] for a given `CONCORDIA_BACKEND` value.
    pub fn render_backend_with(
        &self,
        env: Option<&str>,
    ) -> Result<concordia_rhi::Backend, AppError> {
        Ok(concordia_rhi_select::choose(env, self.backend_choice())?)
    }

    /// [`Project`] watching its files (`true`) or not: re-imports, and the reloads they drive,
    /// follow edits without `asset.import`.
    pub fn with_file_watching(mut self, watch: bool) -> Self {
        self.watch_files = watch;
        self
    }

    /// [`Project`] whose `[rig]` module registers `units` (a project's own Rust units, R5); a
    /// name registered twice fails when the modules are built.
    pub fn with_rig_units(
        mut self,
        units: impl IntoIterator<Item = concordia_rig::unit::CustomUnit>,
    ) -> Self {
        self.rig_units.0.extend(units);
        self
    }

    /// [`Project`] with `mask`'s features hidden from the devices its modules open, whatever
    /// `CONCORDIA_CAPS_MASK` says (tests run each fallback path in one process; M9 9.10a2).
    pub fn with_caps_mask(mut self, mask: concordia_rhi::CapsMask) -> Self {
        self.caps_mask = Some(mask);
        self
    }

    /// Opens a headless device on `backend` with [`Project::caps_mask`] (or the environment's).
    fn device_factory(&self, backend: concordia_rhi::Backend) -> concordia_rhi::DeviceFactory {
        let mask = self.caps_mask;
        Arc::new(move || match &mask {
            Some(mask) => concordia_rhi_select::new_headless_masked(backend, mask),
            None => concordia_rhi_select::new_headless(backend),
        })
    }

    /// `[rig]`'s module with the project's own units ([`Project::with_rig_units`]).
    /// Where `[saves]` keeps the player's data (M21 21.26).
    pub fn user_folder(
        &self,
        saves: &crate::SavesSection,
    ) -> Result<concordia_save::UserFolder, AppError> {
        match saves.location {
            crate::SaveLocation::Project => Ok(concordia_save::UserFolder::dev(&self.root)),
            crate::SaveLocation::User => {
                let id = saves
                    .game_id
                    .as_deref()
                    .unwrap_or(&self.manifest.project.name);
                let env = concordia_save::PlatformEnv::current();
                concordia_save::UserFolder::for_game(id, &env).map_err(|e| AppError::Manifest {
                    path: self.root.join("concordia.toml"),
                    message: format!("[saves]: {e}; set [saves] game_id"),
                })
            }
        }
    }

    fn rig_module(&self) -> Result<concordia_rig::engine::RigModule, AppError> {
        concordia_rig::engine::RigModule::new()
            .with_units(self.rig_units.0.iter().cloned())
            .map_err(|e| manifest_error(&self.root.join("concordia.toml"), format!("[rig]: {e}")))
    }

    /// Files whose importers come with a module that is off (`[vfx]`, `[anim]`) are refused
    /// naming that module.
    fn gate_off_module_importers(&self, assets: AssetsModule) -> AssetsModule {
        let assets = match self.manifest.vfx {
            Some(_) => assets,
            None => assets.with_gated_importers("[vfx]", &concordia_sparx::engine::importers()),
        };
        match self.manifest.anim {
            Some(_) => assets,
            None => assets.with_gated_importers("[anim]", &concordia_anim::importers()),
        }
    }

    /// With `[render]`, Slang materials compile on import for the project's backend when the
    /// Slang toolchain is found (M21 21.14a); otherwise they are checked without compiling.
    fn slang_materials(&self, assets: AssetsModule) -> Result<AssetsModule, AppError> {
        if self.manifest.render.is_none() {
            return Ok(assets);
        }
        Ok(
            match concordia_render::slang_material_compiler(&self.root, self.render_backend()?) {
                Ok(compile) => assets.with_importer(Arc::new(
                    concordia_assets::MaterialImporter::with_compile(compile),
                )),
                Err(e) => {
                    tracing::warn!(target: "concordia::assets", error = %e, "no Slang toolchain: Slang materials are checked without compiling");
                    assets
                }
            },
        )
    }

    /// The `vfx` module: kernels compile for the project's backend when the Slang toolchain is
    /// found (else `vfx.validate` generates without compiling, and says so), and the SDF
    /// clipmap's interfaces are available only with Photon's GI.
    fn vfx_module(
        &self,
        settings: concordia_sparx::engine::VfxSettings,
        telemetry: Option<Arc<concordia_render::sparx::SparxTelemetry>>,
    ) -> Result<concordia_sparx::engine::VfxModule, AppError> {
        let photon = self
            .manifest
            .render
            .as_ref()
            .is_some_and(|r| r.gi == concordia_render::gi::GiTechnique::photon);
        let provided = photon
            .then_some(concordia_sparx::interface::Requirement::SdfClipmap)
            .into_iter()
            .collect();
        let module = concordia_sparx::engine::VfxModule::new(settings).with_requirements(&provided);
        let module = match telemetry {
            Some(t) => module.with_telemetry(t),
            None => module,
        };
        let backend = self.render_backend()?;
        Ok(
            match concordia_render::sparx::vfx_compiler(&self.root, backend) {
                Ok(compiler) => module.with_compiler(compiler),
                Err(e) => {
                    tracing::warn!(target: "concordia::vfx", error = %e, "no Slang toolchain: vfx.validate generates kernels without compiling them");
                    module
                }
            },
        )
    }

    /// Engine modules after the core module, in order (only those the manifest configures).
    pub fn modules(&self) -> Result<Vec<Arc<dyn EngineModule>>, AppError> {
        self.modules_for(Playback::Headless)
    }

    /// [`Project::modules`] for `playback`.
    pub fn modules_for(&self, playback: Playback) -> Result<Vec<Arc<dyn EngineModule>>, AppError> {
        let mut modules: Vec<Arc<dyn EngineModule>> = Vec::new();
        if let Some(net) = &self.manifest.net {
            // First, so `net.receive` opens each tick's PrePhysics phase (M22 22.2c).
            let net = concordia_net_engine::NetModule::new(net.clone())
                .map_err(|e| manifest_error(&self.root.join("concordia.toml"), e.to_string()))?;
            modules.push(Arc::new(net));
        }
        // The renderer publishes particle counts that `vfx.stats` reads (both modules on).
        let vfx_telemetry = (self.manifest.vfx.is_some() && self.manifest.render.is_some())
            .then(concordia_render::sparx::SparxTelemetry::new);
        if self.manifest.input.map.is_some() || self.manifest.ui.is_some() {
            // Gameplay's `ScreenView` projects through the camera the renderer would pick.
            let input = InputModule::new(self.play_input_map()?)
                .with_lens(Arc::new(concordia_render::world_ui_lens));
            modules.push(Arc::new(input));
        }
        if let Some(physics) = &self.manifest.physics {
            modules.push(Arc::new(PhysicsModule::new(physics.settings())));
        }
        if let Some(nav) = &self.manifest.nav {
            let module = NavModule::with_plans_per_tick(nav.plans_per_tick)
                .with_rebuild_tiles_per_tick(nav.rebuild_tiles_per_tick);
            modules.push(Arc::new(module));
            modules.push(Arc::new(CrowdModule::new()));
        }
        // Built first: `[assets]` takes its importer and the renderer its edit-world pose source.
        let rig = match self.manifest.rig {
            Some(_) => Some(Arc::new(self.rig_module()?)),
            None => None,
        };
        if self.manifest.assets.is_some() {
            let vfx = self
                .manifest
                .vfx
                .is_some()
                .then(concordia_sparx::engine::importers)
                .unwrap_or_default();
            // With `[rig]`, clips naming a rig bake through it at import (12.11, R7).
            let anim: Vec<Arc<dyn Importer>> = match (&self.manifest.anim, &rig) {
                (None, _) => Vec::new(),
                (Some(_), None) => concordia_anim::importers(),
                (Some(_), Some(r)) => vec![Arc::new(concordia_anim::ClipImporter::with_baker(
                    r.clip_baker(),
                ))],
            };
            let rig_importer = rig.as_ref().map(|r| r.importer());
            let assets = asset_importers()
                .into_iter()
                .chain(vfx)
                .chain(anim)
                .chain(rig_importer)
                .fold(AssetsModule::new(&self.root), AssetsModule::with_importer);
            let assets = self.gate_off_module_importers(assets);
            let assets = self.slang_materials(assets)?;
            // Imported emission converts at the main camera's exposure unless a sidecar says
            // otherwise (ADR-0102).
            let assets = match self.watch_files {
                true => assets.with_watch(watch_project()),
                false => assets,
            };
            let assets = match self.main_camera_ev100() {
                Some(ev) => {
                    assets.with_setting_default("emissive_reference_ev100", serde_json::json!(ev))
                }
                None => assets,
            };
            modules.push(Arc::new(assets));
            // Imported scripts get full translation units (ADR-0123), and the translate tools.
            modules.push(Arc::new(
                import_formats()
                    .into_iter()
                    .fold(ImportModule::new(), ImportModule::with_format)
                    .with_settings(self.manifest.import.clone().unwrap_or_default())
                    .with_units(Arc::new(concordia_translate::unit::TranslateUnits)),
            ));
            modules.push(Arc::new(concordia_translate::TranslateModule::new()));
        }
        // Keyframe previews of control clips are posed through the rig module.
        let anim = self.manifest.anim.is_some().then(|| {
            Arc::new(match &rig {
                Some(r) => AnimModule::new().with_clip_rig(r.clip_rig()),
                None => AnimModule::new(),
            })
        });
        if let Some(anim) = &anim {
            modules.push(anim.clone());
        }
        // After anim: rigs solve the poses anim samples, from the skeletons it loads.
        if let Some(rig) = &rig {
            modules.push(rig.clone());
        }
        if let Some(ai) = &self.manifest.ai {
            let config = concordia_ai::AiConfig {
                agents_per_tick: ai.agents_per_tick.get(),
                ..Default::default()
            };
            modules.push(Arc::new(concordia_ai::AiModule::new(config)));
        }
        if self.manifest.audio.is_some() {
            modules.push(Arc::new(self.audio_module(playback)?));
        }
        if let Some(vfx) = &self.manifest.vfx {
            modules.push(Arc::new(self.vfx_module(*vfx, vfx_telemetry.clone())?));
        }
        if self.manifest.ui.is_some() {
            let ui = concordia_ui::UiModule::new();
            // With a renderer, world roots are seen through its camera (they take input).
            let ui = match self.manifest.render {
                Some(_) => ui.with_lens(Arc::new(concordia_render::world_ui_lens)),
                None => ui,
            };
            modules.push(Arc::new(ui));
        }
        if self.manifest.render.is_some() {
            let backend = self.render_backend()?;
            let device = self.device_factory(backend);
            let render = match &vfx_telemetry {
                Some(t) => RenderModule::new(device.clone()).with_vfx_telemetry(Arc::clone(t)),
                None => RenderModule::new(device.clone()),
            };
            // Previews first: an `anim.preview` wins over the rig's authored pose.
            let render = match &anim {
                Some(a) => render.with_pose_source(a.pose_source()),
                None => render,
            };
            let render = match &rig {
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
                    .with_closure_budget(self.closure_budget())
                    .with_perf_mode(self.manifest.render.as_ref().is_some_and(|r| r.perf_mode))
                    .with_draw_replay(self.manifest.render.as_ref().is_some_and(|r| r.draw_replay))
                    .with_meshlets(self.manifest.render.as_ref().is_none_or(|r| r.meshlets))
                    .with_culling(self.manifest.render.as_ref().is_none_or(|r| r.culling))
                    .with_lod_threshold(
                        self.manifest
                            .render
                            .as_ref()
                            .map_or(concordia_render::DEFAULT_LOD_THRESHOLD, |r| {
                                r.mesh_lod_threshold
                            }),
                    )
                    .with_temporal(self.manifest.render.as_ref().map_or_else(
                        Default::default,
                        |r| concordia_render::temporal::Temporal {
                            backend: r.temporal,
                            upscale: r.upscale,
                        },
                    ))
                    .with_shadows(self.manifest.render.as_ref().map_or_else(
                        Default::default,
                        |r| concordia_render::vsm::Shadows {
                            technique: r.shadows,
                            vsm: r.vsm,
                        },
                    ))
                    .with_gi(
                        self.manifest
                            .render
                            .as_ref()
                            .map_or_else(Default::default, |r| concordia_render::gi::Gi {
                                technique: r.gi,
                                settings: r.probes,
                                tier: r.gi_tier,
                            }),
                    )
                    .with_fog(
                        self.manifest
                            .render
                            .as_ref()
                            .map_or_else(Default::default, |r| r.fog),
                    ),
            ));
            // The play world's applied user settings reach the renderer (M21 21.33).
            modules.push(Arc::new(crate::AppliedSettingsModule));
            // Reference renders with the path tracer (ADR-0090, ADR-0101): GPU by default.
            modules.push(Arc::new(
                concordia_pathtrace::PathTraceModule::new(Some(device)).with_text_layout(text),
            ));
        }
        if let Some(studio) = &self.manifest.studio {
            modules.push(Arc::new(StudioModule::new(&self.root, &studio.dir)));
        }
        if let Some(gen_config) = &self.manifest.generators {
            modules.push(Arc::new(concordia_gen::GenModule::new(gen_config)));
        }
        if self.manifest.fracture.is_some() {
            modules.push(Arc::new(concordia_fracture::FractureModule));
        }
        if let Some(cloth) = &self.manifest.cloth {
            let settings = concordia_cloth::ClothSettings {
                backend: cloth.backend,
                simulate: cloth.simulate,
            };
            let device: Option<concordia_rhi::DeviceFactory> = match cloth.backend {
                concordia_cloth::BackendChoice::cpu => None,
                _ => {
                    let backend = self.render_backend()?;
                    Some(self.device_factory(backend))
                }
            };
            modules.push(Arc::new(concordia_cloth::ClothModule::new(
                settings, device,
            )));
        }
        if let Some(d) = &self.manifest.destruction {
            modules.push(Arc::new(concordia_destruction::DestructionModule::new(
                concordia_destruction::DestructionSettings {
                    breaks_per_tick: d.breaks_per_tick.get(),
                    max_debris: d.max_debris,
                    debris_lifetime: d.debris_lifetime.max(0.0),
                    min_debris_volume: d.min_debris_volume.max(0.0),
                    debris_burst: d.debris_burst.as_ref().map(|b| {
                        concordia_destruction::DebrisBurst {
                            effect: b.effect.clone(),
                            emitter: b.emitter.clone(),
                            particles_per_piece: b.particles_per_piece,
                            max_particles: b.max_particles,
                            lifetime: b.lifetime,
                            inherit_motion: b.inherit_motion,
                        }
                    }),
                    break_burst: d.break_burst.as_ref().map(|b| {
                        concordia_destruction::BreakBurst {
                            effect: b.effect.clone(),
                            emitter: b.emitter.clone(),
                            particles_per_square_metre: b.particles_per_square_metre,
                            max_particles: b.max_particles,
                            lifetime: b.lifetime,
                            inherit_motion: b.inherit_motion,
                        }
                    }),
                },
            )));
        }
        if let Some(saves) = &self.manifest.saves {
            let store = concordia_save::SaveStore::new(self.user_folder(saves)?);
            // Script captures and the GPU's name for machine facts (M21 21.58).
            modules.push(Arc::new(crate::ReportsModule::new(store.clone())));
            modules.push(Arc::new(concordia_save::SavesModule::new(store)));
        }
        if self.manifest.replay.is_some() {
            modules.push(Arc::new(
                ReplayModule::new().with_factory(Arc::new(other_engine)),
            ));
        }
        if let Some(scripts) = &self.manifest.scripts {
            // Last, so script components may refer to every other module's types.
            modules.push(Arc::new(ScriptsModule::new(self.scripts_config(scripts))));
        }
        if self.manifest.plugins.is_some() {
            // After every module, so plugin types may refer to any engine type (ADR-0143).
            modules.push(Arc::new(self.plugins_module()?));
        }
        Ok(modules)
    }

    /// The `[plugins]` module with this build's plugin hosts and its first-party plugins linked.
    fn plugins_module(&self) -> Result<concordia_evolve::PluginsModule, AppError> {
        let concordia = self.root.join(".concordia");
        let native = concordia_evolve::NativeHost::new(concordia.join("plugins/native"));
        let native = crate::link_first_party(native)?;
        let wasm = concordia_script_wasm::WasmPluginHost::new(Some(concordia.join("ddc")));
        Ok(concordia_evolve::PluginsModule::new(&self.root)
            .with_host(Arc::new(native))
            .with_host(Arc::new(wasm))
            .with_host(Arc::new(concordia_evolve::ProcessHost))
            .with_first_party(crate::first_party().map_err(crate::FirstPartyError::from)?))
    }

    /// `[audio]`'s settings for `playback` (none without the section): the voice pool, the bus
    /// layout file (read and validated) and the backend.
    pub fn audio_settings(&self, playback: Playback) -> Result<Option<AudioSettings>, AppError> {
        let Some(audio) = &self.manifest.audio else {
            return Ok(None);
        };
        let manifest = self.root.join("concordia.toml");
        let voices = usize::from(audio.voices);
        let voices = std::num::NonZeroUsize::new(voices)
            .filter(|v| v.get() <= concordia_audio::MAX_VOICES)
            .ok_or_else(|| {
                manifest_error(
                    &manifest,
                    format!("[audio] voices: {voices} must be 1..=256"),
                )
            })?;
        let buses = match &audio.buses {
            None => concordia_audio::BusLayout::default(),
            Some(rel) => {
                inside(rel)
                    .map_err(|m| manifest_error(&manifest, format!("[audio] buses: {m}")))?;
                let path = self.root.join(rel);
                let file_error = |message: String| AppError::File {
                    path: path.clone(),
                    message,
                };
                let text = std::fs::read_to_string(&path).map_err(|e| file_error(e.to_string()))?;
                read_buses(&text).map_err(|e| file_error(e.to_string()))?
            }
        };
        let backend = match (audio.backend, playback) {
            (AudioBackendChoice::None, _) => Backend::None,
            (AudioBackendChoice::Offline, _) | (AudioBackendChoice::Auto, Playback::Headless) => {
                Backend::Offline
            }
            (AudioBackendChoice::Auto, Playback::Windowed) => {
                Backend::Device(std::sync::Arc::new(CpalDevice))
            }
        };
        Ok(Some(AudioSettings {
            voices,
            buses,
            backend,
        }))
    }

    /// The `audio` module for `playback`.
    fn audio_module(&self, playback: Playback) -> Result<AudioModule, AppError> {
        let manifest = self.root.join("concordia.toml");
        let settings = self.audio_settings(playback)?.unwrap_or_default();
        AudioModule::new(settings).map_err(|e| manifest_error(&manifest, format!("[audio]: {e}")))
    }

    /// `[scripts]` resolved against the project root.
    fn scripts_config(&self, scripts: &ScriptsSection) -> ScriptsConfig {
        let mut config = ScriptsConfig::for_project(&self.root, self.manifest.sim.seed);
        // Checked when the project loaded (`check_scripts`).
        config.fuel = scripts.fuel().unwrap_or_default();
        config.memory_cap = scripts.memory_cap().unwrap_or(config.memory_cap);
        config.modules = scripts
            .module
            .iter()
            .map(|m| ScriptEntry {
                kind: match m.kind {
                    ScriptModuleKind::Wasm => ScriptKind::Wasm,
                    ScriptModuleKind::Native => ScriptKind::Native,
                    ScriptModuleKind::Graph => ScriptKind::Graph,
                },
                path: self.root.join(&m.path),
                source: m.source.as_ref().map(|s| self.root.join(s)),
            })
            .collect();
        config
    }
}

/// `[render] closure_budget`, checked: 1..=8, and it can only lower the platform's budget.
fn closure_budget(render: &RenderSection) -> Result<Option<ClosureBudget>, String> {
    render
        .closure_budget
        .map(|n| {
            ClosureBudget::new(n).map_err(|_| {
                format!(
                    "[render] closure_budget: {n} is outside 1..=8; a project can only lower the platform's budget (8 on Metal)"
                )
            })
        })
        .transpose()
}

/// Every `[[scripts.module]]` path stays inside the project.
fn check_scripts(scripts: &ScriptsSection) -> Result<(), String> {
    scripts.fuel()?;
    scripts.memory_cap()?;
    for (i, module) in scripts.module.iter().enumerate() {
        inside(&module.path).map_err(|m| format!("[[scripts.module]] {i} path: {m}"))?;
        if let Some(source) = &module.source {
            inside(source).map_err(|m| format!("[[scripts.module]] {i} source: {m}"))?;
        }
    }
    Ok(())
}

fn parse(text: &str, path: &Path) -> Result<Manifest, AppError> {
    toml::from_str(text).map_err(|e| manifest_error(path, e.to_string()))
}

/// `[rig]` poses characters: it needs `[assets]` (rig files, skins) and `[anim]` (poses).
fn rig_needs(manifest: &Manifest) -> Result<(), String> {
    match (&manifest.rig, &manifest.assets, &manifest.anim) {
        (Some(_), None, _) => Err("[rig] loads rig files and skins: it needs [assets]".into()),
        (Some(_), _, None) => Err("[rig] poses animated characters: it needs [anim]".into()),
        _ => Ok(()),
    }
}

/// `[destruction] debris_burst` and `break_burst` play Sparx effects: they need `[vfx]` and a
/// positive lifetime; a break burst's particles per m² must be positive too.
fn debris_burst(manifest: &Manifest) -> Result<(), String> {
    let Some(d) = manifest.destruction.as_ref() else {
        return Ok(());
    };
    let debris = d
        .debris_burst
        .as_ref()
        .map(|b| ("debris_burst", b.lifetime));
    let breaks = d.break_burst.as_ref().map(|b| ("break_burst", b.lifetime));
    for (name, lifetime) in debris.into_iter().chain(breaks) {
        if manifest.vfx.is_none() {
            return Err(format!(
                "[destruction] {name} plays a particle effect: it needs [vfx]"
            ));
        }
        if !(lifetime > 0.0 && lifetime.is_finite()) {
            return Err(format!(
                "[destruction] {name} lifetime must be positive seconds, not {lifetime}"
            ));
        }
    }
    if let Some(b) = &d.break_burst
        && !(b.particles_per_square_metre > 0.0 && b.particles_per_square_metre.is_finite())
    {
        return Err(format!(
            "[destruction] break_burst particles_per_square_metre must be positive, not {}",
            b.particles_per_square_metre
        ));
    }
    Ok(())
}

fn manifest_error(path: &Path, message: String) -> AppError {
    AppError::Manifest {
        path: path.to_path_buf(),
        message,
    }
}

/// A project-relative path must not be absolute or climb out with `..`.
fn inside(rel: &str) -> Result<(), String> {
    let path = Path::new(rel);
    let escapes = path.is_absolute()
        || path
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::Prefix(_)));
    match escapes {
        true => Err(format!(
            "{rel:?} must be a relative path inside the project"
        )),
        false => Ok(()),
    }
}

/// The engine for another project directory (`replay.run`'s `ab` mode): its own manifest's
/// modules and settings, with `threads` job threads.
fn other_engine(
    dir: &Path,
    threads: std::num::NonZeroUsize,
) -> Result<concordia_api::Engine, concordia_api::ApiError> {
    let invalid = |e: AppError| {
        concordia_api::ApiError::new(
            concordia_api::ApiErrorKind::InvalidParams,
            format!("other project {}: {e}", dir.display()),
        )
    };
    let mut config = Project::load(dir)
        .map_err(invalid)?
        .engine_config()
        .map_err(invalid)?;
    config.threads = threads;
    concordia_api::Engine::new(config)
}
