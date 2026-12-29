//! A loaded project and the engine modules it uses.

use std::collections::BTreeSet;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use concordia_anim::AnimModule;
use concordia_api::EngineModule;
use concordia_assets::{AssetsModule, Importer};
use concordia_audio::{AudioModule, AudioSettings, Backend, CpalDevice, read_buses};
use concordia_evolve::{EVOLVE_LOCK, Lockfile, PluginId};
use concordia_input::{InputMap, InputModule};
use concordia_nav::NavModule;
use concordia_physics::PhysicsModule;
use concordia_render::{ClosureBudget, RenderModule};
use concordia_replay::ReplayModule;
use concordia_scripting::{ScriptEntry, ScriptKind, ScriptsConfig, ScriptsModule};
use concordia_shaders::ShaderCompiler;
use concordia_terra_crowd::CrowdModule;

use crate::error::AppError;
use crate::manifest::{
    AudioBackendChoice, Manifest, RenderSection, ScriptModuleKind, ScriptsSection,
};
use crate::tools::{PlayTools, ProjectTools, Stage};

/// A project root and its parsed manifest, with the tools `T` its builds add to the play-time
/// modules (M19 19.1a).
#[derive(Debug, Clone)]
pub struct ProjectWith<T: ProjectTools> {
    /// Project root.
    pub root: PathBuf,
    /// `concordia.toml` (defaults if the file is absent).
    pub manifest: Manifest,
    /// Features hidden from the devices the modules open (`None`: `CONCORDIA_CAPS_MASK`'s).
    pub caps_mask: Option<concordia_rhi::CapsMask>,
    /// Whether `[assets]` watches the project's files (`concordia run`, headless and MCP engines;
    /// off by default, so tests and one-shot commands open no watcher). The tools that watch
    /// honour it (`concordia-app`'s); the play-time set alone never watches.
    pub watch_files: bool,
    /// Where the engine writes its own state (scene journals, native module copies; `None`:
    /// `<root>/.concordia`). A player points it at its per-user folder (M19 19.1b).
    pub state_dir: Option<PathBuf>,
    /// The per-user folder `[saves]` uses, whatever its `location` says (`None`: resolved from
    /// the manifest; a player and its tests set it, M19 19.1b).
    user_folder: Option<concordia_save::UserFolder>,
    /// Rust rig units the project's app registers on `[rig]` (R5).
    rig_units: RigUnits,
    /// What the build adds to the play-time modules.
    tools: T,
    /// The shader compiler every module shares, chosen once (19.2).
    compiler: CompilerSlot,
}

/// The project's shader compiler: injected, or the tools' once asked for.
#[derive(Clone, Default)]
struct CompilerSlot(std::sync::OnceLock<Option<Arc<dyn ShaderCompiler>>>);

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

/// A project with the play-time modules alone.
pub type Project = ProjectWith<PlayTools>;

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

