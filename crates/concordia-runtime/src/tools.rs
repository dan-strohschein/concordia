//! What a build adds to the play-time module set (M19 19.1a, ADR-0400 D1). The runtime builds the
//! modules a game plays with; `concordia-app` adds the editor and agent tools through
//! [`ProjectTools`], so `concordia-runtime` links none of them.

use std::sync::Arc;

use concordia_api::EngineModule;
use concordia_assets::{AssetsModule, Importer};
use concordia_evolve::{FirstParty, NativeHost};
#[cfg(feature = "render")]
use concordia_render_types::sprite::TextLayout;
use concordia_script_wasm::WasmPluginHost;
use concordia_scripting::ScriptsModule;

use crate::error::AppError;
use crate::project::ProjectWith;

/// Where in the module list a build's tools go (the order every engine keeps).
#[derive(Clone, Copy)]
pub enum Stage<'a> {
    /// Right after `[assets]`' module.
    Assets,
    /// After the renderer and the applied settings, with the renderer's device and text layout.
    #[cfg(feature = "render")]
    Render {
        /// The device factory the renderer opens.
        device: &'a concordia_rhi::DeviceFactory,
        /// The renderer's text layout.
        text: &'a Arc<dyn TextLayout>,
    },
    /// After the render modules, before `[fracture]`.
    Tools,
    /// Never reached: keeps `'a` used in a build without a renderer.
    #[cfg(not(feature = "render"))]
    #[doc(hidden)]
    Unrendered(std::convert::Infallible, std::marker::PhantomData<&'a ()>),
}

/// The modules, importers and plugin links a build adds to a project's play-time set. Every hook
/// defaults to adding nothing.
pub trait ProjectTools: Clone + Default + std::fmt::Debug + Send + Sync + 'static {
    /// Importers `[assets]` registers before the play-time ones.
    fn importers(&self) -> Vec<Arc<dyn Importer>> {
        Vec::new()
    }

    /// `[assets]`' module with the build's additions (file watching, import-time checks).
    fn extend_assets(
        &self,
        project: &ProjectWith<Self>,
        assets: AssetsModule,
    ) -> Result<AssetsModule, AppError> {
        let _ = project;
        Ok(assets)
    }

    /// Appends the build's modules at `stage`.
    fn extend(
        &self,
        project: &ProjectWith<Self>,
        stage: Stage<'_>,
        modules: &mut Vec<Arc<dyn EngineModule>>,
    ) -> Result<(), AppError> {
        let _ = (project, stage, modules);
        Ok(())
    }

    /// The shader compiler the build's modules share when none is injected
    /// ([`ProjectWith::with_shader_compiler`]); none by default (19.2).
    #[cfg(feature = "render")]
    fn shader_compiler(
        &self,
        project: &ProjectWith<Self>,
    ) -> Option<Arc<dyn concordia_shaders::ShaderCompiler>> {
        let _ = project;
        None
    }

    /// `[scripts]`' module with the build's module code (a packaged game's, M19 19.5).
    fn extend_scripts(&self, scripts: ScriptsModule) -> Result<ScriptsModule, AppError> {
        Ok(scripts)
    }

    /// `[plugins]`' WASM host with the build's plugins (a packaged game's, M19 19.5).
    fn extend_wasm_plugins(&self, wasm: WasmPluginHost) -> Result<WasmPluginHost, AppError> {
        Ok(wasm)
    }

    /// `[plugins]`' native host with the build's linked plugins.
    fn link_plugins(&self, native: NativeHost) -> Result<NativeHost, AppError> {
        Ok(native)
    }

    /// The pinned hashes of the plugins [`ProjectTools::link_plugins`] links.
    fn first_party(&self) -> Result<FirstParty, AppError> {
        Ok(FirstParty::default())
    }
}

/// The play-time set alone: no tools.
#[derive(Debug, Clone, Copy, Default)]
pub struct PlayTools;

impl ProjectTools for PlayTools {}