/// The importers every project registers for play beside the built-in image and material ones:
/// audio and UI (a build's tools add the model importers before them).
pub fn play_importers() -> Vec<Arc<dyn Importer>> {
    concordia_audio::importers()
        .into_iter()
        .chain(concordia_ui::importers())
        .collect()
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

impl<T: ProjectTools> ProjectWith<T> {
    /// Loads `root/concordia.toml`; a missing file means every default.
    pub fn load(root: &Path) -> Result<Self, AppError> {
        let path = root.join("concordia.toml");
        let manifest = match std::fs::read_to_string(&path) {
            Ok(text) => parse(&text, &path)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Manifest::default(),
            Err(e) => return Err(manifest_error(&path, e.to_string())),
        };
        Self::checked(root, manifest)
    }

    /// The project at `root` whose `concordia.toml` reads `text` (a packaged game's, from its
    /// pack), checked as [`ProjectWith::load`] checks it.
    pub fn from_manifest_text(root: &Path, text: &str) -> Result<Self, AppError> {
        let path = root.join("concordia.toml");
        Self::checked(root, parse(text, &path)?)
    }

    fn checked(root: &Path, manifest: Manifest) -> Result<Self, AppError> {
        let path = root.join("concordia.toml");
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
            state_dir: None,
            user_folder: None,
            rig_units: RigUnits::default(),
            tools: T::default(),
            compiler: CompilerSlot::default(),
        })
    }

    /// Engine settings for this project: its modules, `[sim]` rate and seed, `[journal]` sync.
    pub fn engine_config(&self) -> Result<concordia_api::EngineConfig, AppError> {
        self.engine_config_for(Playback::Headless)
    }

    /// [`ProjectWith::engine_config`] for `playback` (`concordia run` passes `Windowed`).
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
        config.journal_dir = self.state_dir.as_ref().map(|d| d.join("journal"));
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

    /// [`ProjectWith::render_backend`] for a given `CONCORDIA_BACKEND` value.
    pub fn render_backend_with(
        &self,
        env: Option<&str>,
    ) -> Result<concordia_rhi::Backend, AppError> {
        Ok(concordia_rhi_select::choose(env, self.backend_choice())?)
    }

    /// [`ProjectWith`] watching its files (`true`) or not: re-imports, and the reloads they drive,
    /// follow edits without `asset.import`.
    pub fn with_file_watching(mut self, watch: bool) -> Self {
        self.watch_files = watch;
        self
    }

    /// [`ProjectWith`] whose builds add `tools` (a player's, holding its package).
    pub fn with_tools(mut self, tools: T) -> Self {
        self.tools = tools;
        self
    }

    /// The tools this project's builds add.
    pub fn tools(&self) -> &T {
        &self.tools
    }

    /// [`ProjectWith`] writing its engine state under `dir` instead of `<root>/.concordia`.
    pub fn with_state_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.state_dir = Some(dir.into());
        self
    }

    /// [`ProjectWith`] whose `[saves]` keep the player's data in `folder`.
    pub fn with_user_folder(mut self, folder: concordia_save::UserFolder) -> Self {
        self.user_folder = Some(folder);
        self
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

    /// [`ProjectWith`] whose `[rig]` module registers `units` (a project's own Rust units, R5); a
    /// name registered twice fails when the modules are built.
    pub fn with_rig_units(
        mut self,
        units: impl IntoIterator<Item = concordia_rig::unit::CustomUnit>,
    ) -> Self {
        self.rig_units.0.extend(units);
        self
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

    /// Where `[saves]` keeps the player's data (M21 21.26).
    pub fn user_folder(
        &self,
        saves: &crate::SavesSection,
    ) -> Result<concordia_save::UserFolder, AppError> {
        if let Some(folder) = &self.user_folder {
            return Ok(folder.clone());
        }
        self.user_folder_in(saves, &concordia_save::PlatformEnv::current())
    }

    /// Where `[saves]` keeps the player's data on the platform `env` describes (the override
    /// [`ProjectWith::with_user_folder`] sets aside).
    pub fn user_folder_in(
        &self,
        saves: &crate::SavesSection,
        env: &concordia_save::PlatformEnv,
    ) -> Result<concordia_save::UserFolder, AppError> {
        match saves.location {
            crate::SaveLocation::Project => Ok(concordia_save::UserFolder::dev(&self.root)),
            crate::SaveLocation::User => {
                let id = saves
                    .game_id
                    .as_deref()
                    .unwrap_or(&self.manifest.project.name);
                concordia_save::UserFolder::for_game(id, env).map_err(|e| AppError::Manifest {
                    path: self.root.join("concordia.toml"),
                    message: format!("[saves]: {e}; set [saves] game_id"),
                })
            }
        }
    }

    /// `[assets]`' module: the build's importers, then the play-time ones, `[vfx]`'s, `[anim]`'s
    /// and `[rig]`'s, with the build's additions and the main camera's emission default.
    fn assets_module(
        &self,
        rig: Option<&Arc<concordia_rig::engine::RigModule>>,
    ) -> Result<AssetsModule, AppError> {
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
        let assets = self
            .tools
            .importers()
            .into_iter()
            .chain(play_importers())
            .chain(vfx)
            .chain(anim)
            .chain(rig_importer)
            .fold(AssetsModule::new(&self.root), AssetsModule::with_importer);
        let assets = self.gate_off_module_importers(assets);
        let assets = self.tools.extend_assets(self, assets)?;
        // Imported emission converts at the main camera's exposure unless a sidecar says
        // otherwise (ADR-0102).
        let assets = match self.main_camera_ev100() {
            Some(ev) => {
                assets.with_setting_default("emissive_reference_ev100", serde_json::json!(ev))
            }
            None => assets,
        };
        Ok(assets)
    }

    /// The project's asset database as `[assets]` opens it (the build's importers, unwatched):
    /// what a cook reads. `None` without `[assets]`.
    pub fn asset_db(&self) -> Result<Option<concordia_assets::AssetDb>, AppError> {
        if self.manifest.assets.is_none() {
            return Ok(None);
        }
        let rig = match self.manifest.rig {
            Some(_) => Some(Arc::new(self.rig_module()?)),
            None => None,
        };
        let module = self.assets_module(rig.as_ref())?;
        module.open_db().map(Some).map_err(|e| AppError::File {
            path: self.root.clone(),
            message: format!("[assets]: {e}"),
        })
    }

    /// `[rig]`'s module with the project's own units ([`ProjectWith::with_rig_units`]).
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
        Ok(match self.shader_compiler() {
            Some(compiler) => {
                module.with_compiler(concordia_render::sparx::vfx_compiler(compiler, backend))
            }
            None => {
                tracing::warn!(target: "concordia::vfx", "no shader compiler: vfx.validate generates kernels without compiling them");
                module
            }
        })
    }

    /// Engine modules after the core module, in order (only those the manifest configures).
    pub fn modules(&self) -> Result<Vec<Arc<dyn EngineModule>>, AppError> {
        self.modules_for(Playback::Headless)
    }

    /// [`ProjectWith::modules`] for `playback`.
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
            let assets = self.assets_module(rig.as_ref())?;
            modules.push(Arc::new(assets));
            self.tools.extend(self, Stage::Assets, &mut modules)?;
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
                sight_per_tick: ai.sight_per_tick.get(),
                query_points_per_tick: ai.query_points_per_tick.get(),
            };
            let module = concordia_ai::AiModule::new(config).with_preload(ai.preload.clone());
            let module = match self.watch_files {
                true => module.with_live_edits(),
                false => module,
            };
            modules.push(Arc::new(module));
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
            let render = RenderModule::new(device.clone(), self.render_compiler());
            let render = match &vfx_telemetry {
                Some(t) => render.with_vfx_telemetry(Arc::clone(t)),
                None => render,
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
            let stage = Stage::Render {
                device: &device,
                text: &text,
            };
            self.tools.extend(self, stage, &mut modules)?;
        }
        self.tools.extend(self, Stage::Tools, &mut modules)?;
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
            let cloth = concordia_cloth::ClothModule::new(settings, device);
            let cloth = match self.shader_compiler() {
                Some(compiler) => cloth.with_shader_compiler(compiler),
                None => cloth,
            };
            modules.push(Arc::new(cloth));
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
                ReplayModule::new().with_factory(Arc::new(other_engine::<T>)),
            ));
        }
        if let Some(scripts) = &self.manifest.scripts {
            // Last, so script components may refer to every other module's types.
            let scripts = ScriptsModule::new(self.scripts_config(scripts));
            modules.push(Arc::new(self.tools.extend_scripts(scripts)?));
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
        let state = self.state_dir.clone().unwrap_or_else(|| concordia.clone());
        let native = concordia_evolve::NativeHost::new(state.join("plugins/native"));
        let native = self.tools.link_plugins(native)?;
        let wasm = concordia_script_wasm::WasmPluginHost::new(Some(concordia.join("ddc")));
        let wasm = self.tools.extend_wasm_plugins(wasm)?;
        Ok(concordia_evolve::PluginsModule::new(&self.root)
            .with_host(Arc::new(native))
            .with_host(Arc::new(wasm))
            .with_host(Arc::new(concordia_evolve::ProcessHost))
            .with_first_party(self.tools.first_party()?))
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

    /// `[scripts]` resolved against the project root (`None` without the section): what the cook
    /// builds a game's code from.
    pub fn scripts(&self) -> Option<ScriptsConfig> {
        Some(self.scripts_config(self.manifest.scripts.as_ref()?))
    }

    fn scripts_config(&self, scripts: &ScriptsSection) -> ScriptsConfig {
        let mut config = ScriptsConfig::for_project(&self.root, self.manifest.sim.seed);
        if let Some(state) = &self.state_dir {
            config.copies = state.join("native");
        }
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
fn other_engine<T: ProjectTools>(
    dir: &Path,
    threads: std::num::NonZeroUsize,
) -> Result<concordia_api::Engine, concordia_api::ApiError> {
    let invalid = |e: AppError| {
        concordia_api::ApiError::new(
            concordia_api::ApiErrorKind::InvalidParams,
            format!("other project {}: {e}", dir.display()),
        )
    };
    let mut config = ProjectWith::<T>::load(dir)
        .map_err(invalid)?
        .engine_config()
        .map_err(invalid)?;
    config.threads = threads;
    concordia_api::Engine::new(config)
}
